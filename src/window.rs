use crate::digest::sha256_bytes_hex as hash;
use serde::Deserialize;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    ffi::OsString,
    fs,
    io::Read,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Controls::Dialogs::*, WindowsAndMessaging::*},
};
type Result<T> = std::result::Result<T, String>;
type Cell = [i32; 3];
#[derive(Deserialize)]
struct Checked {
    space: Space,
}
#[derive(Deserialize)]
struct Space {
    entrance: Cell,
    toward_entry: Vec<[Cell; 2]>,
}
#[derive(Deserialize)]
struct Pick {
    cells: Vec<[i32; 2]>,
    detail: String,
    stand: Cell,
    view: Option<Cell>,
}
struct Trace {
    at: Cell,
    index: usize,
    stand: Cell,
    view: Option<Cell>,
    path: Vec<Cell>,
}
#[derive(Deserialize)]
struct Receipt {
    acceptance: Checked,
    ok: bool,
    tool_version: String,
    sha256: String,
    atlas: Atlas,
    gates: BTreeMap<String, bool>,
}
#[derive(Deserialize)]
struct Atlas {
    folder: String,
    index_sha256: String,
    floors: Vec<Floor>,
}
#[derive(Deserialize)]
struct Floor {
    level: usize,
    y: i32,
    notes: Vec<String>,
    sun_notes: Vec<String>,
    daylight: Vec<(i32, i32, String)>,
    images: [Entry; 3],
    origin: [i32; 2],
    step: u32,
    positions: Vec<(i32, i32, String)>,
    picks: Vec<Pick>,
}
#[derive(Deserialize)]
struct Entry {
    file: String,
    sha256: String,
}
struct Frame {
    width: i32,
    height: i32,
    pixels: Vec<u8>,
}
struct Book {
    pages: Vec<Floor>,
    entrance: Cell,
    toward_entry: BTreeMap<Cell, Cell>,
    trace: Option<Trace>,
    directory: PathBuf,
    level: usize,
    mode: usize,
    frame: Frame,
    area: RECT,
    selected: String,
    scroll: usize,
    stamp: String,
}
thread_local! {static BOOK: RefCell<Option<Book>>=const{RefCell::new(None)};}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn read(p: &Path, expected: Option<&str>) -> Result<Vec<u8>> {
    let mut out = vec![];
    if p.is_symlink() {
        return Err("不能从链接读取图册".into());
    }
    fs::File::open(p)
        .and_then(|f| f.take((64 << 20) + 1).read_to_end(&mut out))
        .map_err(|e| format!("{}　{e}", p.display()))?;
    if out.len() > 64 << 20 || expected.is_some_and(|x| x != hash(&out)) {
        return Err(format!("文件大小或摘要不符合验收记录　{}", p.display()));
    }
    Ok(out)
}
fn picture(dir: &Path, e: &Entry) -> Result<Frame> {
    let bytes = read(&dir.join(&e.file), Some(&e.sha256))?;
    let (w, h) =
        image::ImageReader::with_format(std::io::Cursor::new(&bytes), image::ImageFormat::Png)
            .into_dimensions()
            .map_err(|e| e.to_string())?;
    if w == 0 || h == 0 || w > 4096 || h > 4096 {
        return Err("图幅超出范围".into());
    }
    let mut pixels = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?
        .into_rgba8()
        .into_raw();
    for p in pixels.as_chunks_mut::<4>().0 {
        p.swap(0, 2)
    }
    Ok(Frame {
        width: w as i32,
        height: h as i32,
        pixels,
    })
}
impl Book {
    fn open(path: PathBuf) -> Result<Self> {
        let path = if path.is_dir() {
            let file = path.join("accepted.json");
            if file.is_file() {
                file
            } else {
                path.join(".maidesign/accepted.json")
            }
        } else {
            path
        };
        let receipt: Receipt = serde_json::from_slice(&read(&path, None)?)
            .map_err(|e| format!("请选择此版本的 accepted.json　{e}"))?;
        let a = receipt.atlas;
        if !receipt.ok
            || receipt.tool_version != env!("CARGO_PKG_VERSION")
            || a.floors.is_empty()
            || ![
                "base_hash_match",
                "patch_conflicts",
                "deterministic_replay",
                "final_structure_audit",
                "final_interior_audit",
                "final_lighting_audit",
            ]
            .iter()
            .all(|k| receipt.gates.get(*k) == Some(&true))
            || !a
                .folder
                .strip_prefix("atlas-")
                .is_some_and(|s| s.len() == 20 && s.bytes().all(|c| c.is_ascii_hexdigit()))
            || receipt.sha256.len() != 64
            || !receipt.sha256.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return Err("缺少通过验收的同版本图册".into());
        }
        let directory = path.parent().ok_or("missing directory")?.join(a.folder);
        if directory.is_symlink() {
            return Err("不能从链接读取图册".into());
        }
        read(&directory.join("index.html"), Some(&a.index_sha256))?;
        for (i, f) in a.floors.iter().enumerate() {
            if !(4..=48).contains(&f.step) || f.level != i + 1 {
                return Err("楼层索引无效".into());
            }
            for (entry, kind) in f.images.iter().zip(["structure", "plan", "daylight"]) {
                if entry.file != format!("floor-{:02}-{kind}.png", i + 1) {
                    return Err("图纸路径无效".into());
                }
                read(&directory.join(&entry.file), Some(&entry.sha256))?;
            }
        }
        let frame = picture(&directory, &a.floors[0].images[1])?;
        let space = receipt.acceptance.space;
        let mut toward_entry = BTreeMap::new();
        for [from, to] in space.toward_entry {
            if from[0]
                .abs_diff(to[0])
                .saturating_add(from[2].abs_diff(to[2]))
                != 1
                || from[1].abs_diff(to[1]) > 1
                || toward_entry.insert(from, to).is_some()
            {
                return Err("通路记录无效".into());
            }
        }
        Ok(Book {
            entrance: space.entrance,
            toward_entry,
            trace: None,
            pages: a.floors,
            directory,
            level: 0,
            mode: 1,
            frame,
            area: RECT::default(),
            selected: String::new(),
            scroll: 0,
            stamp: receipt.sha256[..12].to_string(),
        })
    }
    fn action(&mut self, key: usize) {
        let (mut level, mut mode) = (self.level, self.mode);
        match key {
            0 => level = level.saturating_sub(1),
            1 => level = (level + 1).min(self.pages.len() - 1),
            2 => mode = 0,
            3 => mode = 1,
            4 => mode = 2,
            5 => mode = (mode + 1) % 3,
            _ => return,
        }
        if level == self.level && mode == self.mode {
            return;
        }
        match picture(&self.directory, &self.pages[level].images[mode]) {
            Ok(frame) => {
                self.frame = frame;
                self.level = level;
                self.mode = mode;
                if self.trace.is_none() || mode != 1 {
                    self.trace = None;
                    self.selected.clear();
                }
                self.scroll = 0;
            }
            Err(e) => self.selected = e,
        }
    }
    fn click(&mut self, x: i32, y: i32) {
        if (18..54).contains(&y) && (18..518).contains(&x) {
            self.action(((x - 18) / 100) as usize);
            return;
        }
        let r = &self.area;
        if !(r.left..r.right).contains(&x) || !(r.top..r.bottom).contains(&y) {
            return;
        }
        let f = &self.pages[self.level];
        let cell = |p: i32, w: i32, size: i32, base: i32| {
            base.saturating_add((p as i64 * size as i64 / w as i64 / f.step as i64) as i32)
        };
        let x = cell(x - r.left, r.right - r.left, self.frame.width, f.origin[0]);
        let z = cell(y - r.top, r.bottom - r.top, self.frame.height, f.origin[1]);
        let previous = self.trace.take();
        if self.mode == 1 {
            let matching = f
                .picks
                .iter()
                .filter(|it| it.cells.contains(&[x, z]))
                .collect::<Vec<_>>();
            if !matching.is_empty() {
                let at = [x, f.y, z];
                let index = previous
                    .filter(|t| t.at == at)
                    .map_or(0, |t| (t.index + 1) % matching.len());
                let pick = matching[index];
                let mut p = pick.stand;
                let mut path = vec![p];
                while p != self.entrance {
                    let Some(&next) = self
                        .toward_entry
                        .get(&p)
                        .filter(|_| path.len() <= self.toward_entry.len())
                    else {
                        self.selected = "通路记录不完整，请重新验收".into();
                        return;
                    };
                    p = next;
                    path.push(p);
                }
                self.trace = Some(Trace {
                    at,
                    index,
                    stand: pick.stand,
                    view: pick.view,
                    path,
                });
                let count = if matching.len() > 1 {
                    format!("　{}/{} 再点切换", index + 1, matching.len())
                } else {
                    String::new()
                };
                self.selected = format!("X {x}  Z {z}　{}{}", pick.detail, count);
                return;
            }
        }
        let detail = if self.mode != 0 {
            let positions = if self.mode == 2 {
                &f.daylight
            } else {
                &f.positions
            };
            positions
                .iter()
                .find(|(i, j, _)| *i == x && *j == z)
                .map_or("", |v| &v.2)
        } else {
            ""
        };
        self.selected = format!("X {x}   Z {z}     {detail}");
    }
    fn paint(&mut self, dc: HDC, w: i32, h: i32) {
        let bg = 0xf0f7f9;
        let ink = 0x45412e;
        let teal = 0x686e32;
        fill(dc, 0, 0, w, h, bg);
        for (i, title) in ["↑ 上一层", "↓ 下一层", "结构图", "平面图", "采光图"]
            .iter()
            .enumerate()
        {
            let on = i == self.mode + 2;
            let x = 18 + i as i32 * 100;
            fill(dc, x, 18, x + 94, 54, if on { teal } else { 0xe3ebe9 });
            text(dc, x + 14, 25, 16, if on { 0xffffff } else { ink }, title);
        }
        let f = &self.pages[self.level];
        text(
            dc,
            533,
            22,
            21,
            ink,
            &format!("{}F / {}    Y {}     北 ↑", f.level, self.pages.len(), f.y),
        );
        let sidebar = if w >= 820 { 310 } else { 0 };
        let panel = (w - sidebar - 34).max(1);
        let height = (h - 125).max(1);
        let frame = &self.frame;
        let scale = (panel as f64 / frame.width as f64).min(height as f64 / frame.height as f64);
        let (dw, dh) = (
            (scale * frame.width as f64) as i32,
            (scale * frame.height as f64) as i32,
        );
        let (left, top) = (16 + (panel - dw) / 2, 66 + (height - dh) / 2);
        self.area = RECT {
            left,
            top,
            right: left + dw,
            bottom: top + dh,
        };
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: frame.width,
                biHeight: -frame.height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // 32-bit top-down BGRA, four aligned bytes per pixel.
        unsafe {
            SetStretchBltMode(dc, COLORONCOLOR);
            StretchDIBits(
                dc,
                left,
                top,
                dw,
                dh,
                0,
                0,
                frame.width,
                frame.height,
                frame.pixels.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        }
        // Route dots only overlay the verified plan. Preserve the trace
        // across storeys so an upstairs item can be traced to the front door.
        if self.mode == 1
            && let Some(t) = &self.trace
        {
            let mark = |[x, y, z]: Cell, radius: i32, color: u32| {
                if y != f.y {
                    return;
                }
                let tx = (f64::from(x) - f64::from(f.origin[0]) + 0.5) * f64::from(f.step)
                    / f64::from(frame.width);
                let tz = (f64::from(z) - f64::from(f.origin[1]) + 0.5) * f64::from(f.step)
                    / f64::from(frame.height);
                if !(0.0..1.0).contains(&tx) || !(0.0..1.0).contains(&tz) {
                    return;
                }
                let x = left + (tx * f64::from(dw)) as i32;
                let y = top + (tz * f64::from(dh)) as i32;
                fill(
                    dc,
                    x - radius - 1,
                    y - radius - 1,
                    x + radius + 2,
                    y + radius + 2,
                    0xffffff,
                );
                fill(
                    dc,
                    x - radius,
                    y - radius,
                    x + radius + 1,
                    y + radius + 1,
                    color,
                );
            };
            let r = ((f64::from(f.step) * scale * 0.20) as i32).clamp(1, 5);
            for &p in &t.path {
                mark(p, r, 0xb16b21);
            }
            mark(t.stand, r + 3, 0x468028);
            if let Some(v) = t.view {
                mark(v, if v == t.stand { r } else { r + 3 }, 0x1674de);
            }
        }
        if sidebar > 0 {
            let x = w - sidebar;
            fill(dc, x, 68, w - 18, h - 54, 0xe6efef);
            text(dc, x + 15, 86, 20, teal, "MAIdesign   /   楼层清单");
            text(
                dc,
                x + 15,
                121,
                14,
                ink,
                &format!("审计已通过    {}", self.stamp),
            );
            let sky = self.mode == 2;
            let notes = if sky { &f.sun_notes } else { &f.notes };
            let legend: &[(u32, &str)] = if sky {
                &[
                    (0x634c3b, "无"),
                    (0x8f764a, "<2%"),
                    (0x9ea65b, "2–5%"),
                    (0x8bccb6, "5–10%"),
                    (0x63ccf9, "10–20"),
                    (0x3e8be6, "≥20%"),
                    (0xdadede, "占用"),
                ]
            } else {
                &[
                    (0x45412e, "结构"),
                    (0xc7b96c, "窗"),
                    (0x4b79c2, "门"),
                    (0x88938b, "楼梯"),
                    (0x406094, "家具"),
                    (0x7765a3, "软包"),
                    (0x7c7d32, "设备"),
                    (0x8b99ce, "地毯"),
                    (0x4d7e4b, "绿植"),
                    (0x8d585e, "陈设"),
                    (0x3ac3ff, "灯位"),
                ]
            };
            for (i, (c, title)) in legend.iter().enumerate() {
                let u = x + 16 + (i as i32 % 4) * 67;
                let v = 158 + (i as i32 / 4) * 28;
                fill(dc, u, v, u + 11, v + 11, *c);
                text(dc, u + 14, v - 3, 14, ink, title)
            }
            let rows = ((h - 322) / 30).max(1) as usize;
            self.scroll = self.scroll.min(notes.len().saturating_sub(rows));
            text(
                dc,
                x + 16,
                246,
                14,
                teal,
                if sky {
                    "编号 · 窗光保留率 · 达标面积"
                } else {
                    "编号 · 落地家具 · 可通行面积"
                },
            );
            for (i, note) in notes.iter().skip(self.scroll).take(rows).enumerate() {
                text(dc, x + 16, 274 + 30 * i as i32, 16, ink, note);
            }
        }
        text(
            dc,
            20,
            h - 40,
            16,
            teal,
            if self.selected.is_empty() {
                "点平面图家具查看入口路线与视点　·　再点切换同格物件　·　方向键换层　·　空格切图"
            } else {
                &self.selected
            },
        );
    }
}
fn fill(dc: HDC, left: i32, top: i32, right: i32, bottom: i32, c: u32) {
    unsafe {
        let b = CreateSolidBrush(c);
        FillRect(
            dc,
            &RECT {
                left,
                top,
                right,
                bottom,
            },
            b,
        );
        DeleteObject(b);
    }
}
fn text(dc: HDC, x: i32, y: i32, height: i32, c: u32, s: &str) {
    let chars = wide(s);
    unsafe {
        let font = CreateFontW(
            -height,
            0,
            0,
            0,
            if height > 18 { 600 } else { 400 },
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            wide("Microsoft YaHei UI").as_ptr(),
        );
        let old = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, c);
        TextOutW(dc, x, y, chars.as_ptr(), (chars.len() - 1) as i32);
        SelectObject(dc, old);
        DeleteObject(font);
    }
}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // The book belongs to the UI thread. GDI objects never outlive one paint.
    unsafe {
        match msg {
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            WM_KEYDOWN | WM_LBUTTONDOWN | WM_MOUSEWHEEL => {
                BOOK.with_borrow_mut(|b| {
                    if let Some(book) = b {
                        if msg == WM_LBUTTONDOWN {
                            book.click(l as i16 as i32, (l >> 16) as i16 as i32);
                        } else if msg == WM_MOUSEWHEEL {
                            if (w >> 16) as i16 > 0 {
                                book.scroll = book.scroll.saturating_sub(1)
                            } else {
                                book.scroll += 1
                            }
                        } else {
                            match w {
                                37 | 38 => book.action(0),
                                39 | 40 => book.action(1),
                                32 => book.action(5),
                                _ => {}
                            }
                        }
                    }
                });
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let mut r = RECT::default();
                GetClientRect(hwnd, &mut r);
                BOOK.with_borrow_mut(|b| {
                    if let Some(book) = b {
                        book.paint(dc, r.right, r.bottom)
                    }
                });
                EndPaint(hwnd, &ps);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}
fn start() -> Result<()> {
    let path = if let Some(arg) = std::env::args_os().nth(1) {
        PathBuf::from(arg)
    } else {
        let mut buf = [0u16; 32768];
        let filter = wide("MAIdesign 验收记录 (accepted.json)\0accepted.json\0JSON\0*.json\0");
        let title = wide("打开作业目录中 .maidesign 下的 accepted.json");
        let mut dialog = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as u32,
            lpstrFilter: filter.as_ptr(),
            lpstrTitle: title.as_ptr(),
            lpstrFile: buf.as_mut_ptr(),
            nMaxFile: buf.len() as u32,
            Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
            ..Default::default()
        };
        if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
            return Ok(());
        }
        PathBuf::from(OsString::from_wide(
            &buf[..buf.iter().position(|&c| c == 0).ok_or("invalid path")?],
        ))
    };
    let book = Book::open(path)?;
    BOOK.set(Some(book));
    let class = wide("MAIdesignAtlas");
    unsafe {
        let h = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            hInstance: h,
            lpfnWndProc: Some(proc),
            lpszClassName: class.as_ptr(),
            style: CS_HREDRAW | CS_VREDRAW,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err("窗口注册失败".into());
        }
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            wide("MAIdesign   ·   结构、室内与窗户采光").as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1160.min(GetSystemMetrics(SM_CXSCREEN)),
            820.min(GetSystemMetrics(SM_CYSCREEN) - 60),
            null_mut(),
            null_mut(),
            h,
            null(),
        );
        if hwnd.is_null() {
            return Err("无法创建图册窗口".into());
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}
pub fn run() {
    if let Err(e) = start() {
        unsafe {
            MessageBoxW(
                null_mut(),
                wide(&e).as_ptr(),
                wide("MAIdesign").as_ptr(),
                MB_ICONERROR,
            );
        }
    }
}
