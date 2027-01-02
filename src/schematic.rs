//! Narrow reader for the SVoxel exchange profile of Sponge v3.
use crate::{Error, P, Result, ensure};
use flate2::bufread::GzDecoder;
use std::{
    collections::BTreeMap,
    io::{Cursor, Read},
};

pub const LIMIT: usize = 96 << 20;
pub const VOLUME: usize = 1 << 24;

pub struct Grid {
    pub size: [usize; 3],
    pub offset: P,
    pub id: String,
    pub reverse: Option<String>,
    pub palette: Vec<String>,
    pub blocks: Vec<u16>,
}
impl Grid {
    pub fn index(&self, point: P) -> Option<usize> {
        let mut local = [0; 3];
        for (axis, v) in local.iter_mut().enumerate() {
            *v = usize::try_from(i64::from(point[axis]) - i64::from(self.offset[axis])).ok()?;
            if *v >= self.size[axis] {
                return None;
            }
        }
        Some((local[1] * self.size[2] + local[2]) * self.size[0] + local[0])
    }
    pub fn point(&self, idx: usize) -> P {
        let [w, _, d] = self.size;
        let a = [idx % w, idx / (w * d), idx / w % d];
        std::array::from_fn(|i| self.offset[i] + a[i] as i32)
    }
    pub fn block(&self, p: P) -> Option<&str> {
        self.index(p)
            .map(|i| self.palette[self.blocks[i] as usize].as_str())
    }
    pub fn air(&self, p: P) -> bool {
        self.index(p).is_some_and(|i| self.blocks[i] == 0)
    }
    pub fn solid(&self, p: P) -> bool {
        self.index(p).is_some_and(|i| self.blocks[i] != 0)
    }
}

type Fields<'a> = BTreeMap<&'a str, Tag<'a>>;
enum Tag<'a> {
    Int(i32),
    Short(u16),
    Text(&'a str),
    Data(&'a [u8]),
    Offset(P),
    EmptyEntities,
    Compound(Fields<'a>),
}
struct Reader<'a>(Cursor<&'a [u8]>);
impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let a = self.0.position() as usize;
        let end = a
            .checked_add(n)
            .ok_or_else(|| Error::input("NBT 长度溢出"))?;
        let value = self
            .0
            .get_ref()
            .get(a..end)
            .ok_or_else(|| Error::input("NBT 截断"))?;
        self.0.set_position(end as u64);
        Ok(value)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut bytes = [0; N];
        self.0.read_exact(&mut bytes)?;
        Ok(bytes)
    }
    fn int(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.array()?))
    }
    fn text(&mut self) -> Result<&'a str> {
        let n = u16::from_be_bytes(self.array()?) as usize;
        std::str::from_utf8(self.bytes(n)?).map_err(|_| Error::input("NBT 字段不是 UTF-8"))
    }
    fn object(&mut self, path: &str) -> Result<Fields<'a>> {
        let mut fields = Fields::new();
        loop {
            let [ty] = self.array()?;
            if ty == 0 {
                break;
            }
            let key = self.text()?;
            ensure(!fields.contains_key(key), "NBT 字段重复")?;
            let value = match (path, key, ty) {
                ("", "Schematic", 10)
                | ("Schematic", "Metadata" | "Blocks", 10)
                | ("Blocks", "Palette", 10) => Tag::Compound(self.object(key)?),
                ("Schematic", "Width" | "Height" | "Length", 2) => {
                    Tag::Short(u16::from_be_bytes(self.array()?))
                }
                ("Schematic", "DataVersion" | "Version", 3) => Tag::Int(self.int()?),
                ("Schematic", "Offset", 11) => {
                    ensure(self.int()? == 3, "Offset 必须包含三个整数")?;
                    Tag::Offset([self.int()?, self.int()?, self.int()?])
                }
                ("Metadata", "svoxel:pair_id" | "svoxel:regions_sha256", 8) => {
                    Tag::Text(self.text()?)
                }
                ("Palette", _, 3) => {
                    ensure(
                        fields.len() < 65536
                            && key.contains(':')
                            && !key.chars().any(char::is_whitespace),
                        "调色板状态或规模无效",
                    )?;
                    Tag::Int(self.int()?)
                }
                ("Blocks", "Data", 7) => {
                    let length =
                        usize::try_from(self.int()?).map_err(|_| Error::input("负数组长度"))?;
                    ensure(length <= VOLUME * 3, "Blocks.Data 超限")?;
                    Tag::Data(self.bytes(length)?)
                }
                ("Blocks", "BlockEntities", 9) => {
                    ensure(
                        self.array::<1>()? == [10] && self.int()? == 0,
                        "仅接收不含方块实体的 WB 原稿",
                    )?;
                    Tag::EmptyEntities
                }
                _ => {
                    return Err(Error::input(format!(
                        "不支持的 NBT 字段 {path}.{key}，类型 {ty}"
                    )));
                }
            };
            fields.insert(key, value);
        }
        Ok(fields)
    }
}
fn object<'a>(m: &'a Fields<'a>, key: &str) -> Result<&'a Fields<'a>> {
    if let Some(Tag::Compound(x)) = m.get(key) {
        Ok(x)
    } else {
        Err(Error::input(format!("缺少 {key}")))
    }
}
fn indices(raw: &[u8], count: usize, n: usize) -> Result<Vec<u16>> {
    ensure(
        (count..=3 * count).contains(&raw.len()),
        "方块数与数据长度不匹配",
    )?;
    let mut answer = Vec::with_capacity(count);
    let mut value = 0usize;
    let mut shift = 0;
    for &byte in raw {
        value |= usize::from(byte & 127) << shift;
        if byte & 128 != 0 {
            shift += 7;
            ensure(shift <= 14, "VarInt 过长")?;
        } else {
            ensure(
                (shift == 0 || byte != 0) && value < n && answer.len() < count,
                "非规范 VarInt、调色板越界或多余数据",
            )?;
            answer.push(value as u16);
            value = 0;
            shift = 0;
        }
    }
    ensure(
        shift == 0 && answer.len() == count && answer.iter().any(|&x| x != 0),
        "投影无实体或数据截断",
    )?;
    Ok(answer)
}
pub fn parse(raw: &[u8]) -> Result<Grid> {
    ensure(raw.len() <= LIMIT, "压缩投影过大")?;
    let mut gz = GzDecoder::new(raw);
    let mut buf = Vec::new();
    gz.by_ref().take((LIMIT + 1) as u64).read_to_end(&mut buf)?;
    ensure(
        buf.len() <= LIMIT && gz.into_inner().is_empty(),
        "gzip 超限或包含尾随数据",
    )?;
    let mut reader = Reader(Cursor::new(&buf));
    ensure(reader.array::<3>()? == [10, 0, 0], "不是无名 NBT 根标签")?;
    let root = reader.object("")?;
    ensure(reader.0.position() == buf.len() as u64, "NBT 尾随字节")?;
    let s = object(&root, "Schematic")?;
    ensure(
        matches!(s.get("Version"), Some(Tag::Int(3)))
            && matches!(s.get("DataVersion"), Some(Tag::Int(3955))),
        "需要 Sponge v3 和 DataVersion 3955",
    )?;
    let mut size = [0; 3];
    for (i, key) in ["Width", "Height", "Length"].iter().enumerate() {
        let Some(Tag::Short(v)) = s.get(*key) else {
            return Err(Error::input("缺少尺寸"));
        };
        ensure(*v > 0, "各轴长度必须为正")?;
        size[i] = *v as usize;
    }
    let Some(&Tag::Offset(offset)) = s.get("Offset") else {
        return Err(Error::input("缺少 Offset"));
    };
    let vol = size.iter().map(|&n| n as u64).product::<u64>();
    ensure(
        vol <= VOLUME as u64 && offset.iter().all(|v| v.unsigned_abs() <= 30_000_000),
        "投影尺寸或偏移超限",
    )?;
    let meta = object(s, "Metadata")?;
    let Some(Tag::Text(id)) = meta.get("svoxel:pair_id") else {
        return Err(Error::input("缺少 svoxel:pair_id"));
    };
    let reverse = match meta.get("svoxel:regions_sha256") {
        Some(Tag::Text(t)) => Some(t.to_string()),
        _ => None,
    };
    let data = object(s, "Blocks")?;
    let pal = object(data, "Palette")?;
    let mut palette = vec![String::new(); pal.len()];
    for (&name, val) in pal {
        let Tag::Int(n) = val else {
            return Err(Error::input("调色板类型错误"));
        };
        let slot = palette
            .get_mut(*n as usize)
            .ok_or_else(|| Error::input("调色板不连续"))?;
        ensure(slot.is_empty(), "调色板索引重复")?;
        *slot = name.into();
    }
    ensure(
        palette.first().is_some_and(|k| k == "minecraft:air"),
        "0 号状态应为空气",
    )?;
    let Some(Tag::Data(raw)) = data.get("Data") else {
        return Err(Error::input("缺少方块数组"));
    };
    let blocks = indices(raw, vol as usize, palette.len())?;
    Ok(Grid {
        size,
        offset,
        id: id.to_string(),
        reverse,
        palette,
        blocks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_palette_indices() {
        assert_eq!(
            indices(&[0, 129, 1, 255, 255, 3], 3, 65536).unwrap(),
            [0, 129, 65535]
        );
        for raw in [&[128][..], &[129, 0], &[128, 128, 128], &[1, 1], &[3]] {
            assert!(indices(raw, 1, 3).is_err())
        }
    }
}
