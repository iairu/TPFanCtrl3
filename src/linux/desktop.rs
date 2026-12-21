//! Services of the desktop and the system: permission, suspend, lid, notifications, file dialog, tray.

use crate::common::Face;
use crate::config::{MODE_FIRMWARE, MODE_MANUAL, MODE_PROFILE};
use crate::engine::Handle;
use crate::sys::NAME;
use ksni::blocking::TrayMethods;
use ksni::menu::{CheckmarkItem, StandardItem};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedFd, OwnedObjectPath, OwnedValue, Value};

// ---- permission ----------------------------------------------------------------------------

fn as_root(script: &str) -> Result<i32, String> {
    let uid = unsafe { libc::getuid() };
    let mut c = Command::new(if uid == 0 { "/bin/sh" } else { "pkexec" });
    if uid != 0 { c.arg("/bin/sh"); }
    match c.args(["-c", script, "tpfanctrl3", &uid.to_string()]).status() {
        Ok(s) => match s.code() {
            Some(126 | 127) if uid != 0 => Err("Permission was not granted.".into()),
            c => Ok(c.unwrap_or(-1)),
        },
        Err(e) => Err(format!("Could not ask for permission: pkexec: {e}")),
    }
}

/// Let this user control the fan, permanently.
pub fn allow() -> Result<String, String> {
    match as_root(include_str!("allow.sh"))? {
        0 => Ok("Fan control is allowed.".into()),
        3 => Err("Restart the computer to finish allowing fan control.".into()),
        4 => Err("The kernel offers no fan control on this computer.".into()),
        c => Err(format!("Allowing fan control failed (code {c}).")),
    }
}

pub fn disallow() -> Result<String, String> {
    match as_root(include_str!("disallow.sh"))? {
        0 => Ok("Fan control is no longer allowed.".into()),
        c => Err(format!("Failed (code {c}).")),
    }
}

// ---- suspend and lid -----------------------------------------------------------------------

/// Reasons for which the firmware has the fan. It is only taken back once none is left.
struct Holds { engine: Handle, why: Mutex<Vec<&'static str>> }

impl Holds {
    fn set(&self, reason: &'static str, on: bool, end: &'static str) {
        let mut why = self.why.lock().unwrap_or_else(|e| e.into_inner());
        let had = why.contains(&reason);
        if on && !had {
            why.push(reason);
            self.engine.hold(reason, Duration::from_millis(1800));
        } else if !on && had {
            why.retain(|w| *w != reason);
            if why.is_empty() { self.engine.release(end) }
        }
    }
}

/// `lid_firmware`: the setting of that name.
pub fn watch_power(engine: Handle, lid_firmware: Arc<AtomicBool>) {
    let holds = Arc::new(Holds { engine, why: Mutex::default() });
    let h = holds.clone();
    std::thread::spawn(move || { let _ = watch_sleep(&h); });
    std::thread::spawn(move || {
        let Some(file) = std::fs::read_dir("/proc/acpi/button/lid").ok().and_then(|mut d| Some(d.next()?.ok()?.path().join("state"))) else { return };
        while let Ok(s) = std::fs::read_to_string(&file) {
            holds.set("Lid closed", s.contains("closed") && lid_firmware.load(SeqCst), "Lid opened");
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

fn watch_sleep(holds: &Holds) -> zbus::Result<()> {
    let bus = Connection::system()?;
    let login = Proxy::new(&bus, "org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager")?;
    // Suspend waits for this lock, so there is time to give the fan back.
    let delay = || login.call::<_, _, OwnedFd>("Inhibit", &("sleep", NAME, "Return the fan to the firmware", "delay")).ok();
    let mut signals = login.receive_signal("PrepareForSleep")?;
    let mut lock = delay();
    while let Some(m) = signals.next() {
        let Ok(asleep) = m.body().deserialize::<bool>() else { continue };
        if asleep { holds.set("Suspend", true, ""); drop(lock.take()) } else { lock = delay(); holds.set("Suspend", false, "Resume") }
    }
    Ok(())
}

// ---- dialogs and messages ------------------------------------------------------------------

pub fn notify(title: &str, text: &str, urgent: bool) {
    let (title, text) = (title.to_string(), text.to_string());
    std::thread::spawn(move || -> zbus::Result<()> {
        let hints = HashMap::from([("urgency", Value::from(if urgent { 2u8 } else { 1 }))]);
        Connection::session()?.call_method(Some("org.freedesktop.Notifications"), "/org/freedesktop/Notifications", Some("org.freedesktop.Notifications"), "Notify",
            &(NAME, 0u32, "", title, text, Vec::<&str>::new(), hints, -1i32))?;
        Ok(())
    });
}

/// Hand an address or folder to the desktop.
pub fn open(what: &std::ffi::OsStr) {
    if let Ok(mut c) = Command::new("xdg-open").arg(what).spawn() { std::thread::spawn(move || c.wait()); }
}

/// The desktop's file dialog. `Ok(None)` if the user cancelled.
pub fn pick_ini() -> zbus::Result<Option<PathBuf>> {
    let bus = Connection::session()?;
    let portal = Proxy::new(&bus, "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.FileChooser")?;
    // The answer arrives on an object whose name is known beforehand, so nothing can be missed.
    let sender = bus.unique_name().map(|n| n.trim_start_matches(':').replace('.', "_")).unwrap_or_default();
    let token = format!("tpfanctrl3_{}", std::process::id());
    let request = Proxy::new(&bus, "org.freedesktop.portal.Desktop", format!("/org/freedesktop/portal/desktop/request/{sender}/{token}"), "org.freedesktop.portal.Request")?;
    let mut answers = request.receive_signal("Response")?;
    let filter = |name: &'static str, glob: &'static str| (name, vec![(0u32, glob)]);
    let options = HashMap::from([
        ("handle_token", Value::from(token.as_str())),
        ("filters", Value::from(vec![filter("Settings (*.ini)", "*.ini"), filter("All files", "*")])),
    ]);
    portal.call::<_, _, OwnedObjectPath>("OpenFile", &("", "Import settings", options))?;
    let Some(m) = answers.next() else { return Ok(None) };
    let (code, mut results): (u32, HashMap<String, OwnedValue>) = m.body().deserialize()?;
    if code != 0 { return Ok(None) }
    let uris: Vec<String> = results.remove("uris").and_then(|v| v.try_into().ok()).unwrap_or_default();
    Ok(uris.first().and_then(|u| u.strip_prefix("file://")).map(from_uri))
}

fn from_uri(s: &str) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        let code = (b[i] == b'%').then(|| s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(code.unwrap_or(b[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    std::ffi::OsString::from_vec(out).into()
}

// ---- tray ----------------------------------------------------------------------------------

pub enum Click { Toggle, Show, Mode(i32), Profile(usize), Exit }

pub struct Tray {
    pub face: Face,
    pub mode: i32,
    pub level: String,
    pub profiles: Vec<String>,
    pub active: usize,
    pub click: Arc<dyn Fn(Click) + Send + Sync>,
    /// Is there a tray that shows the icon?
    pub shown: Arc<AtomicBool>,
}

pub type TrayHandle = ksni::blocking::Handle<Tray>;

impl Tray {
    /// Everything that is visible, to skip needless updates.
    pub fn differs(&self, o: &Tray) -> bool {
        (&self.face, self.mode, &self.level, &self.profiles, self.active) != (&o.face, o.mode, &o.level, &o.profiles, o.active)
    }
    pub fn start(self) -> Option<TrayHandle> {
        let shown = self.shown.clone();
        // At login the tray may start later than this program; it is then picked up when it appears.
        let h = self.assume_sni_available(true).spawn().ok();
        if h.is_none() { shown.store(false, SeqCst) }
        h
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String { NAME.into() }
    fn title(&self) -> String { NAME.into() }
    fn category(&self) -> ksni::Category { ksni::Category::Hardware }
    fn watcher_online(&self) { self.shown.store(true, SeqCst) }
    fn watcher_offline(&self, _: ksni::OfflineReason) -> bool { self.shown.store(false, SeqCst); true }
    fn activate(&mut self, _: i32, _: i32) { (self.click)(Click::Toggle) }
    fn tool_tip(&self) -> ksni::ToolTip { ksni::ToolTip { title: NAME.into(), description: self.face.tip.clone(), ..Default::default() } }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        [22, 44].map(|n| {
            let mut c = self.face.draw(n);
            // BGRA to ARGB
            let data = c.pixels().chunks_exact(4).flat_map(|p| [p[3], p[2], p[1], p[0]]).collect();
            ksni::Icon { width: n, height: n, data }
        }).into()
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        let item = |label: &str, click: fn() -> Click| StandardItem { label: label.into(), activate: Box::new(move |t: &mut Self| (t.click)(click())), ..Default::default() }.into();
        // Underscores mark shortcut letters in these menus.
        let check = |label: &str, checked, click: Box<dyn Fn() -> Click + Send>| CheckmarkItem {
            label: label.replace('_', "__"), checked, activate: Box::new(move |t: &mut Self| (t.click)(click())), ..Default::default()
        }.into();
        let mut m = vec![
            item("Open TPFanCtrl3", || Click::Show),
            ksni::MenuItem::Separator,
            check("Firmware control", self.mode == MODE_FIRMWARE, Box::new(|| Click::Mode(MODE_FIRMWARE))),
            check(&format!("Manual, level {}", self.level), self.mode == MODE_MANUAL, Box::new(|| Click::Mode(MODE_MANUAL))),
            ksni::MenuItem::Separator,
        ];
        for (i, n) in self.profiles.iter().enumerate() { m.push(check(n, self.mode == MODE_PROFILE && i == self.active, Box::new(move || Click::Profile(i)))) }
        m.push(ksni::MenuItem::Separator);
        m.push(item("Exit", || Click::Exit));
        m
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn decodes_file_addresses() {
        assert_eq!(super::from_uri("/home/a%20b/%C5%A1.ini"), std::path::PathBuf::from("/home/a b/š.ini"));
        assert_eq!(super::from_uri("/100%"), std::path::PathBuf::from("/100%"));
    }
}
