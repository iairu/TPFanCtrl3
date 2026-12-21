//! What the Windows and the Linux front end have in common: files, tray face, crash handling.

use crate::config::*;
use crate::curve::label;
use crate::engine::{Handle, Link, Snapshot};
use crate::gfx::{Align, Canvas, r};
use crate::sys;
use crate::ui::{Cmd, RED, Ui};
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// How long to wait for the engine to hand the fan back.
pub const WAIT: Duration = Duration::from_secs(6);

pub fn load() -> Config {
    std::fs::read(sys::data_dir().join("config.ini")).map(|b| Config::parse(&String::from_utf8_lossy(&b))).unwrap_or_default()
}

pub fn save(cfg: &Config, engine: &Handle) {
    let file = sys::data_dir().join("config.ini");
    let tmp = file.with_extension("tmp");
    // Write then rename, so a crash or power loss cannot leave half a file.
    if let Err(e) = std::fs::write(&tmp, cfg.to_text()).and_then(|_| std::fs::rename(&tmp, &file)) {
        engine.note(format!("Could not save settings: {e}"));
    }
}

pub fn import(ui: &mut Ui, engine: &Handle, file: &Path) {
    match std::fs::read(file) {
        Ok(b) => {
            let n = ui.cfg.import_legacy(&String::from_utf8_lossy(&b));
            ui.dirty = true;
            ui.cmds.extend([Cmd::OnTop(ui.cfg.on_top), Cmd::Hotkeys]);
            engine.note(format!("Imported settings and {n} profile(s)."));
        }
        Err(e) => engine.note(format!("Import failed: {e}")),
    }
}

/// Add to a log file, starting a new one when it gets large.
pub fn append(file: &str, line: &str) {
    let path = sys::data_dir().join(file);
    let size = std::fs::metadata(&path).map_or(0, |m| m.len());
    if size > 5 << 20 { let _ = std::fs::rename(&path, path.with_extension("old")); }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        if size == 0 {
            let _ = write!(f, "{} {}\r\n", sys::local_date(), if file.ends_with("csv") { "time;s1..s12;fan1;fan2;register;max" } else { sys::VERSION });
        }
        let _ = f.write_all(line.as_bytes());
    }
}

pub fn on_panic(engine: &'static OnceLock<Mutex<Handle>>) {
    std::panic::set_hook(Box::new(move |info| {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(sys::data_dir().join("crash.log")) {
            let _ = writeln!(f, "{} {} v{}: {info}", sys::local_date(), sys::local_time(), sys::VERSION);
        }
        #[cfg(unix)]
        eprintln!("{}: {info}", sys::NAME);
        // The engine thread recovers by itself; for the main thread, have it return the fan.
        if std::thread::current().name() == Some("main") && let Some(e) = engine.get().and_then(|e| e.try_lock().ok()) { e.quit(WAIT); }
    }));
}

/// What the tray icon shows.
#[derive(Clone, PartialEq)]
pub struct Face { pub text: String, pub colour: u32, pub tip: String }

impl Face {
    pub fn of(ui: &Ui, s: &Snapshot) -> Face {
        let c = &ui.cfg;
        let text = if s.live() { ui.temp(s.max_temp).trim_end_matches('°').to_string() } else { "–".into() };
        let colour = match s.max_temp {
            _ if !s.live() => 0xFF3A3D42,
            _ if s.critical => RED,
            _ if c.tray_by_fan => {
                let k = 0x20 + (s.status.rpm[0].unwrap_or(0) as u32 / 1000).min(6) * 0x1C;
                0xFF000000 | k << 16 | k << 8 | k
            }
            t if t >= c.warn3 => RED,
            t if t >= c.warn2 => 0xFFB8761C,
            t if t >= c.warn1 => 0xFF6B5B2A,
            _ => if s.mode == MODE_FIRMWARE { 0xFF55595F } else { 0xFF212326 },
        };
        let mode = match s.mode {
            _ if s.critical => "critical override".to_string(),
            MODE_FIRMWARE => "firmware control".into(),
            MODE_MANUAL => "manual".into(),
            _ => c.active().name.clone(),
        };
        let tip = match s.link {
            Link::Ok { .. } => format!("{} · level {} · {} rpm\n{mode}", ui.temp(s.max_temp), label(s.status.fan_reg), s.status.rpm[0].unwrap_or(0)),
            Link::NoDriver => "No driver".into(),
            Link::Failing => "EC not responding".into(),
            Link::Starting => "Connecting…".into(),
        };
        Face { text, colour, tip }
    }

    /// The icon, `n` pixels wide and high.
    pub fn draw(&self, n: i32) -> Canvas {
        let mut c = Canvas::new(n, n, n as f32 / 16.0);
        c.fill(r(0.0, 0.0, 16.0, 16.0), self.colour);
        let ink = if self.colour & 0xFF00 > 0x9000 { 0xFF0C0D0E } else { 0xFFFFFFFF };
        c.text(r(-3.0, -0.5, 22.0, 16.0), &self.text, if self.text.len() > 2 { 9.0 } else { 12.0 }, true, ink, Align::Center);
        c.make_opaque();
        c
    }
}

pub fn alarm_text(ui: &Ui, s: &Snapshot) -> String {
    format!("{} reached. The firmware controls the fan until it cools down.", ui.temp(s.max_temp))
}
