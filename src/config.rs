//! Settings, profiles, the config file, and import of legacy TPFanControl.ini files.

use crate::curve::{AUTO, FULL, Point, normalise, pt};
use crate::keys::{self, Hotkey};
use std::collections::BTreeMap;
use std::fmt::Write;

pub const SENSORS: usize = 12;
pub const MAX_POINTS: usize = 10;
pub const MODE_FIRMWARE: i32 = 1;
pub const MODE_PROFILE: i32 = 2;
pub const MODE_MANUAL: i32 = 3;

const SENSOR_NAMES: [&str; SENSORS] =
    ["cpu", "aps", "crd", "gpu", "bat", "x7d", "bat", "x7f", "bus", "pci", "pwr", "xc3"];

#[derive(Clone, PartialEq, Debug)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub points: Vec<Point>,
}

pub struct Builtin {
    pub id: &'static str,
    pub name: &'static str,
    pub icon: &'static str,
    pub hint: &'static str,
    pub points: &'static [Point],
}

/// Shipped profiles. They double as the templates offered for custom profiles.
pub const BUILTINS: [Builtin; 8] = [
    Builtin { id: "balanced", name: "Balanced", icon: "gauge", hint: "Everyday default",
        points: &[pt(50, 0), pt(60, 1), pt(70, 2), pt(80, 4), pt(90, 7)] },
    Builtin { id: "silent", name: "Silent", icon: "moon", hint: "Fan off until 65°",
        points: &[pt(56, 0), pt(65, 1), pt(75, 2), pt(83, 4), pt(90, 7)] },
    Builtin { id: "meeting", name: "Meeting", icon: "chat", hint: "Steady, no ramping",
        points: &[pt(45, 1), pt(72, 2), pt(82, 4), pt(90, 7)] },
    Builtin { id: "battery", name: "Battery", icon: "leaf", hint: "Fewest fan starts",
        points: &[pt(52, 0), pt(64, 1), pt(74, 3), pt(84, 5), pt(90, 7)] },
    Builtin { id: "cool", name: "Cool Touch", icon: "snow", hint: "Lap and palm rest",
        points: &[pt(38, 1), pt(48, 2), pt(56, 3), pt(64, 5), pt(72, 7)] },
    Builtin { id: "performance", name: "Performance", icon: "bolt", hint: "Headroom for boost",
        points: &[pt(40, 1), pt(50, 3), pt(60, 5), pt(70, 7), pt(82, FULL)] },
    Builtin { id: "sustained", name: "Sustained Load", icon: "chip", hint: "Builds and renders",
        points: &[pt(40, 2), pt(50, 4), pt(60, 6), pt(68, 7), pt(76, FULL)] },
    Builtin { id: "max", name: "Full Speed", icon: "fan", hint: "Flat out, always",
        points: &[pt(30, FULL)] },
];

/// Extra template: a neutral starting point covering every level.
pub const LINEAR: Builtin = Builtin { id: "", name: "Linear", icon: "sliders", hint: "Even steps, 45–87°",
    points: &[pt(45, 0), pt(51, 1), pt(57, 2), pt(63, 3), pt(69, 4), pt(75, 5), pt(81, 6), pt(87, 7)] };

impl Builtin {
    pub fn profile(&self) -> Profile {
        Profile { id: self.id.into(), name: self.name.into(), icon: self.icon.into(), points: self.points.to_vec() }
    }
}

pub fn builtin(id: &str) -> Option<&'static Builtin> {
    BUILTINS.iter().find(|b| b.id == id)
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Offset {
    pub degrees: i32,
    /// The offset is not applied while the raw reading is within `lo..=hi`.
    pub lo: i32,
    pub hi: i32,
}

trait Value: Sized {
    fn read(s: &str) -> Option<Self>;
    fn show(&self) -> String;
}
impl Value for bool {
    fn read(s: &str) -> Option<bool> { Some(matches!(s, "1" | "true" | "on" | "yes")) }
    fn show(&self) -> String { (*self as i32).to_string() }
}
impl Value for i32 {
    fn read(s: &str) -> Option<i32> { s.parse().ok() }
    fn show(&self) -> String { self.to_string() }
}
impl Value for String {
    fn read(s: &str) -> Option<String> { Some(s.into()) }
    fn show(&self) -> String { self.clone() }
}

macro_rules! settings {
    ($($name:ident: $ty:ty = $default:expr;)*) => {
        #[derive(Clone, PartialEq, Debug)]
        pub struct Config {
            $(pub $name: $ty,)*
            pub sensor_names: [String; SENSORS],
            pub offsets: [Offset; SENSORS],
            pub profiles: Vec<Profile>,
            /// Shortcuts by action id; actions without one are absent.
            pub keys: BTreeMap<String, Hotkey>,
        }
        impl Default for Config {
            fn default() -> Config {
                Config {
                    $($name: $default,)*
                    sensor_names: SENSOR_NAMES.map(String::from),
                    offsets: Default::default(),
                    profiles: BUILTINS.iter().map(Builtin::profile).collect(),
                    keys: default_keys(),
                }
            }
        }
        impl Config {
            fn set(&mut self, key: &str, value: &str) {
                match key {
                    $(stringify!($name) => if let Some(v) = Value::read(value) { self.$name = v },)*
                    _ => {}
                }
            }
            fn write_settings(&self, out: &mut String) {
                $(let _ = writeln!(out, "{}={}", stringify!($name), self.$name.show());)*
            }
        }
    };
}

settings! {
    mode: i32 = MODE_PROFILE;
    profile: String = "balanced".into();
    last_profile: String = String::new(); // the one used before, for the "last used" shortcut
    manual_level: i32 = 3;
    cycle: i32 = 3;                 // seconds between EC reads
    manual_exit: i32 = 80;          // °C at which manual mode falls back to the profile
    critical: i32 = 95;             // °C at which firmware takes over regardless of mode
    max_read_errors: i32 = 10;
    fahrenheit: bool = false;
    start_minimized: bool = false;
    close_to_tray: bool = true;
    on_top: bool = false;
    lid_firmware: bool = true;      // firmware control while the lid is closed
    hotkeys: bool = false;
    steady: bool = true;            // smooth the temperature, so that the fan does not follow every spike
    dual_fan: bool = true;
    ext_sensors: bool = true;       // EC registers C0-C3
    twr: bool = false;              // block transfer for sensors (very old machines, legacy driver only)
    log_file: bool = false;
    log_csv: bool = false;
    beep: bool = false;
    beep_freq: i32 = 440;
    beep_ms: i32 = 50;
    tray_by_fan: bool = false;      // colour the tray icon by fan speed instead of temperature
    warn1: i32 = 65;
    warn2: i32 = 75;
    warn3: i32 = 85;
    status_pipe: bool = true;       // \\.\pipe\TPFanControl01 for existing plugins
    start_delay: i32 = 0;           // seconds to wait before touching the EC
    priority: i32 = 2;              // 0 idle .. 4 high
    driver: String = "auto".into(); // auto | pawnio | tvicport
    force: bool = false;            // allow writes on hardware that is not recognised
    ignore: String = String::new(); // comma separated sensor numbers (1-12) or names
}

fn default_keys() -> BTreeMap<String, Hotkey> {
    let profiles = BUILTINS.iter().map(|b| format!("profile:{}", b.id));
    keys::ACTIONS.iter().map(|a| a.0.to_string()).chain(profiles).filter_map(|a| Some((keys::default_for(&a)?, a))).map(|(k, a)| (a, k)).collect()
}

fn ints(s: &str) -> Vec<i32> {
    s.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()).map_while(|t| t.parse().ok()).collect()
}

/// One line, no control characters: keeps user text from breaking the file format.
pub fn clean(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect::<String>().trim().to_string()
}

impl Config {
    pub fn parse(text: &str) -> Config {
        let mut c = Config::default();
        let mut section: Option<Profile> = None;
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with([';', '#']) {
                continue;
            }
            if let Some(h) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                c.put(section.take());
                if let Some(id) = h.strip_prefix("profile:") {
                    section = Some(Profile { id: id.into(), name: id.into(), icon: "sliders".into(), points: vec![] });
                }
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            if let Some(p) = &mut section {
                match k {
                    "name" => p.name = clean(v, 28),
                    "icon" => p.icon = v.into(),
                    "point" => {
                        if let [t, l, ref rest @ ..] = ints(v)[..]
                            && (0..=127).contains(&t) && (0..=255).contains(&l) && p.points.len() < MAX_POINTS
                        {
                            let h = |i: usize| rest.get(i).copied().unwrap_or(0).clamp(0, 20);
                            p.points.push(Point { temp: t, level: l as u8, up: h(0), down: h(1) });
                        }
                    }
                    _ => {}
                }
            } else if let Some(action) = k.strip_prefix("key.") {
                c.bind(action, Hotkey::parse(v));
            } else if let Some(n) = k.strip_prefix("sensor").and_then(|n| n.parse::<usize>().ok()) {
                if (1..=SENSORS).contains(&n) { c.sensor_names[n - 1] = clean(v, 8) }
            } else if let Some(n) = k.strip_prefix("offset").and_then(|n| n.parse::<usize>().ok()) {
                if let (1..=SENSORS, [d, rest @ ..]) = (n, &ints(v)[..]) {
                    c.offsets[n - 1] = Offset { degrees: *d, lo: *rest.first().unwrap_or(&0), hi: *rest.get(1).unwrap_or(&0) };
                }
            } else {
                c.set(k, v);
            }
        }
        c.put(section.take());
        c.sanitise();
        c
    }

    fn put(&mut self, p: Option<Profile>) {
        let Some(mut p) = p.filter(|p| !p.points.is_empty() && !p.id.is_empty()) else { return };
        normalise(&mut p.points);
        match self.profiles.iter_mut().find(|q| q.id == p.id) {
            Some(q) => *q = p,
            None => self.profiles.push(p),
        }
    }

    pub fn sanitise(&mut self) {
        self.mode = self.mode.clamp(1, 3);
        self.manual_level = crate::curve::from_rank(crate::curve::rank(self.manual_level.clamp(0, 255) as u8).min(8)) as i32;
        self.cycle = self.cycle.clamp(1, 30);
        self.manual_exit = self.manual_exit.clamp(50, 100);
        self.critical = self.critical.clamp(70, 105);
        self.max_read_errors = self.max_read_errors.clamp(1, 100);
        self.start_delay = self.start_delay.clamp(0, 300);
        self.beep_freq = self.beep_freq.clamp(37, 32767);
        self.beep_ms = self.beep_ms.clamp(0, 1000);
        if !self.profiles.iter().any(|p| p.id == self.profile) {
            self.profile = self.profiles[0].id.clone();
        }
        let known: Vec<String> = self.actions().into_iter().map(|a| a.0).collect();
        self.keys.retain(|k, _| known.contains(k));
    }

    /// Every action a shortcut can be given, as (id, label): the fixed ones, then one per profile.
    pub fn actions(&self) -> Vec<(String, String)> {
        let fixed = keys::ACTIONS.iter().map(|a| (a.0.to_string(), a.1.to_string()));
        fixed.chain(self.profiles.iter().map(|p| (format!("profile:{}", p.id), p.name.clone()))).collect()
    }

    /// Set or clear the shortcut of an action. Returns the action that lost this combination to it.
    pub fn bind(&mut self, action: &str, key: Option<Hotkey>) -> Option<String> {
        self.keys.remove(action);
        let key = key?;
        let loser = self.keys.iter().find(|k| *k.1 == key).map(|k| k.0.clone());
        if let Some(l) = &loser { self.keys.remove(l); }
        self.keys.insert(action.into(), key);
        loser
    }
    pub fn reset_keys(&mut self) { self.keys = default_keys() }

    /// Switch to a profile, remembering the one before.
    pub fn choose(&mut self, id: &str) {
        if self.profile != id { self.last_profile = std::mem::replace(&mut self.profile, id.into()) }
    }

    pub fn to_text(&self) -> String {
        let mut s = String::from("; TPFanCtrl3 configuration. Edit only while the program is closed.\n[settings]\n");
        self.write_settings(&mut s);
        for i in 0..SENSORS {
            let _ = writeln!(s, "sensor{}={}", i + 1, self.sensor_names[i]);
            let o = self.offsets[i];
            if o != Offset::default() {
                let _ = writeln!(s, "offset{}={} {} {}", i + 1, o.degrees, o.lo, o.hi);
            }
        }
        for (action, _) in self.actions() {
            let key = self.keys.get(&action);
            if key.copied() != keys::default_for(&action) {
                let _ = writeln!(s, "key.{action}={}", key.map_or("none".into(), Hotkey::text));
            }
        }
        for p in self.profiles.iter().filter(|p| !p.is_stock()) {
            let _ = writeln!(s, "\n[profile:{}]\nname={}\nicon={}", p.id, p.name, p.icon);
            for q in &p.points {
                let _ = writeln!(s, "point={} {} {} {}", q.temp, q.level, q.up, q.down);
            }
        }
        s
    }

    pub fn active(&self) -> &Profile {
        self.profiles.iter().find(|p| p.id == self.profile).unwrap_or(&self.profiles[0])
    }
    pub fn active_index(&self) -> usize {
        self.profiles.iter().position(|p| p.id == self.profile).unwrap_or(0)
    }

    pub fn new_id(&self) -> String {
        (1..).map(|n| format!("custom{n}")).find(|id| self.profiles.iter().all(|p| p.id != *id)).unwrap()
    }

    pub fn ignored(&self, i: usize) -> bool {
        self.ignore.split([',', '|']).map(str::trim).filter(|t| !t.is_empty())
            .any(|t| t.parse() == Ok(i + 1) || t.eq_ignore_ascii_case(&self.sensor_names[i]))
    }
    pub fn toggle_ignored(&mut self, i: usize) {
        let mut list: Vec<usize> = (0..SENSORS).filter(|&k| self.ignored(k) != (k == i)).collect();
        list.sort();
        self.ignore = list.iter().map(|k| (k + 1).to_string()).collect::<Vec<_>>().join(",");
    }

    /// Merge a TPFanControl.ini into this config. Returns the number of profiles added.
    pub fn import_legacy(&mut self, text: &str) -> usize {
        let (mut l1, mut l2) = (vec![], vec![]);
        let (mut n1, mut n2) = ("Smart Mode 1".to_string(), "Smart Mode 2".to_string());
        let mut icon_levels = vec![];
        let mut man_exit = None;
        let mut offsets: Vec<(usize, Vec<i32>)> = vec![];
        let mut hk: Vec<(String, Hotkey)> = vec![];
        for line in text.lines().map(str::trim_start) {
            if line.starts_with(['/', '#', ';']) {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let k = k.trim().to_ascii_lowercase();
            // Labels end at '/', and values may carry a trailing "// comment".
            let v = v.split('/').next().unwrap_or("").trim();
            let n = ints(v);
            let first = n.first().copied();
            let on = |d: bool| first.map_or(d, |x| x != 0);
            let num = |key: &str, max: usize| k.strip_prefix(key).and_then(|s| s.parse::<usize>().ok()).filter(|i| (1..=max).contains(i));
            match k.as_str() {
                "level" => l1.push(n),
                "level2" => l2.push(n),
                "menulabelsm1" if !v.is_empty() => n1 = clean(v, 28),
                "menulabelsm2" if !v.is_empty() => n2 = clean(v, 28),
                "active" => self.mode = first.unwrap_or(2).clamp(1, 3),
                "manfanspeed" => self.manual_level = first.unwrap_or(self.manual_level),
                "manmodeexit" => man_exit = first,
                "cycle" => self.cycle = first.unwrap_or(self.cycle),
                "maxreaderrors" => self.max_read_errors = first.unwrap_or(self.max_read_errors),
                "secstartdelay" => self.start_delay = first.unwrap_or(0),
                "processpriority" => self.priority = first.unwrap_or(2).min(4),
                "iconlevels" => icon_levels = n,
                "noextsensor" => self.ext_sensors = !on(false),
                "usetwr" => self.twr = on(false),
                "startminimized" => self.start_minimized = on(false),
                "stayontop" => self.on_top = on(false),
                "log2file" => self.log_file = on(false),
                "log2csv" => self.log_csv = on(false),
                "iconcolorfan" => self.tray_by_fan = on(false),
                "hotkeys" => self.hotkeys = on(false),
                "hk_bios" | "hk_smart" | "hk_manual" | "hk_sm1" | "hk_sm2" | "hk_tg_bs" | "hk_tg_bm" | "hk_tg_ms" | "hk_tg_12" => {
                    if let Some(key) = keys::parse_legacy(v) { hk.push((k, key)) }
                }
                "ignoresensors" => self.ignore = clean(v, 200),
                "fanbeep" => if let [f, d, ..] = n[..] {
                    self.beep = f > 0 && d > 0;
                    if self.beep { (self.beep_freq, self.beep_ms) = (f, d) }
                },
                _ => {
                    if let Some(i) = num("sensorname", SENSORS) {
                        self.sensor_names[i - 1] = clean(v, 3);
                    } else if let Some(i) = num("sensoroffset", SENSORS) {
                        offsets.push((i, n));
                    }
                }
            }
        }
        // The legacy program switches to Fahrenheit when the first level is 80 or more.
        let f = l1.first().and_then(|l| l.first()).is_some_and(|&t| t >= 80);
        self.fahrenheit = f;
        let abs = |t: i32| if f { (t - 32) * 5 / 9 } else { t };
        let delta = |t: i32| if f { t * 5 / 9 } else { t };
        if let Some(t) = man_exit { self.manual_exit = abs(t) }
        if let [a, b, c, ..] = icon_levels[..] { (self.warn1, self.warn2, self.warn3) = (abs(a), abs(b), abs(c)) }
        for (i, n) in offsets {
            if let [d, rest @ ..] = &n[..] {
                self.offsets[i - 1] = Offset { degrees: delta(*d), lo: *rest.first().unwrap_or(&0), hi: *rest.get(1).unwrap_or(&0) };
            }
        }
        let mut added = 0;
        let mut ids = [String::new(), String::new()];
        for (slot, (name, levels)) in [(n1, l1), (n2, l2)].into_iter().enumerate() {
            let mut points: Vec<Point> = levels.iter().filter_map(|n| match n[..] {
                [t, l, ref rest @ ..] if t >= 0 => Some(Point {
                    temp: abs(t).clamp(0, 127),
                    level: if l >= 128 { AUTO } else if l >= 64 { FULL } else { l.clamp(0, 7) as u8 },
                    up: delta(rest.first().copied().unwrap_or(0)).clamp(0, 20),
                    down: delta(rest.get(1).copied().unwrap_or(0)).clamp(0, 20),
                }),
                _ => None,
            }).take(MAX_POINTS).collect();
            if points.is_empty() { continue }
            normalise(&mut points);
            let id = self.new_id();
            if added == 0 { self.choose(&id) } else { self.last_profile = id.clone() }
            ids[slot] = id.clone();
            self.profiles.push(Profile { id, name, icon: "sliders".into(), points });
            added += 1;
        }
        // These shortcuts were on whenever they were present, whatever "Hotkeys" said.
        self.hotkeys |= !hk.is_empty();
        for (name, key) in hk {
            let action = match name.as_str() {
                "hk_bios" => "firmware".into(),
                "hk_smart" => "profile".into(),
                "hk_manual" => "manual".into(),
                "hk_tg_bs" => "firmware-profile".into(),
                "hk_tg_bm" => "firmware-manual".into(),
                "hk_tg_ms" => "manual-profile".into(),
                "hk_tg_12" => "last".into(),
                _ => format!("profile:{}", ids[(name == "hk_sm2") as usize]),
            };
            self.bind(&action, Some(key));
        }
        self.sanitise();
        added
    }
}

impl Profile {
    /// An unmodified built-in. These are not written to the config file.
    pub fn is_stock(&self) -> bool {
        builtin(&self.id).is_some_and(|b| b.profile() == *self)
    }
    pub fn is_builtin(&self) -> bool {
        builtin(&self.id).is_some()
    }
    pub fn hint(&self) -> String {
        match builtin(&self.id) {
            Some(b) if self.is_stock() => b.hint.into(),
            Some(_) => "Modified".into(),
            None => format!("Custom · {} points", self.points.len()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut c = Config::default();
        c.cycle = 7;
        c.fahrenheit = true;
        c.offsets[3] = Offset { degrees: -4, lo: 10, hi: 20 };
        c.profiles[1].points[0].temp = 41;
        c.profiles.push(Profile { id: c.new_id(), name: "Práca = doma".into(), icon: "moon".into(),
            points: vec![Point { temp: 50, level: 1, up: 2, down: 3 }, pt(80, AUTO)] });
        c.profile = "custom1".into();
        assert_eq!(Config::parse(&c.to_text()), c);
    }
    #[test]
    fn shortcuts_are_saved_and_exclusive() {
        let key = |s| Hotkey::parse(s);
        let mut c = Config::default();
        assert!(!c.to_text().contains("key."));
        assert_eq!(c.bind("next", key("Ctrl+Shift+B")).as_deref(), Some("firmware"));
        c.bind("profile:balanced", key("Ctrl+Shift+2")); // swap two defaults
        c.bind("profile:silent", key("Ctrl+Shift+1"));
        c.bind("manual", None);
        c.profiles.push(Profile { id: "custom1".into(), name: "x".into(), icon: "moon".into(), points: vec![pt(50, 1)] });
        c.bind("profile:custom1", key("F9"));
        let d = Config::parse(&c.to_text());
        assert_eq!(d, c);
        assert_eq!((d.keys.get("manual"), d.keys.get("firmware")), (None, None));
        // Shortcuts of profiles that no longer exist go away.
        c.profiles.pop();
        c.sanitise();
        assert!(!c.keys.contains_key("profile:custom1"));
        c.reset_keys();
        assert!(!c.to_text().contains("key."));
    }
    #[test]
    fn imports_legacy_shortcuts() {
        let mut c = Config::default();
        c.import_legacy("Level=50 0\nLevel=60 7\nLevel2=55 0\nLevel2=65 7\nHK_BIOS=3 F5\nHK_SM2=6 1\nHK_TG_12=3 X // swap\nHK_TG_BS=0 A");
        assert!(c.hotkeys);
        let got = |a: &str| c.keys.get(a).map(Hotkey::text).unwrap_or_default();
        assert_eq!([got("firmware"), got("profile:custom2"), got("last"), got("firmware-profile"), got("profile:balanced")],
            ["Ctrl+Alt+F5", "Ctrl+Shift+1", "Ctrl+Alt+X", "", ""]);
        assert_eq!((c.profile.as_str(), c.last_profile.as_str()), ("custom1", "custom2"));
    }
    #[test]
    fn stock_profiles_are_sane() {
        let mut c = Config::default();
        assert!(!c.to_text().contains("[profile"));
        for p in &mut c.profiles {
            let before = p.points.clone();
            normalise(&mut p.points);
            assert_eq!(before, p.points, "{}", p.name);
            // every stock curve must reach level 7 or more before the critical limit
            assert!(crate::curve::rank(p.points.last().unwrap().level) >= 7, "{}", p.name);
            assert!(p.points.last().unwrap().temp <= 90, "{}", p.name);
        }
    }
    #[test]
    fn garbage_is_survivable() {
        let c = Config::parse("cycle=abc\nmode=99\ncritical=9999\n[profile:]\npoint=1\n[profile:x]\npoint=999 1\nprofile\n=\nsensor99=a\noffset1=");
        assert_eq!((c.cycle, c.mode, c.critical, c.profiles.len()), (3, 3, 105, 8));
    }
    #[test]
    fn imports_shipped_legacy_ini() {
        let ini = String::from_utf8_lossy(include_bytes!("../tests/TPFanControl.ini")).into_owned();
        let mut c = Config::default();
        assert_eq!(c.import_legacy(&ini), 1);
        let p = c.active();
        assert_eq!(p.name, "Smart Mode 1");
        assert_eq!(p.points.iter().map(|p| (p.temp, p.level)).collect::<Vec<_>>(), [(50, 0), (60, 1), (70, 2), (80, 4), (90, 7)]);
        assert_eq!((c.manual_exit, c.cycle, c.warn1, c.beep, c.on_top), (78, 5, 65, false, true));
        assert!(c.ignored(4) && !c.ignored(0));
    }
    #[test]
    fn imports_fahrenheit() {
        let mut c = Config::default();
        assert_eq!(c.import_legacy("Level=122 0\nLevel=158 7 9 9\nLevel2=140 128\nManModeExit=176\n"), 2);
        assert!(c.fahrenheit);
        assert_eq!(c.active().points, [pt(50, 0), Point { temp: 70, level: 7, up: 5, down: 5 }]);
        assert_eq!(c.manual_exit, 80);
    }
    #[test]
    fn ignore_toggle() {
        let mut c = Config::default();
        c.ignore = "bat".into(); // sensors 5 and 7 share that name
        c.toggle_ignored(4);
        assert_eq!(c.ignore, "7");
        c.toggle_ignored(0);
        assert_eq!(c.ignore, "1,7");
    }
}
