//! The control loop. Owns the EC, runs on its own thread, and publishes snapshots to the UI.
//!
//! Safety rules, in priority order:
//! 1. On quit, suspend, lid close, or a crash the fan goes back to firmware control.
//! 2. At or above `critical` the fan goes back to firmware control whatever the mode.
//! 3. If the EC cannot be read (or shows no plausible temperature) `max_read_errors`
//!    times in a row, the fan goes back to firmware control until readings return.
//! 4. Unrecognised hardware is never written to unless `force` is set.

use crate::config::*;
use crate::curve::{self, AUTO, rank};
use crate::ec::{Fan, ReadOptions, Status, satisfied};
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const HISTORY: usize = 600;
const LOG_LINES: usize = 200;
/// Degrees below `critical` before the normal mode resumes.
const CRITICAL_RELEASE: i32 = 8;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Link {
    Starting,
    NoDriver,
    /// Connected; `writable` is false on unrecognised hardware.
    Ok { writable: bool },
    Failing,
}

#[derive(Clone)]
pub struct Snapshot {
    pub link: Link,
    pub driver: String,
    pub status: Status,
    pub temps: [Option<i32>; SENSORS], // offsets applied
    pub max_temp: i32,
    pub max_sensor: usize,
    /// Mode in effect; differs from the config after a manual-mode timeout.
    pub mode: i32,
    pub active_point: Option<usize>,
    pub critical: bool,
    pub history: VecDeque<(i32, u16)>,
    pub log: VecDeque<(String, String)>,
    /// Counts entries into the critical state, so the UI can notify once per event.
    pub alarms: u32,
    /// Counts manual-mode timeouts. A counter, not a comparison of modes: a snapshot may predate
    /// a mode change the UI has just made.
    pub fallbacks: u32,
}

impl Default for Snapshot {
    fn default() -> Self {
        Snapshot {
            link: Link::Starting, driver: String::new(), status: Status::default(), temps: [None; SENSORS],
            max_temp: 0, max_sensor: 0, mode: MODE_FIRMWARE, active_point: None, critical: false,
            history: VecDeque::new(), log: VecDeque::new(), alarms: 0, fallbacks: 0,
        }
    }
}

impl Snapshot {
    pub fn live(&self) -> bool { matches!(self.link, Link::Ok { .. }) && self.max_temp > 0 }
}

pub enum OpenError { NoDriver(String) }

/// What the engine needs from the platform.
pub trait Host: Send {
    fn open(&mut self, cfg: &Config) -> Result<Box<dyn Fan>, OpenError>;
    /// May this machine's EC be written to?
    fn recognised(&self) -> bool;
    fn changed(&self);
    fn beep(&self, freq: i32, ms: i32);
    fn time(&self) -> String;
    fn append(&self, file: &str, line: &str);
}

pub enum Cmd {
    Config(Box<Config>),
    /// Give the fan to the firmware and stay hands-off until `Release`; acknowledged when done.
    Hold(&'static str, SyncSender<bool>),
    Release(&'static str),
    /// Add a line to the event log.
    Note(String),
    /// Ends the engine, unless the fan could not be returned to the firmware.
    Quit(SyncSender<bool>),
}

#[derive(Clone)]
pub struct Handle {
    tx: Sender<Cmd>,
    snap: Arc<Mutex<Snapshot>>,
}

impl Handle {
    pub fn snapshot(&self) -> MutexGuard<'_, Snapshot> { self.snap.lock().unwrap_or_else(|e| e.into_inner()) }
    pub fn configure(&self, c: &Config) { let _ = self.tx.send(Cmd::Config(Box::new(c.clone()))); }
    pub fn note(&self, text: String) { let _ = self.tx.send(Cmd::Note(text)); }
    pub fn release(&self, why: &'static str) { let _ = self.tx.send(Cmd::Release(why)); }
    fn ask(&self, wait: Duration, cmd: impl FnOnce(SyncSender<bool>) -> Cmd) -> bool {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.tx.send(cmd(tx)).is_err() || rx.recv_timeout(wait).unwrap_or(false)
    }
    /// True once the firmware has the fan.
    pub fn hold(&self, why: &'static str, wait: Duration) -> bool { self.ask(wait, |tx| Cmd::Hold(why, tx)) }
    pub fn quit(&self, wait: Duration) -> bool { self.ask(wait, Cmd::Quit) }
}

pub fn spawn(cfg: Config, host: impl Host + 'static) -> Handle {
    let (tx, rx) = channel();
    let snap = Arc::new(Mutex::new(Snapshot { mode: cfg.mode, ..Default::default() }));
    let handle = Handle { tx, snap: snap.clone() };
    std::thread::spawn(move || {
        let mut e = Engine::new(cfg, host, snap);
        if catch_unwind(AssertUnwindSafe(|| e.run(&rx))).is_err() {
            e.log("Internal error in the control loop. Fan returned to firmware.");
            e.dead = true;
            loop {
                let ok = e.give_back();
                e.publish(|s| s.link = Link::Failing);
                match rx.recv() {
                    Ok(Cmd::Quit(ack)) => { let _ = ack.send(ok); if ok { return } }
                    Ok(Cmd::Hold(_, ack)) => { let _ = ack.send(ok); }
                    Ok(_) => {}
                    Err(_) => return,
                }
            }
        }
    });
    handle
}

struct Engine<H: Host> {
    cfg: Config,
    host: H,
    snap: Arc<Mutex<Snapshot>>,
    ec: Option<Box<dyn Fan>>,
    next_open: Instant,
    last_open_error: String,
    errors: i32,
    point: Option<usize>,
    /// Profile id and points the active index belongs to.
    curve: (String, Vec<curve::Point>),
    held: bool,
    critical: bool,
    last_reg: Option<u8>,
    write_failures: u32,
    steady: curve::Steady,
    ticked: Instant,
    /// Times in a row that the second fan had left its level by itself.
    strays: u32,
    /// Times the firmware changed the level behind our back.
    overruled: u32,
    /// Speeds of the first fan since the level last changed.
    speeds: Vec<u16>,
    touched: bool,
    dead: bool,
}

impl<H: Host> Engine<H> {
    fn new(cfg: Config, host: H, snap: Arc<Mutex<Snapshot>>) -> Self {
        Engine {
            next_open: Instant::now() + Duration::from_secs(cfg.start_delay as u64),
            cfg, host, snap, ec: None, last_open_error: String::new(), errors: 0, point: None,
            curve: Default::default(), held: false, critical: false, last_reg: None, write_failures: 0,
            steady: Default::default(), ticked: Instant::now(), strays: 0, overruled: 0, speeds: vec![],
            touched: false, dead: false,
        }
    }

    fn publish(&self, f: impl FnOnce(&mut Snapshot)) {
        f(&mut self.snap.lock().unwrap_or_else(|e| e.into_inner()));
        self.host.changed();
    }

    fn log(&self, text: impl Into<String>) {
        let (text, time) = (text.into(), self.host.time());
        if self.cfg.log_file { self.host.append("TPFanCtrl3.log", &format!("[{time}] {text}\r\n")) }
        self.publish(|s| {
            s.log.push_back((time, text));
            if s.log.len() > LOG_LINES { s.log.pop_front(); }
        });
    }

    fn run(&mut self, rx: &Receiver<Cmd>) {
        if self.cfg.start_delay > 0 { self.log(format!("Waiting {} s before touching the EC.", self.cfg.start_delay)) }
        let mut due = Instant::now();
        loop {
            match rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
                Ok(Cmd::Config(c)) => {
                    self.configure(*c);
                    // Dragging a point sends many configs; act on the last one.
                    due = due.min(Instant::now() + Duration::from_millis(120));
                    continue;
                }
                Ok(Cmd::Note(t)) => { self.log(t); continue }
                Ok(Cmd::Hold(why, ack)) => {
                    if !self.held { self.log(format!("{why}: firmware control.")) }
                    self.held = true;
                    let _ = ack.send(self.give_back());
                    continue;
                }
                Ok(Cmd::Release(why)) => {
                    if self.held { self.log(format!("{why}: resuming.")) }
                    self.held = false;
                    self.point = None;
                    due = Instant::now();
                    continue;
                }
                Ok(Cmd::Quit(ack)) => {
                    self.held = true;
                    let ok = self.give_back();
                    let _ = ack.send(ok);
                    if ok { return }
                    continue;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => { self.give_back(); return }
            }
            self.tick();
            due = Instant::now() + Duration::from_secs(self.cfg.cycle as u64);
        }
    }

    fn configure(&mut self, c: Config) {
        if c.mode != self.cfg.mode {
            self.log(match c.mode {
                MODE_FIRMWARE => "Mode: firmware".to_string(),
                MODE_MANUAL => format!("Mode: manual, level {}", curve::label(c.manual_level as u8)),
                _ => format!("Mode: profile “{}”", c.active().name),
            });
        } else if c.mode == MODE_PROFILE && c.profile != self.cfg.profile {
            self.log(format!("Profile “{}”", c.active().name));
        }
        if c.driver != self.cfg.driver { self.give_back(); self.ec = None; }
        self.cfg = c;
        self.publish(|s| s.mode = self.cfg.mode);
    }

    fn writable(&self) -> bool { (self.cfg.force || self.host.recognised()) && self.ec.as_ref().is_none_or(|e| e.writable()) }

    /// Return the fan to the firmware. True if that is where it is now.
    fn give_back(&mut self) -> bool {
        self.point = None;
        if !self.touched { return true } // never changed anything, nothing to undo
        let dual = self.cfg.dual_fan;
        let Some(ec) = &mut self.ec else { return false };
        match ec.set_fan(AUTO, dual) {
            Ok(()) => { self.touched = false; self.last_reg = Some(AUTO); true }
            Err(e) => {
                if !self.dead { self.log(format!("Could not return the fan to firmware: {e}")) }
                false
            }
        }
    }

    fn connect(&mut self) -> bool {
        if self.ec.is_some() { return true }
        if Instant::now() < self.next_open { return false }
        self.next_open = Instant::now() + Duration::from_secs(5);
        match self.host.open(&self.cfg) {
            Ok(ec) => { self.ec = Some(ec); self.errors = 0; self.last_open_error.clear(); true }
            Err(OpenError::NoDriver(e)) => {
                if e != self.last_open_error { self.log(e.clone()); self.last_open_error = e }
                self.publish(|s| s.link = Link::NoDriver);
                false
            }
        }
    }

    fn tick(&mut self) {
        if !self.connect() { return }
        let o = ReadOptions { dual_fan: self.cfg.dual_fan && self.writable(), ext_sensors: self.cfg.ext_sensors, twr: self.cfg.twr };
        let ec = self.ec.as_mut().unwrap();
        let read = ec.status(o);
        let read = read.map(|s| (s, self.evaluate(&s)));
        match read {
            Ok((s, Some(v))) => self.good(s, v),
            Ok((_, None)) => self.bad("no plausible temperature reading".into()),
            Err(e) => self.bad(e),
        }
    }

    fn bad(&mut self, why: String) {
        self.errors += 1;
        if self.errors == 1 || self.errors == self.cfg.max_read_errors { self.log(format!("Read error {}: {why}", self.errors)) }
        if self.errors >= self.cfg.max_read_errors {
            if self.errors == self.cfg.max_read_errors {
                self.log("Too many read errors. Returning the fan to firmware.");
            }
            self.give_back();
            self.publish(|s| s.link = Link::Failing);
        }
    }

    /// Offsets applied, plus the hottest non-ignored sensor. `None` if there is no usable reading.
    fn evaluate(&self, s: &Status) -> Option<([Option<i32>; SENSORS], i32, usize)> {
        let mut temps = s.temps;
        for (t, o) in temps.iter_mut().zip(&self.cfg.offsets) {
            if let Some(v) = t && !(o.lo != o.hi && (o.lo..=o.hi).contains(v)) { *v -= o.degrees }
        }
        let (i, t) = (0..SENSORS).filter(|&i| !self.cfg.ignored(i)).filter_map(|i| temps[i].map(|t| (i, t)))
            .max_by_key(|&(i, t)| (t, std::cmp::Reverse(i)))?;
        (t > 0).then_some((temps, t, i))
    }

    fn good(&mut self, s: Status, (temps, max, sensor): ([Option<i32>; SENSORS], i32, usize)) {
        let writable = self.writable();
        let driver = self.ec.as_ref().unwrap().describe();
        let was = self.snap.lock().unwrap_or_else(|e| e.into_inner()).link;
        if was != (Link::Ok { writable }) {
            self.log(format!("Connected: {driver}."));
            if let Some(c) = self.ec.as_ref().unwrap().caution() { self.log(c) }
            let known = self.cfg.force || self.host.recognised();
            if !writable { self.log(if known { "Not allowed to control the fan. Monitoring only." } else { "Hardware not recognised. Monitoring only." }) }
        }
        self.errors = 0;

        if self.cfg.mode == MODE_MANUAL && max >= self.cfg.manual_exit {
            self.log(format!("{max} °C reached the manual limit. Switching to profile “{}”.", self.cfg.active().name));
            self.cfg.mode = MODE_PROFILE;
            self.point = None;
            self.publish(|s| s.fallbacks += 1);
        }
        let was = self.critical;
        self.critical = max >= self.cfg.critical || was && max > self.cfg.critical - CRITICAL_RELEASE;
        if self.critical && !was { self.log(format!("Critical: {max} °C. Firmware takes over.")) }
        if was && !self.critical { self.log("Temperature is safe again."); self.point = None }

        let target = if self.held || self.critical { AUTO } else {
            match self.cfg.mode {
                MODE_MANUAL => self.cfg.manual_level as u8,
                MODE_PROFILE => {
                    let p = self.cfg.active();
                    if self.curve.0 != p.id || self.curve.1 != p.points {
                        self.curve = (p.id.clone(), p.points.clone());
                        self.point = None;
                    }
                    let dt = self.ticked.elapsed().as_secs_f32().clamp(0.5, 60.0);
                    self.point = if self.cfg.steady { self.steady.step(&self.curve.1, max, self.point, dt) } else { curve::step(&self.curve.1, max, self.point) };
                    self.point.map_or(AUTO, |i| self.curve.1[i].level)
                }
                _ => AUTO,
            }
        };
        if self.cfg.mode != MODE_PROFILE || self.critical || self.held { self.point = None }

        self.ticked = Instant::now();

        let mut s = s;
        // Not every model reports the second fan's level, so stop insisting if setting it does not help.
        let stray = target & AUTO == 0 && self.strays < 3 && s.fan2_reg.is_some_and(|r| !satisfied(r, target));
        if writable && s.fan2_reg.is_some() {
            if !stray { if self.strays < 3 { self.strays = 0 } } else if self.last_reg == Some(target) {
                self.strays += 1;
                if self.strays == 1 { self.log(format!("The second fan was at level {} instead of {}. Setting it again.", curve::label(s.fan2_reg.unwrap()), curve::label(target))) }
                if self.strays == 3 { self.log("The second fan does not keep the level.") }
            }
        }
        if writable && target & AUTO == 0 && self.touched && self.last_reg == Some(target) && !satisfied(s.fan_reg, target) {
            self.overruled += 1;
            if self.overruled == 1 || self.overruled % 100 == 0 {
                self.log(format!("The firmware changed the fan level from {} to {} ({}×). Setting it again.", curve::label(target), curve::label(s.fan_reg), self.overruled));
            }
        }
        if writable { self.watch_speed(target, s.rpm[0]) }
        if writable && (!satisfied(s.fan_reg, target) || stray) {
            self.touched = true;
            let dual = self.cfg.dual_fan;
            match self.ec.as_mut().unwrap().set_fan(target, dual) {
                Ok(()) => {
                    // Firmware resetting the register every cycle must not flood the log.
                    if self.last_reg != Some(target) { self.log(format!("Fan level {} at {max} °C", curve::label(target))) }
                    if self.cfg.beep && self.last_reg != Some(target) { self.host.beep(self.cfg.beep_freq, self.cfg.beep_ms) }
                    self.last_reg = Some(target);
                    self.write_failures = 0;
                    s.fan_reg = target;
                }
                Err(e) => {
                    self.write_failures += 1;
                    if self.write_failures == 1 || self.write_failures % 100 == 0 { self.log(format!("Could not set the fan: {e}")) }
                }
            }
            if target & AUTO != 0 && self.write_failures == 0 { self.touched = false }
        }

        self.ec.as_mut().unwrap().alive(Duration::from_secs(self.cfg.cycle as u64));
        if self.cfg.log_csv { self.csv(&s, &temps, max) }
        let dual = self.cfg.dual_fan && writable;
        let (mode, point, critical) = (self.cfg.mode, self.point, self.critical);
        self.publish(|n| {
            n.link = Link::Ok { writable };
            n.driver = driver;
            // An implausible speed reading means "unchanged", as in the C++ version.
            for i in 0..=dual as usize { s.rpm[i] = s.rpm[i].or(n.status.rpm[i]) }
            n.status = s;
            (n.temps, n.max_temp, n.max_sensor) = (temps, max, sensor);
            (n.mode, n.active_point, n.critical) = (mode, point, critical);
            if critical && !was { n.alarms += 1 }
            n.history.push_back((max, s.rpm[0].unwrap_or(0)));
            if n.history.len() > HISTORY { n.history.pop_front(); }
        });
    }

    /// Notes in the log when the fan does not keep its speed although its level stays the same, which only the firmware can cause.
    fn watch_speed(&mut self, target: u8, rpm: Option<u16>) {
        if self.last_reg != Some(target) || target & AUTO != 0 || rank(target) == 0 { self.speeds.clear(); return }
        self.speeds.extend(rpm);
        // The first few readings belong to the change of speed, then it takes a minute or so to judge.
        if self.speeds.len() != 25 { return }
        let (lo, hi) = self.speeds[5..].iter().fold((u16::MAX, 0), |(a, b), &v| (a.min(v), b.max(v)));
        if hi as u32 * 100 > lo as u32 * 115 {
            self.log(format!("Fan 1 varies between {lo} and {hi} rpm although its level stays at {}.", curve::label(target)));
        }
    }

    fn csv(&self, s: &Status, temps: &[Option<i32>; SENSORS], max: i32) {
        let t: Vec<String> = temps.iter().map(|t| t.unwrap_or(0).to_string()).collect();
        self.host.append("TPFanCtrl3.csv", &format!("{};{};{};{};{};{max}\r\n", self.host.time(), t.join(";"),
            s.rpm[0].unwrap_or(0), s.rpm[1].unwrap_or(0), s.fan_reg));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ec::{Ec, PortIo, Res};
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

    /// Register-level EC on the ACPI ports with directly settable temperature.
    #[derive(Default)]
    struct Fake { ram: Vec<u8>, phase: u8, addr: u8, out: Option<u8>, dead: bool, writes: u32 }
    #[derive(Clone)]
    struct Io(Arc<Mutex<Fake>>);
    impl PortIo for Io {
        fn name(&self) -> &'static str { "fake" }
        fn pairs(&self) -> Vec<(u16, u16)> { vec![crate::ec::ACPI] }
        fn inb(&self, port: u16) -> Res<u8> {
            let mut f = self.0.lock().unwrap();
            if f.dead { return Err("dead".into()) }
            Ok(if port == 0x66 { f.out.is_some() as u8 } else { f.out.take().unwrap_or(0) })
        }
        fn outb(&self, port: u16, v: u8) -> Res<()> {
            let mut f = self.0.lock().unwrap();
            match (port, f.phase) {
                (0x66, _) => f.phase = v & 1 | 2,
                (_, 2) => { f.out = Some(f.ram[v as usize]); f.phase = 0 }
                (_, 3) => { f.addr = v; f.phase = 4 }
                (_, 4) => { let a = f.addr as usize; f.ram[a] = v; f.phase = 0; f.writes += 1 }
                _ => {}
            }
            Ok(())
        }
    }
    struct TestHost { io: Io, known: bool, boom: Arc<AtomicBool> }
    impl Host for TestHost {
        fn open(&mut self, _: &Config) -> Result<Box<dyn Fan>, OpenError> {
            let mut e = Ec::new(Box::new(self.io.clone()));
            e.settle = Duration::ZERO;
            Ok(Box::new(e))
        }
        fn recognised(&self) -> bool { self.known }
        fn changed(&self) {}
        fn beep(&self, _: i32, _: i32) {}
        fn time(&self) -> String { if self.boom.load(SeqCst) { self.boom.store(false, SeqCst); panic!("boom") } String::new() }
        fn append(&self, _: &str, _: &str) {}
    }
    fn setup(known: bool, f: impl FnOnce(&mut Config)) -> (Engine<TestHost>, Io) {
        let mut cfg = Config { steady: false, ..Default::default() };
        f(&mut cfg);
        let mut ram = vec![0; 256];
        (ram[0x2F], ram[0x78]) = (AUTO, 45);
        let io = Io(Arc::new(Mutex::new(Fake { ram, ..Default::default() })));
        let host = TestHost { io: io.clone(), known, boom: Default::default() };
        (Engine::new(cfg, host, Default::default()), io)
    }
    fn heat(io: &Io, t: u8) { io.0.lock().unwrap().ram[0x78] = t }
    fn reg(io: &Io) -> u8 { io.0.lock().unwrap().ram[0x2F] }

    #[test]
    fn follows_profile_and_critical_override() {
        let (mut e, io) = setup(true, |_| {});
        e.tick();
        assert_eq!(reg(&io), 0);
        heat(&io, 82); e.tick();
        assert_eq!(reg(&io), 4);
        heat(&io, 96); e.tick();
        assert_eq!(reg(&io), AUTO);
        heat(&io, 90); e.tick();
        assert_eq!(reg(&io), AUTO, "latched until well below the limit");
        heat(&io, 87); e.tick();
        assert_eq!(reg(&io), 4);
        assert_eq!(e.snap.lock().unwrap().alarms, 1);
    }
    #[test]
    fn manual_falls_back_when_hot() {
        let (mut e, io) = setup(true, |c| { c.mode = MODE_MANUAL; c.manual_level = 0 });
        heat(&io, 79); e.tick();
        assert_eq!(reg(&io), 0);
        heat(&io, 80); e.tick();
        assert_eq!((reg(&io), e.snap.lock().unwrap().mode), (4, MODE_PROFILE));
    }
    #[test]
    fn read_errors_return_fan_to_firmware() {
        let (mut e, io) = setup(true, |c| c.max_read_errors = 2);
        heat(&io, 70); e.tick();
        assert_eq!(reg(&io), 2);
        heat(&io, 0); // sensors read as absent, bus still works
        e.tick();
        assert_eq!(reg(&io), 2);
        e.tick();
        assert_eq!(reg(&io), AUTO);
        assert_eq!(e.snap.lock().unwrap().link, Link::Failing);
        heat(&io, 70); e.tick();
        assert_eq!(reg(&io), 2, "recovers by itself");
        io.0.lock().unwrap().dead = true;
        assert!(!e.give_back());
    }
    #[test]
    fn reports_firmware_interference_and_uneven_speed() {
        let (mut e, io) = setup(true, |c| c.dual_fan = false);
        heat(&io, 70); e.tick();
        for i in 0..40 {
            io.0.lock().unwrap().ram[0x85] = 8 + (i % 4) as u8;
            if i == 30 { io.0.lock().unwrap().ram[0x2F] = AUTO }
            e.tick();
            assert_eq!(reg(&io), 2);
        }
        let s = e.snap.lock().unwrap();
        for text in ["varies between 2048 and 2816 rpm", "firmware changed the fan level from 2 to AUTO (1×)"] {
            assert_eq!(s.log.iter().filter(|l| l.1.contains(text)).count(), 1, "{text}");
        }
    }
    #[test]
    fn steady_profile_does_not_follow_a_spike() {
        let (mut e, io) = setup(true, |c| c.steady = true);
        heat(&io, 60); e.tick();
        assert_eq!(reg(&io), 1);
        heat(&io, 82); e.tick();
        assert_eq!(reg(&io), 1);
        heat(&io, 91); e.tick();
        assert_eq!(reg(&io), 7, "hot counts at once");
    }
    #[test]
    fn unknown_hardware_is_never_written() {
        // Fan selection is a write as well, so it has to stay off too.
        let (mut e, io) = setup(false, |_| {});
        heat(&io, 85); e.tick();
        assert_eq!((reg(&io), io.0.lock().unwrap().writes), (AUTO, 0));
        assert_eq!(e.snap.lock().unwrap().link, Link::Ok { writable: false });
        assert!(e.give_back());
    }
    #[test]
    fn hold_quit_and_panic_give_the_fan_back() {
        let wait = Duration::from_secs(5);
        let run = |boom: bool| {
            let (e, io) = setup(true, |c| { c.mode = MODE_MANUAL; c.manual_level = 5; c.cycle = 1 });
            let flag = e.host.boom.clone();
            let h = spawn(e.cfg.clone(), e.host);
            let start = Instant::now();
            while reg(&io) != 5 { assert!(start.elapsed() < wait); std::thread::sleep(Duration::from_millis(5)) }
            if boom {
                flag.store(true, SeqCst);
                let mut c = Config::default();
                c.mode = MODE_PROFILE;
                h.configure(&c); // logs the mode change, which panics
                while reg(&io) != AUTO { assert!(start.elapsed() < wait); std::thread::sleep(Duration::from_millis(5)) }
            } else {
                assert!(h.hold("Lid closed", wait));
                assert_eq!(reg(&io), AUTO);
                h.release("Lid opened");
                while reg(&io) != 5 { assert!(start.elapsed() < wait); std::thread::sleep(Duration::from_millis(5)) }
            }
            assert!(h.quit(wait));
            assert_eq!(reg(&io), AUTO);
        };
        run(false);
        run(true);
    }
    #[test]
    fn offsets_and_ignored_sensors() {
        let (mut e, io) = setup(true, |c| {
            c.offsets[0].degrees = 10;
            c.offsets[3] = Offset { degrees: 10, lo: 0, hi: 60 };
            c.ignore = "5".into();
        });
        { let mut f = io.0.lock().unwrap(); f.ram[0x78] = 70; f.ram[0x7B] = 58; f.ram[0x7C] = 99 }
        e.tick();
        let s = e.snap.lock().unwrap();
        assert_eq!((s.max_temp, s.max_sensor, s.temps[3]), (60, 0, Some(58)));
    }
}
