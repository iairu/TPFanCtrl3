//! Linux integration: paths, launch at login, single instance, command line.

use crate::engine::Link;
use crate::ui::Toggle;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

pub const NAME: &str = "TPFanCtrl3";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// winit has no text field, so the interface draws one.
pub const DRAWS_EDIT: bool = true;
pub const SUPER: &str = "Super";
/// Wayland does not let programs grab keys or stay on top.
pub static WAYLAND: AtomicBool = AtomicBool::new(false);

/// Something the user has to do before the fan can be controlled.
pub struct Fix { pub title: &'static str, pub text: [&'static str; 2], pub button: &'static str }

pub fn fix(link: Link) -> Option<&'static Fix> {
    const ALLOW: Fix = Fix { title: "Permission needed", text: ["Fan control must be allowed once.", "This asks for your password."], button: "Allow…" };
    matches!(link, Link::NoDriver | Link::Ok { writable: false }).then_some(&ALLOW)
}

pub fn offers(t: Toggle) -> bool {
    match t { Toggle::Beep => false, Toggle::OnTop | Toggle::Hotkeys => !WAYLAND.load(Relaxed), _ => true }
}

fn dir(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or("/".into())).join(fallback))
}
fn config_home() -> PathBuf { dir("XDG_CONFIG_HOME", ".config") }

pub fn data_dir() -> PathBuf {
    let d = config_home().join(NAME);
    let _ = std::fs::create_dir_all(&d);
    d
}

fn now() -> libc::tm {
    unsafe {
        let (t, mut tm) = (libc::time(std::ptr::null_mut()), std::mem::zeroed());
        libc::localtime_r(&t, &mut tm);
        tm
    }
}
pub fn local_time() -> String { let t = now(); format!("{:02}:{:02}:{:02}", t.tm_hour, t.tm_min, t.tm_sec) }
pub fn local_date() -> String { let t = now(); format!("{:04}-{:02}-{:02}", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday) }

pub fn basic_layout() -> bool { std::fs::read_to_string(data_dir().join("layout")).is_ok_and(|s| s.trim() == "basic") }
pub fn set_basic_layout(b: bool) { let _ = std::fs::write(data_dir().join("layout"), if b { "basic\n" } else { "pro\n" }); }

pub fn hotkey_text(h: crate::keys::Hotkey) -> String { h.text().replace("Win+", "Super+") }

// ---- launch at login -----------------------------------------------------------------------

fn autostart() -> PathBuf { config_home().join("autostart/tpfanctrl3.desktop") }

/// The file to start: the AppImage itself, not the program inside its temporary mount.
fn program() -> PathBuf {
    std::env::var_os("APPIMAGE").map(PathBuf::from).or_else(|| std::env::current_exe().ok()).unwrap_or_default()
}

fn entry(program: &str) -> String {
    let mut quoted = String::new();
    for c in program.chars() {
        // Twice: once for the quoted argument, once for the string value it is part of.
        match c { '"' | '`' | '$' => { quoted += "\\\\"; quoted.push(c) } '\\' => quoted += "\\\\\\\\", '%' => quoted += "%%", c => quoted.push(c) }
    }
    format!("[Desktop Entry]\nType=Application\nName={NAME}\nComment=Fan control\nExec=\"{quoted}\" --minimized\nTerminal=false\n")
}

pub fn startup_enabled() -> bool { autostart().exists() }

pub fn set_startup(on: bool) -> bool {
    let file = autostart();
    if !on { return std::fs::remove_file(&file).is_ok() || !file.exists() }
    let _ = std::fs::create_dir_all(file.parent().unwrap());
    std::fs::write(&file, entry(&program().to_string_lossy())).is_ok()
}

/// AppImages get renamed and moved, for example by an update.
pub fn refresh_startup() {
    if std::fs::read_to_string(autostart()).is_ok_and(|s| s != entry(&program().to_string_lossy())) { set_startup(true); }
}

// ---- single instance -----------------------------------------------------------------------

fn socket() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(data_dir).join("tpfanctrl3.sock")
}

/// Sends a request to the running copy. It closes the connection once done; for `quit`, by ending.
fn send(request: &str) -> bool {
    let Ok(mut s) = UnixStream::connect(socket()) else { return false };
    let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
    let sent = writeln!(s, "{request}").is_ok();
    let _ = s.read(&mut [0]);
    sent
}

/// `None` if another copy runs; it is asked to show itself.
pub fn claim_instance(show_other: bool) -> Option<UnixListener> {
    if UnixStream::connect(socket()).is_ok() {
        if show_other { send("show"); }
        return None;
    }
    let _ = std::fs::remove_file(socket()); // left over from a copy that was killed
    UnixListener::bind(socket()).map_err(|e| eprintln!("{}: {e}", socket().display())).ok()
}

pub fn release_instance() { let _ = std::fs::remove_file(socket()); }

/// Runs `f(request)` for every request of another process.
pub fn listen(l: UnixListener, f: impl Fn(String) + Send + 'static) {
    std::thread::spawn(move || {
        let mut quitting = vec![];
        for s in l.incoming().flatten() {
            let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
            let mut line = String::new();
            if BufReader::new(&s).read_line(&mut line).is_err() || line.is_empty() { continue }
            if line.trim() == "quit" { quitting.push(s) }
            f(line.trim().to_string());
        }
    });
}

/// Handles the switches that need no window. True if the process should exit.
pub fn maintenance(args: &[String]) -> bool {
    match args.first().map(String::as_str) {
        Some("--quit") => { send("quit"); }
        Some("--do") => {
            let action = args.get(1).cloned().unwrap_or_default();
            if !send(&format!("do {action}")) { eprintln!("{NAME} is not running."); std::process::exit(1) }
        }
        Some("--allow") => finish(super::desktop::allow()),
        Some("--disallow") => finish(super::desktop::disallow()),
        Some("--version") => println!("{NAME} {VERSION}"),
        Some("--help" | "-h") => {
            println!("{NAME} {VERSION}\n\n  --minimized     start in the tray\n  --basic, --pro  choose the layout\n  --demo          simulated hardware\n  \
                --do ACTION     carry out an action in the running copy, for keyboard shortcuts of the desktop\n  \
                --quit          end the running copy\n  --allow         allow fan control for this user (asks for the password)\n  \
                --disallow      undo that\n\nActions: {}, profile:NAME", crate::keys::ACTIONS.map(|a| a.0).join(", "));
        }
        _ => return false,
    }
    true
}

fn finish(r: Result<String, String>) {
    match r { Ok(s) => println!("{s}"), Err(e) => { eprintln!("{e}"); std::process::exit(1) } }
}

#[cfg(test)]
mod tests {
    #[test]
    fn autostart_entry_quotes_the_path() {
        assert!(super::entry("/home/a b/x%1$.AppImage").contains("\nExec=\"/home/a b/x%%1\\\\$.AppImage\" --minimized\n"));
    }
}
