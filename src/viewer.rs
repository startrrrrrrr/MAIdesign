//! Native, offline viewer. No external browser, web server or network.
#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(windows)]
mod digest;
#[cfg(windows)]
mod window;
#[cfg(windows)]
fn main() {
    window::run()
}
#[cfg(not(windows))]
fn main() {
    eprintln!("Open the audited atlas/index.html directly on this platform.")
}
