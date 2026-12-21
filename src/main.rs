#![cfg_attr(windows, windows_subsystem = "windows")]

mod common;
mod config;
mod curve;
mod ec;
mod engine;
mod gfx;
mod icons;
mod keys;
mod ui;

#[cfg_attr(windows, path = "win/mod.rs")]
#[cfg_attr(target_os = "linux", path = "linux/mod.rs")]
mod platform;
use platform::{app, sys};

fn main() {
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    if !sys::maintenance(&args) {
        app::run(&args);
    }
}
