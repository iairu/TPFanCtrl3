//! Embedded controller protocol over port I/O, independent of the driver that provides it.

use crate::config::SENSORS;
use crate::curve::{AUTO, rank};
use std::time::{Duration, Instant};

const REG_FAN: u8 = 0x2F;
const REG_FAN_SELECT: u8 = 0x31; // bit 0 picks which fan 0x2F and 0x84 refer to
const REG_RPM: u8 = 0x84; // 16 bit, little endian
const REG_TEMP0: u8 = 0x78; // 8 sensors
const REG_TEMP1: u8 = 0xC0; // 4 sensors

const OBF: u8 = 1; // output buffer full: a byte is waiting for us
const IBF: u8 = 2; // input buffer full: EC has not consumed our last byte

/// (status/command port, data port). The first pair is the vendor window, the second standard ACPI.
pub const WINDOW: (u16, u16) = (0x1604, 0x1600);
pub const ACPI: (u16, u16) = (0x66, 0x62);

pub fn sensor_register(i: usize) -> u8 {
    if i < 8 { REG_TEMP0 + i as u8 } else { REG_TEMP1 + (i - 8) as u8 }
}

pub type Res<T> = Result<T, String>;

pub trait PortIo {
    fn name(&self) -> &'static str;
    fn pairs(&self) -> Vec<(u16, u16)>;
    fn inb(&self, port: u16) -> Res<u8>;
    fn outb(&self, port: u16, value: u8) -> Res<()>;
    /// Take the system-wide EC mutexes shared with other monitoring tools.
    fn lock(&self) -> bool { true }
    fn unlock(&self) {}
    /// What the user should know about this way to the EC. `shared`: over the ports that Windows uses as well.
    fn caution(&self, _shared: bool) -> Option<&'static str> { None }
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Status {
    pub fan_reg: u8,
    /// The same register for the second fan, when it was looked at.
    pub fan2_reg: Option<u8>,
    pub rpm: [Option<u16>; 2],
    /// Raw readings; `None` where the sensor is absent.
    pub temps: [Option<i32>; SENSORS],
}

#[derive(Clone, Copy)]
pub struct ReadOptions {
    pub dual_fan: bool,
    pub ext_sensors: bool,
    pub twr: bool,
}

/// A connected fan controller, however it is reached.
pub trait Fan {
    fn describe(&self) -> String;
    /// A drawback of this connection, for the event log.
    fn caution(&self) -> Option<&'static str> { None }
    fn status(&mut self, o: ReadOptions) -> Res<Status>;
    /// Set the level of every fan and verify it by reading back.
    fn set_fan(&mut self, level: u8, dual: bool) -> Res<()>;
    /// False while the system lets this program only look.
    fn writable(&self) -> bool { true }
    /// Called in every cycle, with the time until the next one, so that a watchdog can be kept quiet.
    fn alive(&mut self, _next: Duration) {}
}

pub struct Ec {
    io: Box<dyn PortIo>,
    pairs: Vec<(u16, u16)>,
    pair: usize,
    /// `pair` has worked, so an error is a passing one and no reason to try other ports.
    proven: bool,
    samples: u32,
    pub settle: Duration,
}

struct Locked<'a>(&'a Ec);
impl Drop for Locked<'_> {
    fn drop(&mut self) { self.0.io.unlock() }
}

/// Does the fan register already express `target`? Firmware may keep status bits next to AUTO.
pub fn satisfied(reg: u8, target: u8) -> bool {
    if target & AUTO != 0 { reg & AUTO != 0 } else { reg == target }
}

impl Ec {
    pub fn new(io: Box<dyn PortIo>) -> Ec {
        Ec { pairs: io.pairs(), io, pair: 0, proven: false, samples: 0, settle: Duration::from_millis(100) }
    }

    fn locked(&self) -> Res<Locked<'_>> {
        if self.io.lock() { Ok(Locked(self)) } else { Err("EC is busy: another program holds its lock".into()) }
    }

    fn wait(&self, mask: u8, set: bool, what: &str) -> Res<()> {
        let start = Instant::now();
        loop {
            let s = self.io.inb(self.pairs[self.pair].0)?;
            if s == 0xFF {
                return Err(format!("no EC at port 0x{:X}", self.pairs[self.pair].0));
            }
            if (s & mask != 0) == set { return Ok(()) }
            let t = start.elapsed();
            if t > Duration::from_millis(500) { return Err(format!("EC timed out ({what})")) }
            if t > Duration::from_millis(1) { std::thread::sleep(Duration::from_millis(1)) }
        }
    }

    fn command(&self, cmd: u8, reg: u8) -> Res<()> {
        let (ctrl, data) = self.pairs[self.pair];
        self.wait(IBF | OBF, false, "idle")?;
        self.io.outb(ctrl, cmd)?;
        self.wait(IBF, false, "command")?;
        self.io.outb(data, reg)?;
        self.wait(IBF, false, "address")
    }

    fn read(&self, reg: u8) -> Res<u8> {
        self.command(0x80, reg)?;
        self.wait(OBF, true, "data")?;
        self.io.inb(self.pairs[self.pair].1)
    }

    fn write(&self, reg: u8, value: u8) -> Res<()> {
        self.command(0x81, reg)?;
        self.io.outb(self.pairs[self.pair].1, value)?;
        self.wait(IBF, false, "write")
    }

    /// Point 0x2F/0x84 at one fan, preserving the register's other bits.
    fn select(&self, fan: u8) -> Res<()> {
        let v = self.read(REG_FAN_SELECT)?;
        if v & 1 != fan { self.write(REG_FAN_SELECT, v & !1 | fan)? }
        Ok(())
    }

    fn rpm(&self) -> Res<Option<u16>> {
        let v = u16::from_le_bytes([self.read(REG_RPM)?, self.read(REG_RPM + 1)?]);
        Ok((v <= 0x1FFF).then_some(v))
    }

    /// Windows talks to the EC over the ACPI ports, and nothing keeps it from doing so in the middle of a command
    /// of ours. A byte that ends up in the wrong exchange can garble its readings, or ours.
    fn shared(&self) -> bool { self.pairs[self.pair] == ACPI }

    fn sample(&self, o: ReadOptions) -> Res<Status> {
        let mut s = Status::default();
        // The second fan's speed takes writes to select it, which disturb the controller. So look only now and then:
        // Linux does so only on request, and on shared ports each write is a risk.
        if o.dual_fan && self.samples % if self.shared() { 10 } else { 5 } == 0 {
            self.select(1)?;
            let second = self.read(REG_FAN).and_then(|f| Ok((f, self.rpm()?)));
            self.select(0)?; // always leave fan 1 selected, also after a failed read
            let (reg, rpm) = second?;
            (s.fan2_reg, s.rpm[1]) = (Some(reg), rpm);
        }
        s.fan_reg = self.read(REG_FAN)?;
        s.rpm[0] = self.rpm()?;
        let mut raw = [0u8; SENSORS];
        if o.twr {
            raw = self.twr()?;
        } else {
            for (i, r) in raw.iter_mut().enumerate().take(if o.ext_sensors { SENSORS } else { 8 }) {
                *r = self.read(sensor_register(i))?;
            }
        }
        s.temps = raw.map(|t| (1..128).contains(&t).then_some(t as i32));
        // Same consistency check as the C++ version: the register must not change while sampling.
        if self.read(REG_FAN)? != s.fan_reg { return Err("inconsistent EC sample".into()) }
        Ok(s)
    }

    /// 16-byte block transfer through the vendor window, for machines without readable sensor registers.
    fn twr(&self) -> Res<[u8; SENSORS]> {
        const CTRL: u16 = 0x1604;
        const TWR: u16 = 0x1610;
        if !self.pairs.contains(&WINDOW) { return Err("block transfer is not available with this driver".into()) }
        'retry: for _ in 0..2 {
            for _ in 0..100 {
                let s = self.io.inb(CTRL)?;
                if s == 0 { break }
                if s & 0x50 != 0 { self.io.inb(TWR + 15)?; }
                std::thread::sleep(Duration::from_millis(10));
            }
            self.io.outb(TWR, 0x20)?;
            if self.io.inb(CTRL)? & 0x20 == 0 { continue }
            for i in 1..16 { self.io.outb(TWR + i, 0)? }
            let mut left = 1000;
            while self.io.inb(CTRL)? != 0x50 {
                left -= 1;
                if left == 0 { continue 'retry }
            }
            let mut row = [0u8; 16];
            for (i, b) in row.iter_mut().enumerate() { *b = self.io.inb(TWR + i as u16)? }
            return Ok([0, 1, 2, 3, 4, 6, 8, 9, 10, 11, 12, 13].map(|i| row[i]));
        }
        Err("EC is not ready for block transfer".into())
    }

    fn try_set(&self, level: u8, dual: bool) -> Res<()> {
        if dual {
            self.select(1)?;
            let r = self.write(REG_FAN, level);
            std::thread::sleep(self.settle);
            self.select(0)?;
            r?;
        }
        self.write(REG_FAN, level)?;
        std::thread::sleep(self.settle);
        let got = self.read(REG_FAN)?;
        if satisfied(got, level) { Ok(()) } else { Err(format!("EC kept 0x{got:02X} instead of 0x{level:02X}")) }
    }
}

impl Fan for Ec {
    fn describe(&self) -> String {
        let shared = if self.caution().is_some() && self.shared() { ", shared" } else { "" };
        format!("{} · EC 0x{:02X}{shared}", self.io.name(), self.pairs[self.pair].1)
    }

    fn caution(&self) -> Option<&'static str> { self.io.caution(self.shared()) }

    fn status(&mut self, o: ReadOptions) -> Res<Status> {
        let mut err = String::new();
        let others = if self.proven { 1 } else { self.pairs.len() };
        for _ in 0..others {
            for _ in 0..3 {
                let r = { let _l = self.locked()?; self.sample(o) };
                match r {
                    Ok(s) => { self.proven = true; self.samples = self.samples.wrapping_add(1); return Ok(s) }
                    Err(e) => err = e,
                }
                std::thread::sleep(self.settle / 2);
            }
            if !self.proven { self.pair = (self.pair + 1) % self.pairs.len() }
        }
        Err(err)
    }

    fn set_fan(&mut self, level: u8, dual: bool) -> Res<()> {
        let mut err = String::new();
        for _ in 0..5 {
            let r = { let _l = self.locked()?; self.try_set(level, dual) };
            match r {
                Ok(()) => return Ok(()),
                Err(e) => err = e,
            }
            std::thread::sleep(self.settle * 3);
        }
        Err(err)
    }
}

/// Simulated controller, speaking the real port protocol. Used by `--demo` and the tests.
pub struct Sim(std::cell::RefCell<SimState>);

struct SimState {
    ram: [u8; 256],
    fan: [u8; 2],
    phase: u8, // 0 idle, 1 read-address, 2 write-address, 3 write-data
    addr: u8,
    out: Option<u8>,
    heat: f32,
    start: Instant,
    last: Instant,
    pub fail: bool,
}

impl Sim {
    pub fn new() -> Sim {
        let mut ram = [0; 256];
        ram[REG_FAN_SELECT as usize] = 0x40; // unrelated bit that must survive fan selection
        let now = Instant::now();
        Sim(SimState { ram, fan: [AUTO; 2], phase: 0, addr: 0, out: None, heat: 58.0, start: now, last: now, fail: false }.into())
    }
}

impl SimState {
    fn selected(&self) -> usize { (self.ram[REG_FAN_SELECT as usize] & 1) as usize }

    fn advance(&mut self) {
        let dt = self.last.elapsed().as_secs_f32();
        if dt < 0.2 { return }
        self.last = Instant::now();
        let t = self.start.elapsed().as_secs_f32();
        let load = 66.0 + 14.0 * (t / 23.0).sin() + 6.0 * (t / 7.0).sin();
        let air = match rank(self.fan[0]) { 9 => 3.0, r => r as f32 };
        self.heat += (load - air * 2.2 - self.heat) * (dt / 12.0).min(1.0);
    }

    fn load(&self, reg: u8) -> u8 {
        let fan = self.selected();
        let h = self.heat;
        match reg {
            REG_FAN => self.fan[fan],
            0x84 | 0x85 => {
                let base = match rank(self.fan[fan]) { 0 => 0, 8 => 5200, 9 => 2900, r => 1900 + r as u16 * 340 };
                let rpm = if base == 0 { 0 } else { base + fan as u16 * 90 + (h * 7.0) as u16 % 40 };
                rpm.to_le_bytes()[(reg - 0x84) as usize]
            }
            0x78..=0x7F => [h, 0.0, h * 0.72, h * 0.93, 31.0, 0.0, 33.0, 0.0].map(|t: f32| t as u8)[(reg - 0x78) as usize],
            0xC0..=0xC3 => [h * 0.66, h * 0.7, h * 0.58, 0.0].map(|t: f32| t as u8)[(reg - 0xC0) as usize],
            r => self.ram[r as usize],
        }
    }
}

impl PortIo for Sim {
    fn name(&self) -> &'static str { "Demo" }
    fn pairs(&self) -> Vec<(u16, u16)> { vec![WINDOW, ACPI] }
    fn inb(&self, port: u16) -> Res<u8> {
        let mut s = self.0.borrow_mut();
        if s.fail { return Err("simulated failure".into()) }
        match port {
            0x66 => { s.advance(); Ok(if s.out.is_some() { OBF } else { 0 }) }
            0x62 => Ok(s.out.take().unwrap_or(0)),
            _ => Ok(0xFF), // vendor window absent, forces the fallback path
        }
    }
    fn outb(&self, port: u16, v: u8) -> Res<()> {
        let mut s = self.0.borrow_mut();
        match (port, s.phase) {
            (0x66, _) => s.phase = if v == 0x80 { 1 } else { 2 },
            (0x62, 1) => { s.out = Some(s.load(v)); s.phase = 0 }
            (0x62, 2) => { s.addr = v; s.phase = 3 }
            (0x62, 3) => {
                let (a, fan) = (s.addr, s.selected());
                if a == REG_FAN { s.fan[fan] = v } else { s.ram[a as usize] = v }
                s.phase = 0;
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    struct Shared(Rc<Sim>);
    impl PortIo for Shared {
        fn name(&self) -> &'static str { "test" }
        fn pairs(&self) -> Vec<(u16, u16)> { self.0.pairs() }
        fn inb(&self, p: u16) -> Res<u8> { self.0.inb(p) }
        fn outb(&self, p: u16, v: u8) -> Res<()> { self.0.outb(p, v) }
    }
    fn ec() -> (Ec, Rc<Sim>) {
        let sim = Rc::new(Sim::new());
        let mut e = Ec::new(Box::new(Shared(sim.clone())));
        e.settle = Duration::ZERO;
        (e, sim)
    }
    const O: ReadOptions = ReadOptions { dual_fan: true, ext_sensors: true, twr: false };

    #[test]
    fn falls_back_to_acpi_ports_and_reads() {
        let (mut e, _) = ec();
        let s = e.status(O).unwrap();
        assert_eq!(e.pairs[e.pair], ACPI);
        assert_eq!(s.fan_reg, AUTO);
        assert_eq!(s.fan2_reg, Some(AUTO));
        assert_eq!(s.temps[0], Some(58));
        assert_eq!(s.temps[1], None);
        assert!(s.rpm[0].unwrap() > 2000 && s.rpm[1].unwrap() > s.rpm[0].unwrap());
        let s = e.status(ReadOptions { dual_fan: false, ext_sensors: false, twr: false }).unwrap();
        assert_eq!((s.rpm[1], s.temps[8]), (None, None));
    }
    #[test]
    fn sets_both_fans_and_keeps_foreign_bits() {
        let (mut e, sim) = ec();
        e.status(O).unwrap();
        e.set_fan(4, true).unwrap();
        assert_eq!(sim.0.borrow().fan, [4, 4]);
        assert_eq!(sim.0.borrow().ram[0x31], 0x40);
        e.set_fan(2, false).unwrap();
        assert_eq!(sim.0.borrow().fan, [2, 4]);
    }
    #[test]
    fn reports_failure() {
        let (mut e, sim) = ec();
        sim.0.borrow_mut().fail = true;
        assert!(e.status(O).is_err());
        assert!(e.set_fan(3, true).is_err());
    }
    #[test]
    fn stays_on_ports_that_worked() {
        let (mut e, sim) = ec();
        e.status(O).unwrap();
        sim.0.borrow_mut().fail = true;
        for _ in 0..3 { assert!(e.status(O).is_err()); assert_eq!(e.pairs[e.pair], ACPI); }
        sim.0.borrow_mut().fail = false;
        e.status(O).unwrap();
    }
    #[test]
    fn rarely_selects_the_second_fan_on_shared_ports() {
        let (mut e, _) = ec();
        let seen = (0..20).filter(|_| e.status(O).unwrap().rpm[1].is_some()).count();
        assert_eq!(seen, 2);
    }
    #[test]
    fn auto_with_status_bits_counts_as_auto() {
        assert!(satisfied(0x84, AUTO) && !satisfied(0x07, AUTO) && !satisfied(0x84, 4));
    }
}
