//! All screens. Each frame is laid out and drawn from scratch and records its clickable areas,
//! so there is no widget state to keep in sync. "Professional" puts every panel on one page;
//! "Basic" spreads the same panels over several.

use crate::config::*;
use crate::curve::{self, Point, from_rank, label, rank};
use crate::engine::{HISTORY, Link, Snapshot};
use crate::gfx::{Align::*, Canvas, R, r};
use crate::icons::PROFILE_ICONS;
use crate::keys::{self, Hotkey};
use crate::sys;

const BG: u32 = 0xFF0C0D0E;
const HEAD: u32 = 0xFF141517;
const PANEL: u32 = 0xFF17181A;
const RAISED: u32 = 0xFF212326;
const HOVER: u32 = 0xFF292C30;
const EDGE: u32 = 0xFF2A2C30;
const TEXT: u32 = 0xFFE4E6E8;
const DIM: u32 = 0xFF9599A0;
const FAINT: u32 = 0xFF62666D;
const SILVER: u32 = 0xFFC3C7CC;
pub const RED: u32 = 0xFFD92B2B;
const AMBER: u32 = 0xFFE0A030;

const T_MIN: f32 = 25.0;
const T_MAX: f32 = 100.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Toggle { Steady, Startup, Minimized, CloseToTray, OnTop, Lid, Hotkeys, DualFan, ExtSensors, LogFile, LogCsv, Beep, TrayFan }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step { Cycle, ManualExit, Critical }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum A {
    None, Page(usize), Mode(i32), Profile(usize), NewProfile, EditProfile, ResetProfile, DeleteProfile, Manual(u8),
    Cell(usize, usize), Nudge(i32), AddPoint, RemovePoint, Chart, Handle(usize), Sensor(usize), Toggle(Toggle), Step(Step, i32),
    Units(bool), Layout(bool), Import, Folder, Driver, Min, Close, Template(usize), Icon(usize), Save, Cancel, Block,
    Shortcuts, Shortcut(usize), ClearShortcut(usize), ResetShortcuts,
}

/// Work for the window layer, run after the UI borrow has ended.
#[derive(Clone, PartialEq, Debug)]
pub enum Cmd { Minimize, Close, Startup(bool), Layout(bool), OnTop(bool), Hotkeys, ToggleWindow, Import, Folder, Driver, OpenEdit(String), CloseEdit }

/// The shortcuts dialog.
#[derive(Default)]
pub struct Shortcuts {
    /// Action waiting for a key press, and the modifiers held so far.
    capture: Option<String>,
    held: u8,
    note: String,
    first: usize, // first profile row shown
}

pub struct Modal {
    /// Index of the profile being edited, or `None` when creating one.
    edit: Option<usize>,
    template: usize,
    icon: usize,
    pub name: String,
    named: bool, // the user typed a name, so choosing a template must not replace it
}

pub struct Ui {
    pub cfg: Config,
    pub basic: bool,
    pub startup: Option<bool>,
    pub demo: bool,
    pub cmds: Vec<Cmd>,
    /// Config changed since the window layer last looked.
    pub dirty: bool,
    pub modal: Option<Modal>,
    pub shortcuts: Option<Shortcuts>,
    /// Actions whose shortcut the system refused because another program has it.
    pub refused: Vec<String>,
    pub edit_rect: R,
    /// Where the platform has no text field of its own: is the whole name selected?
    pub edit_all: bool,
    page: usize,
    hits: Vec<(R, A)>,
    pub hover: A,
    sel: (usize, usize),
    typed: String,
    drag: Option<usize>,
    chart: R,
    list: R,
    scroll: f32,
    scroll_max: f32,
    confirm_delete: bool,
}

const PAGES: [(&str, &str); 5] = [("Overview", "gauge"), ("Curves", "sliders"), ("Sensors", "thermo"), ("Settings", "chip"), ("Log", "list")];

pub fn fahrenheit(c: i32) -> i32 { (c as f32 * 1.8 + 32.0).round() as i32 }

impl Ui {
    pub fn new(cfg: Config, basic: bool, demo: bool) -> Ui {
        Ui {
            cfg, basic, demo, startup: None, cmds: vec![], dirty: false, modal: None, shortcuts: None, refused: vec![], edit_rect: R::default(), edit_all: false, page: 0,
            hits: vec![], hover: A::None, sel: (0, 0), typed: String::new(), drag: None, chart: R::default(), list: R::default(),
            scroll: 0.0, scroll_max: 0.0, confirm_delete: false,
        }
    }

    pub fn default_size(basic: bool) -> (f32, f32) { if basic { (900.0, 620.0) } else { (1200.0, 740.0) } }
    pub fn min_size(basic: bool) -> (f32, f32) { if basic { (760.0, 540.0) } else { (1040.0, 610.0) } }

    fn hit(&mut self, a: R, action: A) -> bool {
        self.hits.push((a, action));
        self.hover == action
    }
    pub fn at(&self, x: f32, y: f32) -> A { self.hits.iter().rev().find(|(a, _)| a.has(x, y)).map_or(A::None, |h| h.1) }

    pub fn temp(&self, c: i32) -> String { if self.cfg.fahrenheit { format!("{}°", fahrenheit(c)) } else { format!("{c}°") } }
    fn profile(&mut self) -> &mut Profile { let i = self.cfg.active_index(); &mut self.cfg.profiles[i] }

    // ---- frame ---------------------------------------------------------------------------

    pub fn draw(&mut self, c: &mut Canvas, s: &Snapshot) {
        self.hits.clear();
        self.chart = R::default();
        self.list = R::default();
        let mut all = r(0.0, 0.0, c.w as f32 / c.scale, c.h as f32 / c.scale);
        c.fill(all, BG);
        let whole = all;
        let head = all.top(38.0);
        self.header(c, head, s);
        if self.basic { self.basic_page(c, all, s) } else { self.pro_page(c, all, s) }
        c.fill(r(0.0, 0.0, 46.0, 2.0), RED);
        c.fill(r(46.0, 0.0, whole.w - 46.0, 1.0), 0xFF3A3D42);
        if self.modal.is_some() { self.draw_modal(c, whole) }
        if self.shortcuts.is_some() { self.draw_shortcuts(c, whole) }
        c.outline(whole, 0.1, EDGE);
    }

    fn header(&mut self, c: &mut Canvas, a: R, s: &Snapshot) {
        c.fill(a, HEAD);
        c.hline(a.x, a.y + a.h - 1.0, a.w, EDGE);
        c.icon("fan", 13.0, a.y + 9.5, 20.0, SILVER);
        c.text(r(41.0, a.y, 100.0, a.h), sys::NAME, 13.5, true, TEXT, Left);
        let w = c.measure(sys::NAME, 13.5, true);
        c.text(r(49.0 + w, a.y + 1.0, 60.0, a.h), sys::VERSION, 11.0, false, FAINT, Left);
        let mut b = a;
        for (icon, act) in [("close", A::Close), ("min", A::Min)] {
            let q = b.right(42.0);
            if self.hit(q, act) { c.fill(r(q.x, q.y + 1.0, q.w, q.h - 2.0), if act == A::Close { RED } else { HOVER }) }
            c.icon(icon, q.x + 12.5, q.y + 10.5, 17.0, SILVER);
        }
        let (colour, text) = match s.link {
            Link::Starting => (FAINT, "Connecting…".to_string()),
            Link::NoDriver => (RED, "No driver".to_string()),
            Link::Failing => (RED, "EC not responding, firmware control".to_string()),
            Link::Ok { writable: false } => (AMBER, format!("{} · monitoring only", s.driver)),
            Link::Ok { .. } if s.critical => (RED, "Critical temperature, firmware control".to_string()),
            Link::Ok { .. } => (SILVER, s.driver.clone()),
        };
        b.w -= 14.0;
        let w = c.measure(&text, 11.5, false);
        c.text(b, &text, 11.5, false, DIM, Right);
        c.dot(b.x + b.w - w - 11.0, b.y + b.h / 2.0 + 0.5, 3.0, colour);
        if self.demo {
            let t = r(b.x + b.w - w - 82.0, b.y + 11.0, 50.0, 16.0);
            c.outline(t, 3.0, AMBER);
            c.text(t, "DEMO", 10.0, true, AMBER, Center);
        }
    }

    fn pro_page(&mut self, c: &mut Canvas, a: R, s: &Snapshot) {
        let mut a = a.inset(8.0, 8.0);
        const GAP: f32 = 8.0;
        let left = a.left(212.0);
        a.left(GAP);
        let mut right = a.right(262.0);
        a.right(GAP);
        self.control_panel(c, left, s);

        // Sensors and settings share the right column; rows shrink on small screens.
        let rows = SENSORS as f32 + 19.6;
        let row = ((right.h - GAP - 2.0 * 30.0) / rows).clamp(15.5, 19.5);
        let sensors = right.top(30.0 + row * SENSORS as f32);
        right.top(GAP);
        self.sensors(c, sensors, s, row);
        self.settings(c, right, row, false);

        let kpi = a.top(82.0);
        self.kpis(c, kpi, s, GAP);
        a.top(GAP);
        let low = a.bottom((a.h * 0.29).clamp(112.0, 190.0));
        a.bottom(GAP);
        self.curve_panel(c, a, s);
        let mut low = low;
        let hist = low.left((low.w - GAP) * 0.52);
        low.left(GAP);
        self.history(c, hist, s);
        self.log(c, low, s);
    }

    fn basic_page(&mut self, c: &mut Canvas, mut a: R, s: &Snapshot) {
        let mut nav = a.left(158.0);
        c.fill(nav, HEAD);
        c.vline(nav.x + nav.w - 1.0, nav.y, nav.h, EDGE);
        nav.top(12.0);
        for (i, (name, icon)) in PAGES.iter().enumerate() {
            let q = nav.top(40.0);
            let on = self.page == i;
            let hot = self.hit(q, A::Page(i));
            if on { c.fill(q, RAISED); c.fill(r(q.x, q.y, 3.0, q.h), RED) } else if hot { c.fill(q, HOVER) }
            c.icon(icon, q.x + 18.0, q.y + 10.5, 19.0, if on { TEXT } else { DIM });
            c.text(r(q.x + 48.0, q.y, q.w - 50.0, q.h), name, 13.5, on, if on { TEXT } else { DIM }, Left);
        }
        let mut a = a.inset(14.0, 14.0);
        match self.page {
            0 => {
                if let Some(f) = self.fix(s) {
                    let b = a.top(44.0);
                    a.top(12.0);
                    c.round(b, 5.0, PANEL);
                    c.fill(r(b.x, b.y + 8.0, 3.0, b.h - 16.0), RED);
                    c.text(r(b.x + 14.0, b.y, b.w - 170.0, b.h), &format!("{}. {} {}", f.title, f.text[0], f.text[1]), 12.5, false, TEXT, Left);
                    self.button(c, r(b.x + b.w - 138.0, b.y + 9.0, 126.0, 26.0), f.button, A::Driver, true);
                }
                let k = a.top(84.0);
                self.kpis(c, k, s, 10.0);
                a.top(12.0);
                let m = a.top(34.0);
                self.mode_switch(c, m, s);
                a.top(12.0);
                if self.cfg.mode == MODE_MANUAL {
                    let mut p = a.top(92.0);
                    c.round(p, 5.0, PANEL);
                    title(c, p.top(30.0), "FAN LEVEL");
                    self.levels(c, r(p.x + 12.0, p.y + 4.0, p.w - 24.0, 40.0), s, 9);
                    a.top(12.0);
                }
                self.profile_cards(c, a);
            }
            1 => {
                let list = a.left(196.0);
                a.left(12.0);
                self.profile_list(c, list);
                self.curve_panel(c, a, s);
            }
            2 => {
                let top = a.top(30.0 + 12.0 * 21.0);
                self.sensors(c, top, s, 21.0);
                a.top(12.0);
                self.history(c, a, s);
            }
            3 => self.settings(c, a, 27.0, true),
            _ => self.log(c, a, s),
        }
    }

    // ---- panels --------------------------------------------------------------------------

    fn kpis(&mut self, c: &mut Canvas, a: R, s: &Snapshot, gap: f32) {
        let w = (a.w - 3.0 * gap) / 4.0;
        let rpm = |i: usize| match s.status.rpm[i] { Some(v) if s.live() => v.to_string(), _ => "–".into() };
        let level = if s.live() { label(s.status.fan_reg) } else { "–".into() };
        let why = if s.critical { "Critical override".into() } else {
            match s.mode {
                MODE_FIRMWARE => "Firmware control".to_string(),
                MODE_MANUAL => format!("Manual, until {}", self.temp(self.cfg.manual_exit)),
                _ => self.cfg.active().name.clone(),
            }
        };
        let hot = if !s.live() || s.max_temp < self.cfg.warn2 { TEXT } else if s.max_temp < self.cfg.warn3 { AMBER } else { RED };
        let tiles = [
            ("TEMPERATURE", if s.live() { self.temp(s.max_temp) } else { "–".into() }, if self.cfg.fahrenheit { "F" } else { "C" },
                if s.live() { format!("Hottest: {}", self.cfg.sensor_names[s.max_sensor]) } else { "No reading".into() }, hot),
            ("FAN 1", rpm(0), "rpm", if s.live() { "Primary".into() } else { "No reading".into() }, TEXT),
            ("FAN 2", rpm(1), "rpm", if !self.cfg.dual_fan { "Turned off in settings".into() } else if s.live() { "Secondary".into() } else { "No reading".into() }, TEXT),
            ("LEVEL", level, "", why, TEXT),
        ];
        for (i, (name, value, unit, note, colour)) in tiles.into_iter().enumerate() {
            let t = r(a.x + i as f32 * (w + gap), a.y, w, a.h);
            c.round(t, 5.0, PANEL);
            if i == 0 && s.live() {
                let f = ((s.max_temp as f32 - T_MIN) / (T_MAX - T_MIN)).clamp(0.0, 1.0);
                c.fill(r(t.x + 12.0, t.y + t.h - 5.0, t.w - 24.0, 2.0), RAISED);
                c.fill(r(t.x + 12.0, t.y + t.h - 5.0, (t.w - 24.0) * f, 2.0), if s.max_temp >= self.cfg.warn3 { RED } else { SILVER });
            }
            c.text(r(t.x + 12.0, t.y + 7.0, t.w - 24.0, 14.0), name, 10.5, true, FAINT, Left);
            let vr = r(t.x + 12.0, t.y + 20.0, t.w - 24.0, 36.0);
            c.text(vr, &value, 27.0, true, colour, Left);
            let vw = c.measure(&value, 27.0, true);
            if value != "–" { c.text(r(vr.x + vw + 4.0, vr.y + 14.0, 40.0, 18.0), unit, 12.0, false, DIM, Left) }
            c.text(r(t.x + 12.0, t.y + 57.0, t.w - 24.0, 16.0), &note, 11.5, false, DIM, Left);
        }
    }

    fn mode_switch(&mut self, c: &mut Canvas, a: R, s: &Snapshot) {
        c.round(a, 5.0, RAISED);
        let w = a.w / 3.0;
        for (i, (m, name)) in [(MODE_FIRMWARE, "Firmware"), (MODE_PROFILE, "Profile"), (MODE_MANUAL, "Manual")].into_iter().enumerate() {
            let q = r(a.x + i as f32 * w, a.y, w, a.h);
            let on = self.cfg.mode == m;
            let hot = self.hit(q, A::Mode(m));
            if on {
                c.round(q.inset(2.0, 2.0), 4.0, 0xFF3A3D42);
                c.fill(r(q.x + w / 2.0 - 9.0, q.y + q.h - 4.0, 18.0, 2.0), RED);
            } else if hot { c.round(q.inset(2.0, 2.0), 4.0, HOVER) }
            c.text(q, name, 12.5, on, if on { TEXT } else { DIM }, Center);
        }
        let _ = s;
    }

    /// Manual level chips.
    fn levels(&mut self, c: &mut Canvas, a: R, s: &Snapshot, per_row: usize) {
        let gap = 4.0;
        let w = (a.w - gap * (per_row - 1) as f32) / per_row as f32;
        let rows = 9usize.div_ceil(per_row) as f32;
        let h = (a.h - gap * (rows - 1.0)) / rows;
        for i in 0..9 {
            let level = from_rank(i);
            let (col, row) = (i as usize % per_row, i as usize / per_row);
            let wide = if per_row < 9 && i == 8 { w * 2.0 + gap } else { w };
            let q = r(a.x + col as f32 * (w + gap), a.y + row as f32 * (h + gap), wide, h);
            let on = self.cfg.mode == MODE_MANUAL && self.cfg.manual_level == level as i32;
            let hot = self.hit(q, A::Manual(level));
            c.round(q, 4.0, if on { SILVER } else if hot { HOVER } else { RAISED });
            let name = if i == 0 { "Off".into() } else if i == 8 { "Max".into() } else { label(level) };
            c.text(q, &name, 12.0, on, if on { BG } else { DIM }, Center);
        }
        let _ = s;
    }

    fn control_panel(&mut self, c: &mut Canvas, mut a: R, s: &Snapshot) {
        let mut m = a.top(38.0 + 30.0 + 66.0);
        c.round(m, 5.0, PANEL);
        m.top(8.0);
        let q = m.top(30.0).inset(8.0, 0.0);
        self.mode_switch(c, q, s);
        let mut t = m.top(30.0);
        t.top(4.0);
        title(c, t, "MANUAL LEVEL");
        self.levels(c, r(m.x + 8.0, m.y + 1.0, m.w - 16.0, 56.0), s, 5);
        a.top(8.0);
        if let Some(f) = self.fix(s) {
            let b = a.bottom(98.0);
            a.bottom(8.0);
            self.driver_box(c, b, f);
        }
        self.profile_list(c, a);
    }

    /// What the user has to do before the fan can be controlled, if anything.
    fn fix(&self, s: &Snapshot) -> Option<&'static sys::Fix> { if self.demo { None } else { sys::fix(s.link) } }

    fn driver_box(&mut self, c: &mut Canvas, a: R, f: &sys::Fix) {
        c.round(a, 5.0, PANEL);
        c.fill(r(a.x, a.y + 8.0, 2.0, a.h - 16.0), RED);
        c.text(r(a.x + 12.0, a.y + 6.0, a.w - 24.0, 18.0), f.title, 12.5, true, TEXT, Left);
        c.text(r(a.x + 12.0, a.y + 24.0, a.w - 24.0, 15.0), f.text[0], 11.5, false, DIM, Left);
        c.text(r(a.x + 12.0, a.y + 39.0, a.w - 24.0, 15.0), f.text[1], 11.5, false, DIM, Left);
        self.button(c, r(a.x + 12.0, a.y + 62.0, a.w - 24.0, 26.0), f.button, A::Driver, true);
    }

    fn profile_list(&mut self, c: &mut Canvas, mut a: R) {
        c.round(a, 5.0, PANEL);
        let mut t = a.top(32.0);
        title(c, t, "PROFILES");
        t.right(8.0);
        let b = r(t.x + t.w - 54.0, t.y + 6.0, 54.0, 20.0);
        self.button(c, b, "+ New", A::NewProfile, false);
        a.bottom(6.0);
        let n = self.cfg.profiles.len() as f32;
        let h = (a.h / n).clamp(36.0, 44.0);
        self.list = a;
        self.scroll_max = (n * h - a.h).max(0.0);
        self.scroll = self.scroll.clamp(0.0, self.scroll_max);
        c.clip_text(Some(a));
        for i in 0..self.cfg.profiles.len() {
            let y = a.y + i as f32 * h - self.scroll;
            // Rows are only drawn whole, so the shapes never need clipping.
            if y < a.y - 0.5 || y + h > a.y + a.h + 0.5 { continue }
            let q = r(a.x, y, a.w, h);
            let p = &self.cfg.profiles[i];
            let (name, hint, icon) = (p.name.clone(), p.hint(), p.icon.clone());
            let on = p.id == self.cfg.profile;
            let live = on && self.cfg.mode == MODE_PROFILE;
            let hot = self.hit(q, A::Profile(i));
            if on { c.fill(q, RAISED) } else if hot { c.fill(q, HOVER) }
            if live { c.fill(r(q.x, q.y, 3.0, q.h), RED) }
            c.icon(&icon, q.x + 13.0, q.y + h / 2.0 - 10.0, 20.0, if on { TEXT } else { DIM });
            c.text(r(q.x + 43.0, q.y + h / 2.0 - 16.0, q.w - 50.0, 17.0), &name, 12.5, on, if on { TEXT } else { SILVER }, Left);
            c.text(r(q.x + 43.0, q.y + h / 2.0 + 0.5, q.w - 50.0, 14.0), &hint, 10.5, false, FAINT, Left);
        }
        c.clip_text(None);
        if self.scroll_max > 0.0 {
            let len = a.h * a.h / (n * h);
            c.round(r(a.x + a.w - 4.0, a.y + (a.h - len) * self.scroll / self.scroll_max, 3.0, len), 1.5, FAINT);
        }
    }

    fn profile_cards(&mut self, c: &mut Canvas, a: R) {
        let n = self.cfg.profiles.len() + 1;
        let (cols, gap) = (3usize, 10.0);
        let rows = n.div_ceil(cols);
        let w = (a.w - gap * (cols - 1) as f32) / cols as f32;
        let h = ((a.h - gap * 2.0) / 3.0).clamp(58.0, 104.0);
        self.list = a;
        self.scroll_max = (rows as f32 * (h + gap) - gap - a.h).max(0.0);
        // Snap to whole rows so no card is cut off.
        let step = h + gap;
        self.scroll = self.scroll.clamp(0.0, (self.scroll_max / step).ceil() * step);
        let first = (self.scroll / step).round();
        for i in 0..n {
            let y = a.y + ((i / cols) as f32 - first) * step;
            if y < a.y - 1.0 || y + h > a.y + a.h + 1.0 { continue }
            let q = r(a.x + (i % cols) as f32 * (w + gap), y, w, h);
            if i == n - 1 {
                let hot = self.hit(q, A::NewProfile);
                c.outline(q, 5.0, if hot { DIM } else { EDGE });
                c.icon("plus", q.x + 14.0, q.y + h / 2.0 - 11.0, 22.0, DIM);
                c.text(r(q.x + 48.0, q.y, q.w - 54.0, h), "New profile", 13.0, false, DIM, Left);
                continue;
            }
            let p = &self.cfg.profiles[i];
            let (name, hint, icon) = (p.name.clone(), p.hint(), p.icon.clone());
            let on = p.id == self.cfg.profile && self.cfg.mode == MODE_PROFILE;
            let hot = self.hit(q, A::Profile(i));
            c.round(q, 5.0, if on { RAISED } else if hot { HOVER } else { PANEL });
            if on { c.outline(q, 5.0, FAINT); c.fill(r(q.x, q.y + 10.0, 3.0, h - 20.0), RED) }
            c.icon(&icon, q.x + 14.0, q.y + h / 2.0 - 12.0, 24.0, if on { TEXT } else { DIM });
            c.text(r(q.x + 50.0, q.y + h / 2.0 - 19.0, q.w - 56.0, 20.0), &name, 13.5, true, TEXT, Left);
            c.text(r(q.x + 50.0, q.y + h / 2.0 + 1.0, q.w - 56.0, 16.0), &hint, 11.0, false, DIM, Left);
        }
    }

    fn curve_panel(&mut self, c: &mut Canvas, mut a: R, s: &Snapshot) {
        c.round(a, 5.0, PANEL);
        let p = self.cfg.active().clone();
        let mut t = a.top(36.0);
        t.right(8.0);
        let bar = |t: &mut R, w: f32| { let q = t.right(w); t.right(4.0); r(q.x, q.y + 7.0, q.w, 22.0) };
        if p.is_builtin() {
            if !p.is_stock() { let q = bar(&mut t, 48.0); self.button(c, q, "Reset", A::ResetProfile, false) }
        } else {
            let sure = self.confirm_delete;
            let q = bar(&mut t, if sure { 92.0 } else { 52.0 });
            self.button(c, q, if sure { "Really delete?" } else { "Delete" }, A::DeleteProfile, false);
            let q = bar(&mut t, 58.0);
            self.button(c, q, "Rename", A::EditProfile, false);
        }
        let q = bar(&mut t, 62.0); self.button(c, q, "– Point", A::RemovePoint, false);
        let q = bar(&mut t, 62.0); self.button(c, q, "+ Point", A::AddPoint, false);
        c.icon(&p.icon, t.x + 12.0, t.y + 9.0, 18.0, SILVER);
        c.text(r(t.x + 38.0, t.y, t.w - 42.0, t.h), &p.name, 13.0, true, TEXT, Left);

        let row = 21.0;
        let table = a.bottom(4.0 * row + 10.0);
        self.point_table(c, r(table.x + 10.0, table.y, table.w - 20.0, 4.0 * row), &p.points, s, row);
        self.draw_chart(c, r(a.x + 44.0, a.y + 4.0, a.w - 58.0, a.h - 32.0), &p.points, s);
    }

    fn draw_chart(&mut self, c: &mut Canvas, g: R, points: &[Point], s: &Snapshot) {
        self.chart = g;
        self.hit(g, A::Chart);
        for i in 0..10 {
            let y = row_y(g, i);
            c.hline(g.x, y, g.w, if i == 0 { 0xFF3A3D42 } else { 0xFF222427 });
            // On short charts the labels would collide, so thin them out.
            if g.h > 125.0 || i % 2 == 0 || i == 9 {
                let name = if i == 0 { "Off".into() } else { let l = label(from_rank(i)); if l == "MAX" { "Max".into() } else if l == "AUTO" { "Auto".into() } else { l } };
                if !(g.h <= 125.0 && i == 8) { c.text(r(g.x - 40.0, y - 8.0, 32.0, 16.0), &name, 10.5, false, FAINT, Right) }
            }
        }
        for t in (30..=100).step_by(10) {
            let x = temp_x(g, t as f32);
            c.vline(x, g.y, g.h, 0xFF222427);
            let l = self.temp(t);
            c.text(r(x - 20.0, g.y + g.h + 4.0, 40.0, 14.0), &l, 10.5, false, FAINT, Center);
        }
        if points.is_empty() { return }
        let mut line = vec![(g.x, row_y(g, rank(points[0].level)))];
        for p in points {
            let x = temp_x(g, p.temp as f32);
            line.push((x, line.last().unwrap().1));
            line.push((x, row_y(g, rank(p.level))));
        }
        line.push((g.x + g.w, line.last().unwrap().1));
        let mut area = line.clone();
        area.push((g.x + g.w, g.y + g.h));
        area.push((g.x, g.y + g.h));
        c.polygon(&area, 0x1EC3C7CC);
        // Above this temperature the firmware takes over whatever the curve says.
        let cx = temp_x(g, self.cfg.critical as f32);
        if cx < g.x + g.w {
            c.fill(r(cx, g.y, g.x + g.w - cx, g.h), 0x30D92B2B);
        }
        c.polyline(&line, 1.8, SILVER);
        if s.live() {
            let x = temp_x(g, (s.max_temp as f32).clamp(T_MIN, T_MAX));
            c.fill(r(x - 0.5, g.y, 1.0, g.h), RED);
            c.dot(x, row_y(g, rank(s.status.fan_reg)), 4.0, RED);
        }
        for (i, p) in points.iter().enumerate() {
            let (x, y) = (temp_x(g, p.temp as f32), row_y(g, rank(p.level)));
            let hot = self.hit(r(x - 11.0, y - 11.0, 22.0, 22.0), A::Handle(i)) || self.drag == Some(i);
            c.dot(x, y, if hot { 7.0 } else { 5.5 }, PANEL);
            c.dot(x, y, if hot { 5.5 } else { 4.0 }, if self.sel.0 == i { TEXT } else { SILVER });
        }
        if let Some(p) = self.drag.and_then(|i| points.get(i)) {
            let (x, y) = (temp_x(g, p.temp as f32), row_y(g, rank(p.level)));
            let b = r((x + 12.0).min(g.x + g.w - 84.0), (y - 28.0).max(g.y), 84.0, 20.0);
            c.round(b, 4.0, 0xFF3A3D42);
            let t = format!("{}  ·  {}", self.temp(p.temp), label(p.level));
            c.text(b, &t, 11.5, true, TEXT, Center);
        }
    }

    fn point_table(&mut self, c: &mut Canvas, a: R, points: &[Point], s: &Snapshot, row: f32) {
        let head = 76.0;
        let w = ((a.w - head) / points.len().max(1) as f32).min(72.0);
        for (k, name) in ["Temperature", "Level", "Rise margin", "Fall margin"].iter().enumerate() {
            let y = a.y + k as f32 * row;
            c.hline(a.x, y, a.w, EDGE);
            c.text(r(a.x + 2.0, y, head, row), name, 11.0, false, DIM, Left);
        }
        for (i, p) in points.iter().enumerate() {
            let x = a.x + head + i as f32 * w;
            if s.active_point == Some(i) && self.cfg.mode == MODE_PROFILE { c.fill(r(x, a.y, w, 2.0), RED) }
            let delay = |d: i32| if d == 0 { "–".into() } else if self.cfg.fahrenheit { format!("{}°", d * 9 / 5) } else { format!("{d}°") };
            let values = [self.temp(p.temp), label(p.level), delay(p.up), delay(p.down)];
            for (k, v) in values.iter().enumerate() {
                let q = r(x, a.y + k as f32 * row, w, row);
                let on = self.sel == (i, k);
                let hot = self.hit(q, A::Cell(i, k));
                if on || hot { c.round(q.inset(1.0, 2.0), 3.0, if on { 0xFF3A3D42 } else { HOVER }) }
                let shown = if on && !self.typed.is_empty() { format!("{}_", self.typed) } else { v.clone() };
                let mut t = q;
                if on && w >= 50.0 {
                    let mut b = t.right(17.0);
                    b.h -= 2.0;
                    let up = r(b.x, b.y + 1.0, b.w, b.h / 2.0);
                    let down = r(b.x, b.y + 1.0 + b.h / 2.0, b.w, b.h / 2.0);
                    let (hu, hd) = (self.hit(up, A::Nudge(1)), self.hit(down, A::Nudge(-1)));
                    let (cx, m) = (b.x + b.w / 2.0 - 1.0, b.y + b.h / 2.0 + 1.0);
                    c.polygon(&[(cx - 3.5, m - 2.5), (cx + 3.5, m - 2.5), (cx, m - 6.5)], if hu { TEXT } else { DIM });
                    c.polygon(&[(cx - 3.5, m + 2.0), (cx + 3.5, m + 2.0), (cx, m + 6.0)], if hd { TEXT } else { DIM });
                }
                let colour = if k > 1 && v == "–" { FAINT } else if on { TEXT } else { SILVER };
                c.text(t, &shown, 12.0, on, colour, Center);
            }
        }
    }

    fn sensors(&mut self, c: &mut Canvas, mut a: R, s: &Snapshot, row: f32) {
        c.round(a, 5.0, PANEL);
        let t = a.top(26.0);
        title(c, t, "SENSORS");
        c.text(r(t.x, t.y, t.w - 12.0, t.h), "click to ignore", 10.5, false, FAINT, Right);
        for i in 0..SENSORS {
            let q = a.top(row);
            let off = self.cfg.ignored(i);
            if self.hit(q, A::Sensor(i)) { c.fill(q, HOVER) }
            let hottest = s.live() && i == s.max_sensor;
            let v = if s.live() { s.temps[i] } else { None };
            let ink = if off || v.is_none() { FAINT } else if hottest { TEXT } else { SILVER };
            c.text(r(q.x + 12.0, q.y, 22.0, q.h), &(i + 1).to_string(), 10.5, false, FAINT, Left);
            let name = self.cfg.sensor_names[i].clone();
            c.text(r(q.x + 32.0, q.y, 62.0, q.h), &name, 11.5, hottest, ink, Left);
            let bar = r(q.x + 96.0, q.y + q.h / 2.0 - 1.5, q.w - 96.0 - 54.0, 3.0);
            c.round(bar, 1.5, RAISED);
            if off {
                c.text(r(q.x, q.y, q.w - 12.0, q.h), "ignored", 10.5, false, FAINT, Right);
            } else if let Some(v) = v {
                let f = ((v as f32 - 20.0) / 80.0).clamp(0.02, 1.0);
                c.round(r(bar.x, bar.y, bar.w * f, bar.h), 1.5, if hottest { RED } else { 0xFF7C8087 });
                let t = self.temp(v);
                c.text(r(q.x, q.y, q.w - 12.0, q.h), &t, 12.0, hottest, ink, Right);
            } else {
                c.text(r(q.x, q.y, q.w - 12.0, q.h), "–", 11.5, false, FAINT, Right);
            }
        }
    }

    fn settings(&mut self, c: &mut Canvas, mut a: R, row: f32, wide: bool) {
        c.round(a, 5.0, PANEL);
        title(c, a.top(26.0), "SETTINGS");
        let toggles = [
            (Toggle::Startup, "Launch at startup"), (Toggle::Minimized, "Start minimised"), (Toggle::CloseToTray, "Close to tray"),
            (Toggle::OnTop, "Always on top"), (Toggle::Hotkeys, "Global hotkeys"), (Toggle::Lid, "Firmware control while lid is closed"),
            (Toggle::Steady, "Steady fan"), (Toggle::DualFan, "Second fan"), (Toggle::ExtSensors, "Extended sensors (9–12)"), (Toggle::TrayFan, "Tray colour by fan speed"),
            (Toggle::Beep, "Beep on level change"), (Toggle::LogFile, "Event log to file"), (Toggle::LogCsv, "Readings to CSV"),
        ];
        let size = if wide { 13.0 } else { 11.5 };
        if wide { a.top(4.0); }
        for (t, name) in toggles.into_iter().filter(|t| sys::offers(t.0)) {
            let name = if !wide && t == Toggle::Lid { "Firmware when lid is closed" } else { name };
            let q = a.top(row);
            if self.hit(q, A::Toggle(t)) { c.fill(q, HOVER) }
            c.text(r(q.x + 12.0, q.y, q.w - 56.0, q.h), name, size, false, SILVER, Left);
            if t == Toggle::Hotkeys {
                let b = r(q.x + q.w - 38.0 - 66.0, q.y + (q.h - 17.0) / 2.0, 58.0, 17.0);
                self.button(c, b, "Edit…", A::Shortcuts, false);
            }
            let on = if t == Toggle::Startup { self.startup } else { Some(*self.flag(t)) };
            let k = r(q.x + q.w - 38.0, q.y + q.h / 2.0 - 6.0, 26.0, 12.0);
            c.round(k, 6.0, if on == Some(true) { 0xFF8A8E95 } else { 0xFF33363B });
            if let Some(on) = on { c.dot(if on { k.x + 20.0 } else { k.x + 6.0 }, k.y + 6.0, 4.2, if on { 0xFFFFFFFF } else { FAINT }) }
        }
        let steps = [
            (Step::Cycle, "Update every", format!("{} s", self.cfg.cycle)),
            (Step::ManualExit, "Manual mode limit", self.temp(self.cfg.manual_exit)),
            (Step::Critical, "Critical, firmware takes over", self.temp(self.cfg.critical)),
        ];
        for (k, name, value) in steps {
            let q = a.top(row);
            c.text(r(q.x + 12.0, q.y, q.w - 90.0, q.h), name, size, false, SILVER, Left);
            let y = q.y + (q.h - 16.0) / 2.0;
            for (dx, d, icon) in [(80.0, -1, "minus"), (28.0, 1, "plus")] {
                let b = r(q.x + q.w - dx, y, 16.0, 16.0);
                let hot = self.hit(b, A::Step(k, d));
                c.round(b, 3.0, if hot { 0xFF3A3D42 } else { RAISED });
                c.icon(icon, b.x + 1.5, b.y + 1.5, 13.0, SILVER);
            }
            c.text(r(q.x + q.w - 64.0, q.y, 36.0, q.h), &value, size, false, TEXT, Center);
        }
        let (f, basic) = (self.cfg.fahrenheit, self.basic);
        for (name, l, rr, on, al, ar) in [
            ("Units", "°C", "°F", f, A::Units(false), A::Units(true)),
            ("Layout", "Professional", "Basic", basic, A::Layout(false), A::Layout(true)),
        ] {
            let mut q = a.top(row + 1.0);
            c.text(r(q.x + 12.0, q.y, 80.0, q.h), name, size, false, SILVER, Left);
            q.right(12.0);
            let (w1, w2) = if name == "Units" { (30.0, 30.0) } else { (86.0, 44.0) };
            for (w, name, act, on) in [(w2, rr, ar, on), (w1, l, al, !on)] {
                let b = q.right(w);
                let b = r(b.x, b.y + (b.h - 17.0) / 2.0, b.w, 17.0);
                let hot = self.hit(b, act);
                c.fill(b, if on { 0xFF44484E } else if hot { HOVER } else { RAISED });
                c.text(b, name, 11.0, on, if on { TEXT } else { DIM }, Center);
            }
        }
        a.top(if wide { 10.0 } else { 3.0 });
        let h = if wide { 28.0 } else { (a.h - 6.0).clamp(18.0, 24.0) };
        let w = if wide { 150.0 } else { (a.w - 30.0) / 2.0 };
        self.button(c, r(a.x + 12.0, a.y, w, h), "Import .ini…", A::Import, false);
        self.button(c, r(a.x + 18.0 + w, a.y, w, h), "Data folder", A::Folder, false);
    }

    fn history(&mut self, c: &mut Canvas, mut a: R, s: &Snapshot) {
        c.round(a, 5.0, PANEL);
        let t = a.top(26.0);
        title(c, t, "HISTORY");
        let mut l = r(t.x, t.y, t.w - 12.0, t.h);
        for (name, colour) in [("Fan 1 rpm", 0xFF9DA2A9), ("Temperature", RED)] {
            let w = c.measure(name, 10.5, false);
            c.text(l, name, 10.5, false, DIM, Right);
            c.fill(r(l.x + l.w - w - 13.0, l.y + 12.5, 9.0, 2.0), colour);
            l.w -= w + 24.0;
        }
        let g = r(a.x + 34.0, a.y + 4.0, a.w - 78.0, a.h - 14.0);
        for (i, t) in [100, 75, 50, 25].into_iter().enumerate() {
            let y = g.y + g.h * i as f32 / 3.0;
            c.hline(g.x, y, g.w, 0xFF222427);
            let l = self.temp(t);
            c.text(r(g.x - 36.0, y - 7.0, 32.0, 14.0), &l, 10.0, false, FAINT, Right);
            c.text(r(g.x + g.w + 5.0, y - 7.0, 36.0, 14.0), &((t - 25) * 80).to_string(), 10.0, false, FAINT, Left);
        }
        let n = (g.w / 2.0) as usize;
        let shown = s.history.len().min(n).min(HISTORY);
        if shown < 2 {
            c.text(g, "Collecting…", 11.5, false, FAINT, Center);
            return;
        }
        let x = |i: usize| g.x + g.w - (shown - 1 - i) as f32 * 2.0;
        let y = |f: f32| g.y + g.h * (1.0 - f.clamp(0.0, 1.0));
        let recent = || s.history.iter().skip(s.history.len() - shown).enumerate();
        let fan: Vec<_> = recent().map(|(i, h)| (x(i), y(h.1 as f32 / 6000.0))).collect();
        let temp: Vec<_> = recent().map(|(i, h)| (x(i), y((h.0 as f32 - 25.0) / 75.0))).collect();
        c.polyline(&fan, 1.2, 0xFF9DA2A9);
        c.polyline(&temp, 1.5, RED);
    }

    fn log(&mut self, c: &mut Canvas, mut a: R, s: &Snapshot) {
        c.round(a, 5.0, PANEL);
        title(c, a.top(26.0), "EVENT LOG");
        a.bottom(6.0);
        let row = 16.0;
        let n = (a.h / row) as usize;
        for (time, text) in s.log.iter().skip(s.log.len().saturating_sub(n)) {
            let q = a.top(row);
            c.text(r(q.x + 12.0, q.y, 52.0, q.h), time, 10.5, false, FAINT, Left);
            c.text(r(q.x + 62.0, q.y, q.w - 72.0, q.h), text, 11.5, false, SILVER, Left);
        }
    }

    fn button(&mut self, c: &mut Canvas, a: R, name: &str, act: A, primary: bool) {
        let hot = self.hit(a, act);
        c.round(a, 4.0, match (primary, hot) { (true, false) => SILVER, (true, true) => 0xFFFFFFFF, (_, true) => 0xFF3A3D42, _ => RAISED });
        c.text(a, name, 11.5, primary, if primary { BG } else { SILVER }, Center);
    }

    // ---- new / rename dialog ---------------------------------------------------------------

    fn templates(&self) -> Vec<Profile> {
        let mut v: Vec<Profile> = BUILTINS.iter().map(Builtin::profile).collect();
        v.push(LINEAR.profile());
        let p = self.cfg.active();
        v.push(Profile { name: format!("Copy of {}", p.name), ..p.clone() });
        v
    }

    fn draw_modal(&mut self, c: &mut Canvas, all: R) {
        c.fill(all, 0xB0000000);
        self.hit(all, A::Cancel);
        let creating = self.modal.as_ref().unwrap().edit.is_none();
        let (w, h) = (580.0, if creating { 416.0 } else { 210.0 });
        let mut b = r((all.w - w) / 2.0, (all.h - h) / 2.0, w, h);
        c.round(b, 6.0, 0xFF1B1D1F);
        c.outline(b, 6.0, 0xFF44484E);
        c.fill(r(b.x + 18.0, b.y, 34.0, 2.0), RED);
        self.hit(b, A::Block);
        b = b.inset(18.0, 0.0);
        c.text(b.top(44.0), if creating { "New profile" } else { "Rename profile" }, 15.0, true, TEXT, Left);
        let m = self.modal.as_ref().unwrap();
        let (sel_t, sel_i) = (m.template, m.icon);
        if creating {
            c.text(b.top(18.0), "START FROM", 10.5, true, FAINT, Left);
            let grid = b.top(212.0);
            let (gw, gh, gap) = ((grid.w - 4.0 * 6.0) / 5.0, 100.0, 6.0);
            for (i, t) in self.templates().iter().enumerate() {
                let q = r(grid.x + (i % 5) as f32 * (gw + gap), grid.y + (i / 5) as f32 * (gh + gap), gw, gh);
                let hot = self.hit(q, A::Template(i));
                c.round(q, 4.0, if i == sel_t { 0xFF33363B } else if hot { HOVER } else { RAISED });
                if i == sel_t { c.outline(q, 4.0, SILVER) }
                let g = r(q.x + 10.0, q.y + 10.0, q.w - 20.0, 44.0);
                let mut line = vec![(g.x, mini_y(g, t.points[0].level))];
                for p in &t.points {
                    let x = g.x + g.w * ((p.temp as f32 - T_MIN) / (T_MAX - T_MIN)).clamp(0.0, 1.0);
                    line.push((x, line.last().unwrap().1));
                    line.push((x, mini_y(g, p.level)));
                }
                line.push((g.x + g.w, line.last().unwrap().1));
                c.polyline(&line, 1.4, if i == sel_t { TEXT } else { DIM });
                c.icon(&t.icon, q.x + 9.0, q.y + 66.0, 16.0, SILVER);
                c.text(r(q.x + 29.0, q.y + 62.0, q.w - 33.0, 24.0), &t.name, 11.0, i == sel_t, TEXT, Left);
            }
        }
        let mut line = b.top(26.0);
        c.text(line.left(46.0), "Name", 12.0, false, DIM, Left);
        let f = r(line.x, line.y, line.w, 26.0);
        c.round(f, 4.0, BG);
        c.outline(f, 4.0, 0xFF44484E);
        self.edit_rect = r(f.x + 8.0, f.y + 5.0, f.w - 16.0, 17.0);
        if sys::DRAWS_EDIT {
            let (q, name) = (self.edit_rect, self.modal.as_ref().unwrap().name.clone());
            let w = c.measure(&name, 13.0, false);
            if self.edit_all { c.fill(r(q.x - 1.0, q.y, w + 2.0, q.h), 0xFF44484E) }
            c.text(q, &name, 13.0, false, TEXT, Left);
            c.fill(r(q.x + w + 1.0, q.y, 1.0, q.h), TEXT);
        }
        b.top(10.0);
        let mut line = b.top(30.0);
        c.text(line.left(46.0), "Icon", 12.0, false, DIM, Left);
        for (i, n) in PROFILE_ICONS.iter().enumerate() {
            let q = r(line.x + i as f32 * 35.0, line.y, 31.0, 30.0);
            let hot = self.hit(q, A::Icon(i));
            c.round(q, 4.0, if i == sel_i { 0xFF3A3D42 } else if hot { HOVER } else { RAISED });
            if i == sel_i { c.outline(q, 4.0, SILVER) }
            c.icon(n, q.x + 6.0, q.y + 5.5, 19.0, if i == sel_i { TEXT } else { DIM });
        }
        let mut foot = b.bottom(44.0);
        let ok = foot.right(96.0);
        self.button(c, r(ok.x, ok.y, ok.w, 28.0), if creating { "Create" } else { "Save" }, A::Save, true);
        foot.right(8.0);
        let no = foot.right(84.0);
        self.button(c, r(no.x, no.y, no.w, 28.0), "Cancel", A::Cancel, false);
    }

    // ---- shortcuts dialog ------------------------------------------------------------------

    fn draw_shortcuts(&mut self, c: &mut Canvas, all: R) {
        let Some(d) = &self.shortcuts else { return };
        let (capture, held, note) = (d.capture.clone(), d.held, d.note.clone());
        const ROW: f32 = 26.0;
        let fixed = keys::ACTIONS.len();
        c.fill(all, 0xB0000000);
        self.hit(all, A::Cancel);
        let (w, h) = (720.0, 128.0 + fixed as f32 * ROW);
        let mut b = r((all.w - w) / 2.0, (all.h - h) / 2.0, w, h);
        c.round(b, 6.0, 0xFF1B1D1F);
        c.outline(b, 6.0, 0xFF44484E);
        c.fill(r(b.x + 18.0, b.y, 34.0, 2.0), RED);
        self.hit(b, A::Block);
        b = b.inset(18.0, 0.0);
        let mut t = b.top(44.0);
        let k = t.right(30.0);
        let sw = r(k.x + 4.0, k.y + 16.0, 26.0, 12.0);
        let on = self.cfg.hotkeys;
        self.hit(r(sw.x - 60.0, sw.y - 8.0, 90.0, 28.0), A::Toggle(Toggle::Hotkeys));
        c.round(sw, 6.0, if on { 0xFF8A8E95 } else { 0xFF33363B });
        c.dot(if on { sw.x + 20.0 } else { sw.x + 6.0 }, sw.y + 6.0, 4.2, if on { 0xFFFFFFFF } else { FAINT });
        c.text(t, if on { "On" } else { "Off" }, 12.0, false, DIM, Right);
        c.text(t, "Global hotkeys", 15.0, true, TEXT, Left);

        let actions = self.cfg.actions();
        let shown = (actions.len() - fixed).min(fixed);
        let last = actions.len() - fixed - shown;
        let first = { let d = self.shortcuts.as_mut().unwrap(); d.first = d.first.min(last); d.first };
        let mut heads = b.top(20.0);
        let half = (b.w - 20.0) / 2.0;
        c.text(heads.left(half + 20.0), "ACTIONS", 10.5, true, FAINT, Left);
        c.text(heads, "PROFILES", 10.5, true, FAINT, Left);
        if last > 0 { c.text(heads, &format!("{}–{} of {}, scroll for more", first + 1, first + shown, shown + last), 10.5, false, FAINT, Right) }
        for (i, (id, name)) in actions.iter().enumerate() {
            let (x, line) = if i < fixed { (b.x, i) } else {
                if !(first..first + shown).contains(&(i - fixed)) { continue }
                (b.x + half + 20.0, i - fixed - first)
            };
            let q = r(x, b.y + line as f32 * ROW, half, ROW);
            c.hline(q.x, q.y, q.w, EDGE);
            c.text(r(q.x, q.y, q.w - 178.0, q.h), name, 12.0, false, SILVER, Left);
            let k = r(q.x + q.w - 172.0, q.y + 3.0, 150.0, ROW - 6.0);
            let hot = self.hit(k, A::Shortcut(i));
            let key = self.cfg.keys.get(id).copied();
            let waiting = capture.as_ref() == Some(id);
            let clash = on && self.refused.contains(id);
            c.round(k, 4.0, if waiting { BG } else if hot { 0xFF3A3D42 } else { RAISED });
            if waiting || clash { c.outline(k, 4.0, if clash && !waiting { RED } else { SILVER }) }
            let text = match key {
                _ if waiting && held != 0 => format!("{}…", keys::mods_text(held)),
                _ if waiting => "Press keys…".into(),
                Some(h) => sys::hotkey_text(h),
                None => "–".into(),
            };
            c.text(k.inset(4.0, 0.0), &text, 11.5, waiting, if waiting { TEXT } else if key.is_none() || !on { FAINT } else { TEXT }, Center);
            if key.is_some() {
                let e = r(q.x + q.w - 20.0, q.y + 3.0, 20.0, ROW - 6.0);
                let hot = self.hit(e, A::ClearShortcut(i));
                c.icon("close", e.x + 3.5, e.y + 3.5, 13.0, if hot { TEXT } else { FAINT });
            }
        }
        let foot = b.bottom(44.0);
        let ok = r(foot.x + foot.w - 84.0, foot.y + 4.0, 84.0, 28.0);
        self.button(c, ok, "Done", A::Cancel, true);
        self.button(c, r(ok.x - 116.0, ok.y, 108.0, 28.0), "Restore defaults", A::ResetShortcuts, false);
        let note = if capture.is_some() && note.is_empty() { "Esc cancels, Del clears.".into() }
            else if !note.is_empty() { note }
            else if on && !self.refused.is_empty() { "Outlined in red: in use by another program.".into() }
            else if !on { "Hotkeys are off. Turn them on at the top right.".into() }
            else { "Click a shortcut to change it. They work from any program.".into() };
        c.text(r(foot.x, ok.y, foot.w - 212.0, 28.0), &note, 11.5, false, DIM, Left);
    }

    pub fn capturing(&self) -> bool { self.shortcuts.as_ref().is_some_and(|d| d.capture.is_some()) }

    /// Stop waiting for keys. The window layer then puts the registered shortcuts back.
    pub fn stop_capture(&mut self) {
        if let Some(d) = &mut self.shortcuts && d.capture.take().is_some() { d.held = 0; self.cmds.push(Cmd::Hotkeys) }
    }

    /// A key went down (or a modifier changed) while a shortcut is being recorded.
    pub fn record(&mut self, vk: u32, mods: u8, down: bool) {
        let Some(d) = &mut self.shortcuts else { return };
        let Some(action) = d.capture.clone() else { return };
        let vk = vk as u8;
        d.held = mods;
        if !down || keys::is_modifier(vk) { return }
        d.note.clear();
        match (mods, vk) {
            (0, 0x1B) => {}
            (0, 0x08 | 0x2E) => { self.cfg.bind(&action, None); self.dirty = true }
            _ => {
                let key = Hotkey { mods, vk };
                if !key.usable() { d.note = format!("Add Ctrl, Alt or {}, or use a function key.", sys::SUPER); return }
                if let Some(loser) = self.cfg.bind(&action, Some(key)) {
                    let name = self.cfg.actions().into_iter().find(|a| a.0 == loser).map_or(loser, |a| a.1);
                    d.note = format!("{} was taken from “{name}”.", sys::hotkey_text(key));
                }
                self.dirty = true;
            }
        }
        self.stop_capture();
    }

    /// Carry out a shortcut.
    pub fn run(&mut self, action: &str) {
        let toggle = |mode: i32, a: i32, b: i32| if mode == a { b } else { a };
        let (mode, n, i) = (self.cfg.mode, self.cfg.profiles.len(), self.cfg.active_index());
        let go = |ui: &mut Ui, i: Option<usize>| if let Some(i) = i { ui.cfg.mode = MODE_PROFILE; ui.act(A::Profile(i)) };
        let find = |ui: &Ui, id: &str| ui.cfg.profiles.iter().position(|p| p.id == id);
        match action {
            "firmware" => self.act(A::Mode(MODE_FIRMWARE)),
            "profile" => self.act(A::Mode(MODE_PROFILE)),
            "manual" => self.act(A::Mode(MODE_MANUAL)),
            "firmware-profile" => self.act(A::Mode(toggle(mode, MODE_FIRMWARE, MODE_PROFILE))),
            "firmware-manual" => self.act(A::Mode(toggle(mode, MODE_FIRMWARE, MODE_MANUAL))),
            "manual-profile" => self.act(A::Mode(toggle(mode, MODE_MANUAL, MODE_PROFILE))),
            "next" => go(self, Some((i + 1) % n)),
            "previous" => go(self, Some((i + n - 1) % n)),
            "last" => { let i = find(self, &self.cfg.last_profile); go(self, i) }
            "level-up" | "level-down" => {
                let k = rank(self.cfg.manual_level as u8) + if action == "level-up" { 1 } else { -1 };
                self.act(A::Manual(from_rank(k.clamp(0, 8))));
            }
            "window" => self.cmds.push(Cmd::ToggleWindow),
            _ => { let i = action.strip_prefix("profile:").and_then(|id| find(self, id)); go(self, i) }
        }
    }

    fn open_modal(&mut self, edit: Option<usize>) {
        let p = match edit { Some(i) => self.cfg.profiles[i].clone(), None => self.templates()[0].clone() };
        let icon = PROFILE_ICONS.iter().position(|i| *i == p.icon).unwrap_or(0);
        let name = if edit.is_some() { p.name } else { self.free_name(&p.name) };
        self.cmds.push(Cmd::OpenEdit(name.clone()));
        self.modal = Some(Modal { edit, template: 0, icon, name, named: false });
    }

    /// "My Balanced", "My Balanced 2", ...
    fn free_name(&self, base: &str) -> String {
        let base = if base.starts_with("Copy of ") { base.to_string() } else { format!("My {base}") };
        let taken = |n: &str| self.cfg.profiles.iter().any(|p| p.name == n);
        if !taken(&base) { return base }
        (2..).map(|i| format!("{base} {i}")).find(|n| !taken(n)).unwrap()
    }

    pub fn name_typed(&mut self, name: String) {
        if let Some(m) = &mut self.modal && m.name != name { m.name = name; m.named = true }
    }

    /// Typing into the name field that `draw_modal` draws; `None` is Backspace.
    #[cfg(target_os = "linux")]
    pub fn type_name(&mut self, ch: Option<char>) {
        let all = std::mem::take(&mut self.edit_all);
        let Some(m) = &self.modal else { return };
        let mut name = if all { String::new() } else { m.name.clone() };
        match ch {
            Some(c) if !c.is_control() && name.chars().count() < 28 => name.push(c),
            None if !all => { name.pop(); }
            _ => {}
        }
        self.name_typed(name);
    }

    fn save_modal(&mut self) {
        let Some(m) = self.modal.take() else { return };
        self.cmds.push(Cmd::CloseEdit);
        let mut name = clean(&m.name, 28);
        let icon = PROFILE_ICONS[m.icon].to_string();
        match m.edit {
            Some(i) => {
                let p = &mut self.cfg.profiles[i];
                p.icon = icon;
                if !name.is_empty() { p.name = name }
            }
            None => {
                let t = self.templates().swap_remove(m.template);
                if name.is_empty() { name = self.free_name(&t.name) }
                let id = self.cfg.new_id();
                self.cfg.profiles.push(Profile { id: id.clone(), name, icon, points: t.points });
                self.cfg.choose(&id);
                self.cfg.mode = MODE_PROFILE;
                self.sel = (0, 0);
                self.scroll = f32::MAX; // reveal it; clamped when drawn
                if self.basic { self.page = 1 }
            }
        }
        self.dirty = true;
    }

    // ---- input ---------------------------------------------------------------------------

    fn flag(&mut self, t: Toggle) -> &mut bool {
        let c = &mut self.cfg;
        match t {
            Toggle::Startup => self.startup.get_or_insert(false),
            Toggle::Minimized => &mut c.start_minimized,
            Toggle::CloseToTray => &mut c.close_to_tray,
            Toggle::OnTop => &mut c.on_top,
            Toggle::Lid => &mut c.lid_firmware,
            Toggle::Hotkeys => &mut c.hotkeys,
            Toggle::Steady => &mut c.steady,
            Toggle::DualFan => &mut c.dual_fan,
            Toggle::ExtSensors => &mut c.ext_sensors,
            Toggle::LogFile => &mut c.log_file,
            Toggle::LogCsv => &mut c.log_csv,
            Toggle::Beep => &mut c.beep,
            Toggle::TrayFan => &mut c.tray_by_fan,
        }
    }

    pub fn press(&mut self, x: f32, y: f32, double: bool) {
        let a = self.at(x, y);
        if !matches!(a, A::Shortcut(_)) { self.stop_capture() }
        if a != A::DeleteProfile { self.confirm_delete = false }
        if !matches!(a, A::Nudge(_)) { self.typed.clear() }
        match a {
            A::Handle(i) => { self.drag = Some(i); self.sel = (i, 0) }
            A::Chart if double => self.insert_point(x, y),
            _ => self.act(a),
        }
    }

    pub fn act(&mut self, a: A) {
        let mut changed = true;
        match a {
            A::Mode(m) => self.cfg.mode = m,
            A::Manual(l) => { self.cfg.manual_level = l as i32; self.cfg.mode = MODE_MANUAL }
            A::Profile(i) if i < self.cfg.profiles.len() => {
                let id = self.cfg.profiles[i].id.clone();
                self.cfg.choose(&id);
                // On the editing page a click only selects unless profiles are in charge already.
                if !(self.basic && self.page == 1) { self.cfg.mode = MODE_PROFILE }
                self.sel = (0, 0);
            }
            A::ResetProfile => {
                let id = self.cfg.profile.clone();
                if let Some(b) = builtin(&id) { *self.profile() = b.profile() }
                self.sel = (0, 0);
            }
            A::DeleteProfile => {
                if !self.confirm_delete { self.confirm_delete = true; return }
                self.confirm_delete = false;
                let i = self.cfg.active_index();
                if !self.cfg.profiles[i].is_builtin() {
                    self.cfg.profiles.remove(i);
                    self.cfg.profile = BUILTINS[0].id.into();
                    self.cfg.sanitise(); // drops its shortcut
                    self.cmds.push(Cmd::Hotkeys);
                    self.sel = (0, 0);
                }
            }
            A::AddPoint => self.add_point(),
            A::RemovePoint => self.remove_point(self.sel.0),
            A::Nudge(d) => self.nudge(d),
            A::Sensor(i) => self.cfg.toggle_ignored(i),
            A::Toggle(Toggle::Startup) => {
                changed = false;
                if let Some(on) = self.startup { self.cmds.push(Cmd::Startup(!on)) }
            }
            A::Toggle(t) => {
                let f = self.flag(t);
                *f = !*f;
                let on = *f;
                match t {
                    Toggle::OnTop => self.cmds.push(Cmd::OnTop(on)),
                    Toggle::Hotkeys => self.cmds.push(Cmd::Hotkeys),
                    _ => {}
                }
            }
            A::Step(k, d) => {
                match k {
                    Step::Cycle => self.cfg.cycle += d,
                    Step::ManualExit => self.cfg.manual_exit += d,
                    Step::Critical => self.cfg.critical += d,
                }
                self.cfg.sanitise();
            }
            A::Units(f) => self.cfg.fahrenheit = f,
            A::ClearShortcut(i) => {
                if let Some((id, _)) = self.cfg.actions().get(i) { self.cfg.bind(id, None); }
                if let Some(d) = &mut self.shortcuts { d.note.clear() }
                self.cmds.push(Cmd::Hotkeys);
            }
            A::ResetShortcuts => {
                self.cfg.reset_keys();
                if let Some(d) = &mut self.shortcuts { d.note = "Defaults restored.".into() }
                self.cmds.push(Cmd::Hotkeys);
            }
            _ => changed = false,
        }
        match a {
            A::Page(p) => { self.page = p; self.scroll = 0.0 }
            A::Cell(i, k) => self.sel = (i, k),
            A::Layout(b) if b != self.basic => { self.basic = b; self.page = 0; self.scroll = 0.0; self.cmds.push(Cmd::Layout(b)) }
            A::NewProfile => self.open_modal(None),
            A::EditProfile => self.open_modal(Some(self.cfg.active_index())),
            A::Import => self.cmds.push(Cmd::Import),
            A::Folder => self.cmds.push(Cmd::Folder),
            A::Driver => self.cmds.push(Cmd::Driver),
            A::Min => self.cmds.push(Cmd::Minimize),
            A::Close => self.cmds.push(Cmd::Close),
            A::Save => self.save_modal(),
            A::Shortcuts => self.shortcuts = Some(Shortcuts::default()),
            A::Shortcut(i) => {
                let id = self.cfg.actions().get(i).map(|a| a.0.clone());
                if let Some(d) = &mut self.shortcuts { (d.capture, d.held) = (id, 0); d.note.clear() }
                self.cmds.push(Cmd::Hotkeys); // pauses them, so that existing ones can be pressed
            }
            A::Cancel if self.shortcuts.is_some() => { self.stop_capture(); self.shortcuts = None }
            A::Cancel if self.modal.take().is_some() => self.cmds.push(Cmd::CloseEdit),
            A::Icon(i) => if let Some(m) = &mut self.modal { m.icon = i },
            A::Template(i) => {
                let t = self.templates().swap_remove(i);
                let name = self.free_name(&t.name);
                if let Some(m) = &mut self.modal {
                    m.template = i;
                    if let Some(k) = PROFILE_ICONS.iter().position(|n| *n == t.icon) { m.icon = k }
                    if !m.named { m.name = name.clone(); self.cmds.push(Cmd::OpenEdit(name)) }
                }
            }
            _ => {}
        }
        self.dirty |= changed;
    }

    pub fn dragging(&self) -> bool { self.drag.is_some() }

    pub fn drag_to(&mut self, x: f32, y: f32) {
        let Some(i) = self.drag else { return };
        let g = self.chart;
        let t = (T_MIN + (x - g.x) / g.w * (T_MAX - T_MIN)).round() as i32;
        self.set_temp(i, t);
        self.set_rank(i, ((g.y + g.h - y) / g.h * 9.0).round() as i32);
    }
    pub fn release(&mut self) { self.drag = None }

    /// Temperatures stay strictly increasing.
    fn set_temp(&mut self, i: usize, t: i32) {
        let p = &mut self.profile().points;
        let lo = if i > 0 { p[i - 1].temp + 1 } else { T_MIN as i32 };
        let hi = p.get(i + 1).map_or(T_MAX as i32, |n| n.temp - 1);
        let t = t.clamp(lo, hi.max(lo));
        if p[i].temp != t { p[i].temp = t; self.dirty = true }
    }
    /// Levels never fall with rising temperature.
    fn set_rank(&mut self, i: usize, k: i32) {
        let p = &mut self.profile().points;
        let lo = if i > 0 { rank(p[i - 1].level) } else { 0 };
        let hi = p.get(i + 1).map_or(9, |n| rank(n.level));
        let k = k.clamp(lo, hi);
        if rank(p[i].level) != k { p[i].level = from_rank(k); self.dirty = true }
    }

    fn nudge(&mut self, d: i32) {
        self.typed.clear();
        let (i, k) = self.sel;
        let Some(p) = self.profile().points.get(i).copied() else { return };
        match k {
            0 => self.set_temp(i, p.temp + d),
            1 => self.set_rank(i, rank(p.level) + d),
            _ => self.set_delay(i, k, if k == 2 { p.up } else { p.down } + d),
        }
    }
    fn set_delay(&mut self, i: usize, k: usize, v: i32) {
        let p = &mut self.profile().points[i];
        let v = v.clamp(0, 20);
        let f = if k == 2 { &mut p.up } else { &mut p.down };
        if *f != v { *f = v; self.dirty = true }
    }

    fn insert_point(&mut self, x: f32, y: f32) {
        let g = self.chart;
        let t = (T_MIN + (x - g.x) / g.w * (T_MAX - T_MIN)).round() as i32;
        let k = ((g.y + g.h - y) / g.h * 9.0).round() as i32;
        let p = &mut self.profile().points;
        if p.len() >= MAX_POINTS || p.iter().any(|q| q.temp == t) { return }
        let i = p.iter().position(|q| q.temp > t).unwrap_or(p.len());
        let lo = if i > 0 { rank(p[i - 1].level) } else { 0 };
        let hi = p.get(i).map_or(9, |n| rank(n.level));
        p.insert(i, curve::pt(t, from_rank(k.clamp(lo, hi))));
        self.sel = (i, 0);
        self.dirty = true;
    }

    /// Insert after the selected point: halfway to the next one, or 5° above the last.
    fn add_point(&mut self) {
        let i = self.sel.0;
        let p = &mut self.profile().points;
        let i = i.min(p.len() - 1);
        if p.len() >= MAX_POINTS { return }
        let (a, next) = (p[i], p.get(i + 1).copied());
        let t = next.map_or(a.temp + 5, |n| (a.temp + n.temp) / 2);
        if t <= a.temp || t > T_MAX as i32 { return }
        let k = next.map_or((rank(a.level) + 1).min(8).max(rank(a.level)), |n| (rank(a.level) + rank(n.level)) / 2);
        p.insert(i + 1, curve::pt(t, from_rank(k)));
        self.sel = (i + 1, 0);
        self.dirty = true;
    }

    fn remove_point(&mut self, i: usize) {
        let p = &mut self.profile().points;
        if p.len() < 2 || i >= p.len() { return }
        p.remove(i);
        let n = p.len();
        self.sel = (i.min(n - 1), self.sel.1);
        self.dirty = true;
    }

    pub fn right_click(&mut self, x: f32, y: f32) {
        if let A::Handle(i) = self.at(x, y) { self.remove_point(i) }
    }

    pub fn wheel(&mut self, x: f32, y: f32, notches: f32) {
        if self.modal.is_some() { return }
        if let Some(d) = &mut self.shortcuts {
            d.first = if notches > 0.0 { d.first.saturating_sub(1) } else { d.first + 1 }; // limited when drawn
            return;
        }
        match self.at(x, y) {
            A::Cell(i, k) => { self.sel = (i, k); self.nudge(notches.signum() as i32) }
            A::Step(k, _) => self.act(A::Step(k, notches.signum() as i32)),
            _ if self.list.has(x, y) => {
                let step = if self.basic && self.page == 0 { ((self.list.h - 20.0) / 3.0).clamp(58.0, 104.0) + 10.0 } else { 38.0 };
                self.scroll = (self.scroll - notches * step).max(0.0);
            }
            _ => {}
        }
    }

    /// Returns false if the key means nothing here.
    pub fn key(&mut self, vk: u32) -> bool {
        const ENTER: u32 = 13;
        const ESC: u32 = 27;
        if self.modal.is_some() {
            match vk { ENTER => self.act(A::Save), ESC => self.act(A::Cancel), _ => return false }
            return true;
        }
        if self.shortcuts.is_some() {
            if vk == ESC || vk == ENTER { self.act(A::Cancel) }
            return true;
        }
        let editing = self.chart.w > 0.0;
        let n = self.profile().points.len();
        match vk {
            38 if editing => self.nudge(1),
            40 if editing => self.nudge(-1),
            37 if editing => { self.typed.clear(); self.sel.0 = self.sel.0.saturating_sub(1) }
            39 if editing => { self.typed.clear(); self.sel.0 = (self.sel.0 + 1).min(n - 1) }
            9 if editing => { self.typed.clear(); self.sel.1 = (self.sel.1 + 1) % 4 }
            45 if editing => self.add_point(),
            46 if editing => self.remove_point(self.sel.0),
            8 => { self.typed.pop(); }
            ENTER | ESC => self.typed.clear(),
            _ => return false,
        }
        true
    }

    /// Digits typed into the selected cell apply as soon as they form a valid value.
    pub fn digit(&mut self, ch: char) {
        if !ch.is_ascii_digit() || self.chart.w <= 0.0 || self.modal.is_some() || self.shortcuts.is_some() { return }
        if self.typed.len() >= 3 { self.typed.clear() }
        self.typed.push(ch);
        let v: i32 = self.typed.parse().unwrap_or(0);
        let f = self.cfg.fahrenheit;
        let (i, k) = self.sel;
        match k {
            0 => {
                let t = if f { ((v - 32) as f32 * 5.0 / 9.0).round() as i32 } else { v };
                // Wait for the second digit; F values below 100 need the third only from 1xx.
                if self.typed.len() >= 2 && (T_MIN as i32..=T_MAX as i32).contains(&t) {
                    self.set_temp(i, t);
                    if !f || v >= 100 { self.typed.clear() }
                }
            }
            1 => { self.set_rank(i, v.min(9)); self.typed.clear() }
            _ => self.set_delay(i, k, if f { v * 5 / 9 } else { v }),
        }
    }
}

fn title(c: &mut Canvas, a: R, s: &str) { c.text(r(a.x + 12.0, a.y, a.w - 24.0, a.h), s, 10.5, true, DIM, Left) }
fn temp_x(g: R, t: f32) -> f32 { g.x + (t - T_MIN) / (T_MAX - T_MIN) * g.w }
fn row_y(g: R, k: i32) -> f32 { g.y + g.h - g.h * k as f32 / 9.0 }
fn mini_y(g: R, level: u8) -> f32 { g.y + g.h - g.h * rank(level) as f32 / 9.0 }
