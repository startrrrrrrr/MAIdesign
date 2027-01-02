//! MAI — fixed inputs, measured catalogue, and an independent layout checker.
pub mod audit;
pub mod brief;
pub mod catalog;
pub mod coupling;
pub mod job;
pub mod pair;
pub mod rules;
pub mod schematic;
pub mod solver;
pub mod space;
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::Path};

pub type P = [i32; 3];
pub type Xz = [i32; 2];
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Serialize)]
pub struct Error {
    pub status: &'static str,
    pub message: String,
}
impl Error {
    pub fn new(status: &'static str, msg: impl Into<String>) -> Self {
        Self {
            status,
            message: msg.into(),
        }
    }
    pub fn input(msg: impl Into<String>) -> Self {
        Self::new("INVALID_INPUT", msg)
    }
    pub fn need(msg: impl Into<String>) -> Self {
        Self::new("NEEDS_INPUT", msg)
    }
    pub fn stale(msg: impl Into<String>) -> Self {
        Self::new("STALE_BASE", msg)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.status, self.message)
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::input(e.to_string())
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::input(e.to_string())
    }
}
pub fn ensure(ok: bool, reason: impl Into<String>) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Error::input(reason))
    }
}
pub fn hash(raw: &[u8]) -> String {
    format!("{:x}", Sha256::digest(raw))
}
pub fn fingerprint(data: &impl Serialize) -> Result<String> {
    Ok(format!("sha256:{}", hash(&serde_json::to_vec(data)?)))
}
pub fn read(path: &Path, max: usize) -> Result<Vec<u8>> {
    let file = File::open(path).map_err(|e| Error::input(format!("{} {e}", path.display())))?;
    let info = file.metadata()?;
    ensure(
        info.is_file() && info.len() <= max as u64,
        format!("{} 文件类型或大小不符", path.display()),
    )?;
    let mut raw = Vec::new();
    file.take((max + 1) as u64).read_to_end(&mut raw)?;
    ensure(raw.len() <= max, "文件读取超限")?;
    Ok(raw)
}
pub fn json<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    Ok(serde_json::from_slice(
        bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes),
    )?)
}
pub fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn rotate([x, y, z]: P, r: u8) -> P {
    match r % 4 {
        0 => [x, y, z],
        1 => [-z, y, x],
        2 => [-x, y, -z],
        _ => [z, y, -x],
    }
}
pub const UP: P = [0, 1, 0];
pub const DIR: [P; 4] = [[0, 0, -1], [1, 0, 0], [0, 0, 1], [-1, 0, 0]];
pub fn valid_point(p: P) -> bool {
    p.iter().all(|x| x.unsigned_abs() <= 31_000_000)
}
pub fn label(s: &str) -> bool {
    !s.trim().is_empty() && !s.chars().any(char::is_control)
}
