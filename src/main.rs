#![cfg_attr(windows, windows_subsystem = "windows")]
// Off Windows only the hardware-independent modules are built, for `cargo test`.
#![cfg_attr(not(windows), allow(dead_code))]

mod config;
mod curve;
mod ec;
mod engine;
mod keys;

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod driver;
#[cfg(windows)]
mod gfx;
#[cfg(windows)]
mod icons;
#[cfg(windows)]
mod sys;
#[cfg(windows)]
mod ui;

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    if !sys::maintenance(&args) {
        app::run(&args);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("TPFanCtrl3 runs on Windows only; other platforms are for `cargo test`.");
}
