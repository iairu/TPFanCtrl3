//! Fan control through the kernel's own driver for these laptops (thinkpad_acpi).
//!
//! Preferred to port I/O because the kernel already talks to the controller, serialises access to it, knows which
//! models have a second fan, and has a watchdog: if this program dies, the kernel gives the fan back by itself.

use crate::config::{Config, SENSORS};
use crate::curve::{AUTO, FULL};
use crate::ec::{Fan, ReadOptions, Res, Status, satisfied};
use crate::engine::OpenError;
use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Duration;

pub const FAN: &str = "/proc/acpi/ibm/fan";
const THERMAL: &str = "/proc/acpi/ibm/thermal";

/// The kernel's files, replaceable for the tests.
trait Files {
    fn fan(&self) -> Res<String>;
    fn thermal(&self) -> Res<String>;
    fn second_rpm(&self) -> Option<u16>;
    fn allowed(&self) -> bool;
    fn command(&self, c: &str) -> Res<()>;
}

struct Kernel { fan2: RefCell<Option<PathBuf>> }

fn read(p: &str) -> Res<String> { std::fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).map_err(|e| format!("{p}: {e}")) }

fn open_for_writing() -> std::io::Result<std::fs::File> { std::fs::OpenOptions::new().write(true).open(FAN) }

impl Files for Kernel {
    fn fan(&self) -> Res<String> { read(FAN) }
    fn thermal(&self) -> Res<String> { read(THERMAL) }
    fn second_rpm(&self) -> Option<u16> {
        let read = || std::fs::read_to_string(self.fan2.borrow().as_ref()?).ok()?.trim().parse().ok();
        // The path changes when the kernel driver is loaded again.
        read().or_else(|| { self.fan2.replace(second_fan()); read() })
    }
    fn allowed(&self) -> bool { open_for_writing().is_ok() }
    fn command(&self, c: &str) -> Res<()> {
        use std::io::Write;
        open_for_writing().and_then(|mut f| f.write_all(c.as_bytes())).map_err(|e| format!("“{c}” was refused: {e}"))
    }
}

struct KernelFan {
    files: Box<dyn Files>,
    writable: bool,
    /// Level last seen or set. Some models do not report it.
    level: u8,
    /// Set by this program and not given back since.
    ours: bool,
    watchdog: u64,
    settle: Duration,
}

/// What the fan file says: level, speed, and whether levels can be set.
fn parse_fan(text: &str) -> (Option<u8>, Option<u16>, bool) {
    let (mut level, mut rpm, mut commands) = (None, None, false);
    for line in text.lines() {
        // Some kernels pad values with NUL characters.
        let Some((k, v)) = line.split_once(':').map(|(k, v)| (k.trim(), v.trim_matches(|c: char| c.is_whitespace() || c == '\0'))) else { continue };
        match k {
            "level" => level = match v {
                "auto" => Some(AUTO),
                "disengaged" | "full-speed" => Some(FULL),
                n => n.parse().ok().filter(|n| *n <= 7),
            },
            "speed" => rpm = v.parse().ok().filter(|v| *v <= 0x1FFF),
            "commands" => commands |= v.starts_with("level"),
            _ => {}
        }
    }
    (level, rpm, commands)
}

fn parse_thermal(text: &str, n: usize) -> [Option<i32>; SENSORS] {
    let mut out = [None; SENSORS];
    let values = text.split_once("temperatures:").map_or("", |t| t.1);
    for (o, v) in out.iter_mut().zip(values.split_whitespace()).take(n) { *o = v.parse().ok().filter(|t| (1..128).contains(t)) }
    out
}

impl KernelFan {
    fn new(files: Box<dyn Files>) -> KernelFan {
        KernelFan { files, writable: false, level: AUTO, ours: false, watchdog: 120, settle: Duration::from_millis(100) }
    }

    fn set(&mut self, level: u8) -> Res<()> {
        self.files.command(&match level {
            _ if level & AUTO != 0 => "level auto,watchdog 0".into(),
            _ if level & FULL != 0 => format!("watchdog {},level disengaged", self.watchdog),
            n => format!("watchdog {},level {n}", self.watchdog),
        })?;
        self.ours = level & AUTO == 0;
        std::thread::sleep(self.settle);
        let got = parse_fan(&self.files.fan()?).0;
        self.level = got.unwrap_or(level);
        if satisfied(self.level, level) { Ok(()) } else { Err(format!("the fan stayed at 0x{:02X} instead of 0x{level:02X}", self.level)) }
    }
}

impl Fan for KernelFan {
    fn describe(&self) -> String { "Kernel fan driver".into() }

    fn status(&mut self, o: ReadOptions) -> Res<Status> {
        let (level, rpm, commands) = parse_fan(&self.files.fan()?);
        self.writable = commands && self.files.allowed();
        self.level = level.unwrap_or(self.level);
        Ok(Status {
            fan_reg: self.level,
            fan2_reg: None,
            rpm: [rpm, if o.dual_fan { self.files.second_rpm().filter(|v| *v <= 0x1FFF) } else { None }],
            temps: parse_thermal(&self.files.thermal()?, if o.ext_sensors { SENSORS } else { 8 }),
        })
    }

    fn set_fan(&mut self, level: u8, _: bool) -> Res<()> {
        let mut r = Ok(());
        for _ in 0..3 {
            r = self.set(level);
            if r.is_ok() { break }
            std::thread::sleep(self.settle * 2);
        }
        r
    }

    fn writable(&self) -> bool { self.writable }

    fn alive(&mut self, next: Duration) {
        self.watchdog = (next.as_secs() * 4).clamp(30, 120);
        // If this fails the kernel takes the fan back, and the next cycle finds and corrects that.
        if self.ours { let _ = self.files.command(&format!("watchdog {}", self.watchdog)); }
    }
}

/// Speed of the second fan, which only the kernel's hardware monitoring interface reports.
fn second_fan() -> Option<PathBuf> {
    std::fs::read_dir("/sys/class/hwmon").ok()?.flatten().map(|d| d.path())
        .find(|d| std::fs::read_to_string(d.join("name")).is_ok_and(|n| n.trim() == "thinkpad"))
        .map(|d| d.join("fan2_input")).filter(|f| f.exists())
}

pub fn open(_: &Config) -> Result<Box<dyn Fan>, OpenError> {
    if !std::path::Path::new(FAN).exists() { return Err(OpenError::NoDriver("The kernel offers no fan control on this computer.".into())) }
    Ok(Box::new(KernelFan::new(Box::new(Kernel { fan2: None.into() }))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    /// Follows the kernel's rules: commands separated by commas, every one of them restarts the watchdog.
    struct Fake { level: String, watchdog: u32, restarts: u32, allowed: bool, thermal: String }
    struct Shared(Rc<RefCell<Fake>>);
    impl Files for Shared {
        fn fan(&self) -> Res<String> {
            let f = self.0.borrow();
            Ok(format!("status:\t\tenabled\nspeed:\t\t3210\nlevel:\t\t{}\n{}", f.level,
                if f.allowed { "commands:\tlevel <level> (<level> is 0-7, auto, disengaged, full-speed)\ncommands:\tenable, disable\n" } else { "" }))
        }
        fn thermal(&self) -> Res<String> { Ok(self.0.borrow().thermal.clone()) }
        fn second_rpm(&self) -> Option<u16> { Some(65535) }
        fn allowed(&self) -> bool { self.0.borrow().allowed }
        fn command(&self, c: &str) -> Res<()> {
            let mut f = self.0.borrow_mut();
            for c in c.split(',') {
                if let Some(l) = c.strip_prefix("level ") { f.level = l.into() }
                else if let Some(w) = c.strip_prefix("watchdog ") { f.watchdog = w.parse().unwrap(); assert!(f.watchdog <= 120) }
                else { return Err("EINVAL".into()) }
                f.restarts += 1;
            }
            Ok(())
        }
    }
    fn fan() -> (KernelFan, Rc<RefCell<Fake>>) {
        let f = Rc::new(RefCell::new(Fake { level: "auto".into(), watchdog: 0, restarts: 0, allowed: true,
            thermal: "temperatures:\t61 -128 0 43 50 -128 33 -128 47 52 -128 -128 -128 -128 -128 -128\n".into() }));
        let mut k = KernelFan::new(Box::new(Shared(f.clone())));
        k.settle = Duration::ZERO;
        (k, f)
    }
    const O: ReadOptions = ReadOptions { dual_fan: true, ext_sensors: true, twr: false };

    #[test]
    fn reads_the_kernel_files() {
        let (mut k, f) = fan();
        let s = k.status(O).unwrap();
        assert_eq!((s.fan_reg, s.rpm), (AUTO, [Some(3210), None]));
        assert_eq!(s.temps[..10], [Some(61), None, None, Some(43), Some(50), None, Some(33), None, Some(47), Some(52)]);
        assert_eq!(k.status(ReadOptions { ext_sensors: false, ..O }).unwrap().temps[8], None);
        assert!(k.writable());
        f.borrow_mut().allowed = false;
        k.status(O).unwrap();
        assert!(!k.writable());
        f.borrow_mut().thermal = "temperatures:\tnot supported\n".into();
        assert_eq!(k.status(O).unwrap().temps, [None; SENSORS]);
        assert_eq!(parse_fan("status:\t\tnot supported\n"), (None, None, false));
        assert_eq!(parse_fan("level:\t\t3\0\0\nspeed:\t\t65535\n"), (Some(3), None, false));
    }
    #[test]
    fn the_watchdog_runs_only_while_the_fan_is_ours() {
        let (mut k, f) = fan();
        k.alive(Duration::from_secs(3));
        assert_eq!(f.borrow().restarts, 0);
        for (level, text) in [(3, "3"), (FULL, "disengaged"), (0, "0")] {
            k.set_fan(level, true).unwrap();
            assert_eq!((f.borrow().level.as_str(), f.borrow().watchdog), (text, 30));
        }
        let before = f.borrow().restarts;
        k.alive(Duration::from_secs(20));
        assert_eq!((f.borrow().restarts, f.borrow().watchdog), (before + 1, 80));
        k.set_fan(AUTO, true).unwrap();
        assert_eq!((f.borrow().level.as_str(), f.borrow().watchdog), ("auto", 0));
        let before = f.borrow().restarts;
        k.alive(Duration::from_secs(3));
        assert_eq!(f.borrow().restarts, before);
    }
}
