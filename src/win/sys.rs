//! Windows integration: paths, registry, launch at startup, single instance, command line.

use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::*;

pub const NAME: &str = "TPFanCtrl3";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const KEY: &str = "Software\\TPFanCtrl3";
const RUNNING: &str = "Global\\TPFanCtrl3.Running";
const QUIT: &str = "Global\\TPFanCtrl3.Quit";
const SHOW: &str = "Global\\TPFanCtrl3.Show";

/// The name field is a native control.
pub const DRAWS_EDIT: bool = false;
/// What people call the key with the logo.
pub const SUPER: &str = "Win";

/// Something the user has to do before the fan can be controlled.
pub struct Fix { pub title: &'static str, pub text: [&'static str; 2], pub button: &'static str }

pub fn fix(link: crate::engine::Link) -> Option<&'static Fix> {
    const DRIVER: Fix = Fix { title: "Driver needed", text: ["Install the free TVicPort driver.", "It connects by itself after that."], button: "Open download page" };
    const BLOCKED: Fix = Fix { title: "Driver blocked", text: ["TVicPort is installed, but", "Windows did not start it."], button: "What to do" };
    (link == crate::engine::Link::NoDriver).then_some(if blocked() { &BLOCKED } else { &DRIVER })
}
/// The page behind the button of `fix`.
pub fn fix_page() -> &'static str {
    if blocked() { "https://github.com/iairu/TPFanCtrl3#windows-does-not-start-tvicport" } else { "https://www.entechtaiwan.com/dev/port/index.shtm" }
}
fn blocked() -> bool { super::driver::BLOCKED.load(std::sync::atomic::Ordering::SeqCst) }

pub fn offers(_: crate::ui::Toggle) -> bool { true }

pub fn wide(s: &str) -> Vec<u16> { std::ffi::OsStr::new(s).encode_wide().chain([0]).collect() }

pub fn app_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Into::into)).unwrap_or_default()
}

/// Machine-wide: there is one fan, and the program always runs elevated.
pub fn data_dir() -> PathBuf {
    let d = PathBuf::from(std::env::var_os("ProgramData").unwrap_or("C:\\ProgramData".into())).join(NAME);
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn local_time() -> String {
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond)
}
pub fn local_date() -> String {
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
}

fn reg_string(key: &str, name: &str) -> String {
    let mut buf = [0u16; 256];
    let mut len = 512u32;
    let r = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, wide(key).as_ptr(), wide(name).as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr().cast(), &mut len) };
    if r != 0 { return String::new() }
    String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)])
}

/// The EC register map used here is specific to one laptop family, so check for it before writing.
pub fn recognised_hardware() -> bool {
    let k = "HARDWARE\\DESCRIPTION\\System\\BIOS";
    reg_string(k, "SystemManufacturer").eq_ignore_ascii_case("LENOVO")
        && ["SystemFamily", "SystemVersion"].iter().any(|v| reg_string(k, v).starts_with("ThinkPad"))
}

/// The installer writes the same two values, so its choices and the settings panel stay in step.
fn set_value(name: &str, value: &str) {
    let v = wide(value);
    unsafe { RegSetKeyValueW(HKEY_LOCAL_MACHINE, wide(KEY).as_ptr(), wide(name).as_ptr(), REG_SZ, v.as_ptr().cast(), v.len() as u32 * 2) };
}
pub fn basic_layout() -> bool { reg_string(KEY, "Layout") == "basic" }
pub fn set_basic_layout(b: bool) { set_value("Layout", if b { "basic" } else { "pro" }) }

/// How a shortcut reads on this keyboard: punctuation keys depend on the layout.
pub fn hotkey_text(h: crate::keys::Hotkey) -> String {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_CHAR, MapVirtualKeyW};
    let name = crate::keys::key_name(h.vk);
    let ch = if name.starts_with("Key") { (unsafe { MapVirtualKeyW(h.vk as u32, MAPVK_VK_TO_CHAR) }) & 0xFFFF } else { 0 };
    match char::from_u32(ch).filter(|c| !c.is_control() && !c.is_whitespace()) {
        Some(c) => format!("{}{}", crate::keys::mods_text(h.mods), c.to_uppercase()),
        None => h.text(),
    }
}

fn schtasks(args: &[&str]) -> bool {
    let exe = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join("System32\\schtasks.exe");
    std::process::Command::new(exe).args(args).creation_flags(CREATE_NO_WINDOW).output().is_ok_and(|o| o.status.success())
}

pub fn startup_enabled() -> bool { schtasks(&["/Query", "/TN", NAME]) }

fn xml(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;") }

fn task_xml(user: &str, exe: &str) -> String {
    let (user, exe) = (xml(user), xml(exe));
    format!(r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Starts TPFanCtrl3 when you sign in.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>--minimized</Arguments></Exec></Actions>
</Task>"#)
}

/// A scheduled task, because Windows does not auto-start programs that need elevation from the
/// Run key. Imported as XML since plain `schtasks /Create` refuses to start or keep running on battery.
pub fn set_startup(on: bool, user: Option<&str>) -> bool {
    let ok = if on {
        let env = |k| std::env::var(k).unwrap_or_default();
        let user = user.map(String::from).unwrap_or_else(|| format!("{}\\{}", env("USERDOMAIN"), env("USERNAME")));
        let exe = std::env::current_exe().unwrap_or_default();
        let bytes: Vec<u8> = std::iter::once(0xFEFF).chain(task_xml(&user, &exe.to_string_lossy()).encode_utf16()).flat_map(u16::to_le_bytes).collect();
        let file = data_dir().join("startup.xml");
        let _ = std::fs::remove_file(&file);
        let written = std::fs::OpenOptions::new().write(true).create_new(true).open(&file)
            .and_then(|mut f| std::io::Write::write_all(&mut f, &bytes)).is_ok();
        let ok = written && schtasks(&["/Create", "/TN", NAME, "/XML", &file.to_string_lossy(), "/F"]);
        let _ = std::fs::remove_file(&file);
        ok
    } else {
        schtasks(&["/Delete", "/TN", NAME, "/F"]) || !startup_enabled()
    };
    if ok { set_value("Startup", if on { "1" } else { "0" }) }
    ok
}

/// Claims the single-instance lock. `None` if another copy runs; it is asked to show itself.
pub fn claim_instance(show_other: bool) -> Option<()> {
    unsafe {
        let h = CreateMutexW(null(), 0, wide(RUNNING).as_ptr());
        if !h.is_null() && GetLastError() != ERROR_ALREADY_EXISTS { return Some(()) } // kept until exit
        if show_other { signal(SHOW); }
        None
    }
}

fn signal(name: &str) -> bool {
    unsafe {
        let e = OpenEventW(EVENT_MODIFY_STATE, 0, wide(name).as_ptr());
        if e.is_null() { return false }
        SetEvent(e);
        CloseHandle(e);
        true
    }
}

/// Runs `f(quit)` whenever another process asks this one to show itself or to quit.
/// Events rather than window messages, as the installer runs in another session.
pub fn listen(f: impl Fn(bool) + Send + 'static) {
    std::thread::spawn(move || unsafe {
        let e = [QUIT, SHOW].map(|n| CreateEventW(null(), 0, 0, wide(n).as_ptr()));
        if e.iter().any(|e| e.is_null()) { return }
        loop {
            match WaitForMultipleObjects(2, e.as_ptr(), 0, INFINITE) {
                WAIT_OBJECT_0 => f(true),
                1 => f(false),
                _ => return,
            }
        }
    });
}

/// Ask a running copy to exit and wait for it, so its files can be replaced.
pub fn quit_running() {
    if !signal(QUIT) { return }
    for _ in 0..80 {
        unsafe {
            let h = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, wide(RUNNING).as_ptr());
            if h.is_null() { break }
            CloseHandle(h);
        }
        std::thread::sleep(std::time::Duration::from_millis(125));
    }
    std::thread::sleep(std::time::Duration::from_millis(300)); // let the image file close
}

/// Handles the maintenance switches used by the installer. True if the process should exit.
pub fn maintenance(args: &[String]) -> bool {
    match args.first().map(String::as_str) {
        Some("--quit") => quit_running(),
        Some("--install-startup") => { set_startup(true, args.get(1).map(String::as_str)); }
        Some("--remove-startup") => { set_startup(false, None); }
        _ => return false,
    }
    true
}

pub fn set_priority(p: i32) {
    let class = match p {
        0 => IDLE_PRIORITY_CLASS,
        1 => BELOW_NORMAL_PRIORITY_CLASS,
        3 => ABOVE_NORMAL_PRIORITY_CLASS,
        4 => HIGH_PRIORITY_CLASS,
        _ => NORMAL_PRIORITY_CLASS,
    };
    unsafe { SetPriorityClass(GetCurrentProcess(), class) };
}
