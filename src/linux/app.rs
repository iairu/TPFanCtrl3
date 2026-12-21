//! Window, tray, hotkeys and the glue between UI and engine.

use super::desktop::{self, Click, Tray, TrayHandle};
use super::driver;
use super::hotkeys::{self, Global};
use crate::common::{self, Face, WAIT, alarm_text};
use crate::config::*;
use crate::curve::label;
use crate::ec::{Ec, Fan, Sim};
use crate::engine::{self, Handle, Host, OpenError};
use crate::gfx::Canvas;
use crate::keys::{ALT, CTRL, SHIFT, WIN};
use crate::sys::{self, NAME};
use crate::ui::{A, Cmd, Ui};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy, OwnedDisplayHandle};
use winit::platform::wayland::ActiveEventLoopExtWayland;
use winit::window::{CursorIcon, Icon, ResizeDirection, Window, WindowId, WindowLevel};

enum Event {
    Snapshot,
    /// From another process, a signal, or the tray.
    Quit { force: bool },
    Show,
    Do(String),
    Tray(Click),
    Import(PathBuf),
}

static ENGINE: OnceLock<Mutex<Handle>> = OnceLock::new();
static PENDING: AtomicBool = AtomicBool::new(false);

struct Win {
    window: Rc<Window>,
    surface: softbuffer::Surface<OwnedDisplayHandle, Rc<Window>>,
    canvas: Option<Canvas>,
}

struct App {
    ui: Ui,
    engine: Handle,
    proxy: EventLoopProxy<Event>,
    /// Hiding means closing: Wayland windows cannot be hidden.
    win: Option<Win>,
    show: bool,
    tray: Option<TrayHandle>,
    tray_shown: Arc<AtomicBool>,
    on_tray: Option<Tray>,
    global: Option<Global>,
    lid_firmware: Arc<AtomicBool>,
    alarms: u32,
    fallbacks: u32,
    demo: bool,
    mouse: (f32, f32),
    mods: u8,
    click: Option<(Instant, (f32, f32))>,
    save_at: Option<Instant>,
    started: Instant,
    /// When the window last lost the focus.
    blurred: Instant,
    ready: bool,
}

// ---- engine host ---------------------------------------------------------------------------

struct LinuxHost { proxy: EventLoopProxy<Event>, demo: bool }

impl Host for LinuxHost {
    fn open(&mut self, cfg: &Config) -> Result<Box<dyn Fan>, OpenError> {
        if self.demo { Ok(Box::new(Ec::new(Box::new(Sim::new())))) } else { driver::open(cfg) }
    }
    /// The kernel offers its fan interface only on hardware that it knows.
    fn recognised(&self) -> bool { true }
    fn changed(&self) { if !PENDING.swap(true, SeqCst) { let _ = self.proxy.send_event(Event::Snapshot); } }
    fn beep(&self, _: i32, _: i32) {}
    fn time(&self) -> String { sys::local_time() }
    fn append(&self, file: &str, line: &str) { if !self.demo { common::append(file, &line.replace('\r', "")) } }
}

// ---- start-up ------------------------------------------------------------------------------

/// Libraries that most but not all desktops have come along in the AppImage. Loading them here makes them
/// available to winit, while the system's own version is preferred. This has to happen before `main`: tiny-xlib,
/// a part of softbuffer, looks for them in a constructor of its own, which comes after the numbered ones.
#[used]
#[unsafe(link_section = ".init_array.00100")]
static BUNDLED_LIBRARIES: extern "C" fn() = bundled_libraries;

extern "C" fn bundled_libraries() {
    let Some(dir) = std::env::var_os("APPDIR") else { return };
    for name in ["libX11-xcb.so.1", "libxcb-xkb.so.1", "libxkbcommon.so.0", "libxkbcommon-x11.so.0", "libXrender.so.1", "libXfixes.so.3", "libXcursor.so.1", "libXext.so.6", "libXi.so.6"] {
        let own = PathBuf::from(&dir).join("usr/lib").join(name);
        let load = |p: &str| std::ffi::CString::new(p).is_ok_and(|p| !unsafe { libc::dlopen(p.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL) }.is_null());
        if !load(name) { load(&own.to_string_lossy()); }
    }
}

pub fn run(args: &[String]) {
    let started = Instant::now();
    let has = |f: &str| args.iter().any(|a| a == f);
    let demo = has("--demo");
    let mut requests = None;
    if !demo {
        requests = sys::claim_instance(!has("--minimized"));
        if requests.is_none() { return }
    }
    let cfg = if demo { Config::default() } else { common::load() };
    let basic = if has("--basic") { true } else if has("--pro") { false } else { sys::basic_layout() };
    let hidden = has("--minimized") || cfg.start_minimized;
    common::on_panic(&ENGINE);

    // Inside an AppImage the process would be listed as "AppRun".
    unsafe { libc::prctl(libc::PR_SET_NAME, c"TPFanCtrl3".as_ptr()) };
    let events = match EventLoop::<Event>::with_user_event().build() {
        Ok(e) => e,
        Err(e) => { eprintln!("{NAME}: no display: {e}"); std::process::exit(1) }
    };
    let proxy = events.create_proxy();
    let engine = engine::spawn(cfg.clone(), LinuxHost { proxy: proxy.clone(), demo });
    let _ = ENGINE.set(Mutex::new(engine.clone()));

    let p = proxy.clone();
    if let Ok(mut signals) = signal_hook::iterator::Signals::new([libc::SIGTERM, libc::SIGINT, libc::SIGHUP]) {
        std::thread::spawn(move || for _ in signals.forever() { let _ = p.send_event(Event::Quit { force: true }); });
    }
    let p = proxy.clone();
    if let Some(l) = requests {
        sys::listen(l, move |r| {
            let _ = p.send_event(match r.strip_prefix("do ") {
                Some(a) => Event::Do(a.into()),
                None if r == "quit" => Event::Quit { force: true },
                None => Event::Show,
            });
        });
    }
    let lid_firmware = Arc::new(AtomicBool::new(cfg.lid_firmware));
    if !demo { desktop::watch_power(engine.clone(), lid_firmware.clone()) }

    let mut ui = Ui::new(cfg, basic, demo);
    ui.startup = Some(!demo && sys::startup_enabled());
    let mut app = App {
        ui, engine, proxy, win: None, show: !hidden, tray: None, tray_shown: Arc::default(), on_tray: None, global: None, lid_firmware,
        alarms: 0, fallbacks: 0, demo, mouse: (-1.0, -1.0), mods: 0, click: None, save_at: None, started, blurred: started, ready: false,
    };
    if let Err(e) = events.run_app(&mut app) { eprintln!("{NAME}: {e}") }
    // Also reached when the display server goes away.
    app.engine.quit(WAIT);
    if !demo { sys::release_instance() }
}

fn window_icon() -> Option<Icon> {
    let p = tiny_skia::Pixmap::decode_png(include_bytes!("../../assets/icon.png")).ok()?;
    let rgba = p.pixels().iter().flat_map(|c| { let c = c.demultiply(); [c.red(), c.green(), c.blue(), c.alpha()] }).collect();
    Icon::from_rgba(rgba, p.width(), p.height()).ok()
}

const RESIZE: [(ResizeDirection, CursorIcon); 8] = [
    (ResizeDirection::NorthWest, CursorIcon::NwResize), (ResizeDirection::North, CursorIcon::NResize), (ResizeDirection::NorthEast, CursorIcon::NeResize),
    (ResizeDirection::West, CursorIcon::WResize), (ResizeDirection::East, CursorIcon::EResize),
    (ResizeDirection::SouthWest, CursorIcon::SwResize), (ResizeDirection::South, CursorIcon::SResize), (ResizeDirection::SouthEast, CursorIcon::SeResize),
];

impl App {
    fn open(&mut self, el: &ActiveEventLoop) {
        if let Some(w) = &self.win {
            w.window.set_minimized(false);
            w.window.focus_window();
            return;
        }
        let ((w, h), (mw, mh)) = (Ui::default_size(self.ui.basic), Ui::min_size(self.ui.basic));
        let mut attr = Window::default_attributes().with_title(NAME).with_decorations(false).with_window_icon(window_icon())
            .with_window_level(if self.ui.cfg.on_top { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal });
        let (mut size, mut min) = (LogicalSize::new(w, h), LogicalSize::new(mw, mh));
        if let Some(m) = el.primary_monitor().or_else(|| el.available_monitors().next()) {
            // Leave room for panels on small screens.
            let s = m.size().to_logical::<f32>(m.scale_factor());
            if s.width > 0.0 && s.height > 0.0 {
                size = LogicalSize::new(w.min(s.width), h.min(s.height - 64.0));
                min = LogicalSize::new(mw.min(s.width), mh.min(s.height - 64.0));
                if !el.is_wayland() {
                    let k = m.scale_factor() as f32;
                    attr = attr.with_position(winit::dpi::PhysicalPosition::new(
                        m.position().x + ((s.width - size.width) / 2.0 * k) as i32, m.position().y + ((s.height - size.height) / 2.0 * k) as i32));
                }
            }
        }
        attr = attr.with_inner_size(size).with_min_inner_size(min);
        // The name desktops use to find the matching menu entry and icon.
        attr = if el.is_wayland() { winit::platform::wayland::WindowAttributesExtWayland::with_name(attr, "tpfanctrl3", "") }
            else { winit::platform::x11::WindowAttributesExtX11::with_name(attr, "tpfanctrl3", NAME) };
        let made = el.create_window(attr).map_err(|e| e.to_string()).and_then(|w| {
            let window = Rc::new(w);
            let surface = softbuffer::Context::new(el.owned_display_handle()).and_then(|c| softbuffer::Surface::new(&c, window.clone())).map_err(|e| e.to_string())?;
            Ok(Win { window, surface, canvas: None })
        });
        match made {
            Ok(w) => { w.window.request_redraw(); self.win = Some(w) }
            Err(e) => { eprintln!("{NAME}: no window: {e}"); self.engine.note(format!("Could not open the window: {e}")) }
        }
    }

    fn hide(&mut self) {
        self.win = None;
        self.ui.stop_capture();
        self.ui.hover = A::None;
    }

    fn redraw(&self) { if let Some(w) = &self.win { w.window.request_redraw() } }

    fn paint(&mut self) {
        let Some(w) = &mut self.win else { return };
        let (size, scale) = (w.window.inner_size(), w.window.scale_factor() as f32);
        let (Some(pw), Some(ph)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return };
        if w.canvas.as_ref().is_none_or(|c| (c.w, c.h, c.scale) != (size.width as i32, size.height as i32, scale)) {
            w.canvas = Some(Canvas::new(size.width as i32, size.height as i32, scale));
        }
        let c = w.canvas.as_mut().unwrap();
        let s = self.engine.snapshot().clone();
        self.ui.draw(c, &s);
        if w.surface.resize(pw, ph).is_err() { return }
        let Ok(mut b) = w.surface.buffer_mut() else { return };
        for (d, s) in b.iter_mut().zip(c.pixels().chunks_exact(4)) { *d = u32::from_le_bytes([s[0], s[1], s[2], 0]) }
        w.window.pre_present_notify();
        let _ = b.present();
        if !std::mem::replace(&mut self.ready, true) { self.engine.note(format!("Window ready in {} ms.", self.started.elapsed().as_millis())) }
    }

    fn update_tray(&mut self) {
        let s = self.engine.snapshot().clone();
        if s.alarms > self.alarms { desktop::notify("Critical temperature", &alarm_text(&self.ui, &s), true) }
        self.alarms = s.alarms;
        let c = &self.ui.cfg;
        let proxy = Mutex::new(self.proxy.clone());
        let make = || Tray {
            face: Face::of(&self.ui, &s), mode: c.mode, level: label(c.manual_level as u8), profiles: c.profiles.iter().map(|p| p.name.clone()).collect(),
            active: c.active_index(), click: Arc::new(|_| {}), shown: self.tray_shown.clone(),
        };
        let new = make();
        if self.on_tray.as_ref().is_some_and(|o| !o.differs(&new)) { return }
        match &self.tray {
            Some(t) => {
                let n = make();
                t.update(move |t| (t.face, t.mode, t.level, t.profiles, t.active) = (n.face, n.mode, n.level, n.profiles, n.active));
            }
            None if self.on_tray.is_none() => {
                self.tray_shown.store(true, SeqCst); // until the desktop says otherwise
                self.tray = Tray { click: Arc::new(move |c| { let _ = proxy.lock().unwrap().send_event(Event::Tray(c)); }), ..make() }.start();
            }
            None => {}
        }
        self.on_tray = Some(new);
    }

    /// Paused while a shortcut is being recorded.
    fn register_hotkeys(&mut self) {
        let Some(g) = &self.global else { return };
        let on = self.ui.cfg.hotkeys && !self.ui.capturing();
        let refused = g.set(if on { &self.ui.cfg.keys } else { const { &std::collections::BTreeMap::new() } });
        if !refused.is_empty() && refused != self.ui.refused {
            let list: Vec<_> = refused.iter().map(|r| sys::hotkey_text(self.ui.cfg.keys[r])).collect();
            self.engine.note(format!("In use by another program: {}", list.join(", ")));
        }
        if !self.ui.capturing() { self.ui.refused = refused }
    }

    /// Pass changes on after input: settings to the engine, commands to the window system.
    fn flush(&mut self, el: &ActiveEventLoop) {
        if std::mem::take(&mut self.ui.dirty) {
            self.engine.configure(&self.ui.cfg);
            self.lid_firmware.store(self.ui.cfg.lid_firmware, SeqCst);
            self.save_at = Some(Instant::now() + Duration::from_millis(400));
        }
        self.redraw();
        for c in std::mem::take(&mut self.ui.cmds) { self.command(el, c) }
    }

    fn command(&mut self, el: &ActiveEventLoop, c: Cmd) {
        match c {
            Cmd::Minimize => if let Some(w) = &self.win { w.window.set_minimized(true) },
            Cmd::Close => self.close(el),
            Cmd::OnTop(on) => if let Some(w) = &self.win { w.window.set_window_level(if on { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal }) },
            Cmd::Hotkeys => self.register_hotkeys(),
            Cmd::ToggleWindow => self.toggle(el),
            Cmd::Folder => desktop::open(sys::data_dir().as_os_str()),
            Cmd::Startup(on) => {
                if !self.demo && !sys::set_startup(on) { self.engine.note("Could not change the start-up entry.".into()) }
                self.ui.startup = Some(if self.demo { on } else { sys::startup_enabled() });
            }
            Cmd::Layout(basic) => {
                if !self.demo { sys::set_basic_layout(basic) }
                // A new window gets the size, limits and position that suit the layout.
                self.win = None;
                self.open(el);
            }
            Cmd::OpenEdit(_) => self.ui.edit_all = true,
            Cmd::CloseEdit => {}
            Cmd::Driver => {
                let engine = self.engine.clone();
                std::thread::spawn(move || {
                    let (Ok(text) | Err(text)) = desktop::allow();
                    desktop::notify("Fan control", &text, false);
                    engine.note(text);
                });
            }
            Cmd::Import => {
                let (engine, proxy) = (self.engine.clone(), self.proxy.clone());
                std::thread::spawn(move || match desktop::pick_ini() {
                    Ok(Some(f)) => { let _ = proxy.send_event(Event::Import(f)); }
                    Ok(None) => {}
                    Err(e) => engine.note(format!("No file dialog available ({e}). You can drop the file on the window instead.")),
                });
            }
        }
    }

    fn toggle(&mut self, el: &ActiveEventLoop) {
        // The shortcut or the click on the tray itself may just have taken the focus away.
        let in_front = |w: &Win| w.window.has_focus() || self.blurred.elapsed() < Duration::from_millis(300);
        if self.win.as_ref().is_some_and(in_front) && self.tray_shown.load(SeqCst) { self.hide() } else { self.open(el) }
    }

    fn close(&mut self, el: &ActiveEventLoop) {
        // Without a tray there would be no way back to a hidden window.
        if self.ui.cfg.close_to_tray && self.tray_shown.load(SeqCst) { self.hide() } else { self.quit(el, false) }
    }

    fn quit(&mut self, el: &ActiveEventLoop, force: bool) {
        if !self.engine.quit(WAIT) && !force {
            let text = "The fan could not be returned to firmware control, so the program keeps running. Please try again.";
            self.engine.note(text.into());
            desktop::notify("Still running", text, true);
            self.engine.release("Exit cancelled");
            return self.open(el);
        }
        self.save();
        el.exit();
    }

    fn save(&mut self) {
        self.save_at = None;
        if !self.demo { common::save(&self.ui.cfg, &self.engine) }
    }

    /// The window edge under the pointer, as an index into `RESIZE`.
    fn edge(&self) -> Option<usize> {
        let w = &self.win.as_ref()?.window;
        if w.is_maximized() { return None }
        let (s, (x, y)) = (w.inner_size().to_logical::<f32>(w.scale_factor()), self.mouse);
        let part = |v: f32, max: f32| if v < 6.0 { 0 } else if v >= max - 6.0 { 2 } else { 1 };
        match part(y, s.height) * 3 + part(x, s.width) { 4 => None, i if i > 4 => Some(i - 1), i => Some(i) }
    }

    fn press(&mut self) {
        let (x, y) = self.mouse;
        let near = |p: (f32, f32)| (p.0 - x).abs() < 4.0 && (p.1 - y).abs() < 4.0;
        let double = self.click.is_some_and(|(t, p)| t.elapsed() < Duration::from_millis(400) && near(p));
        self.click = (!double).then(|| (Instant::now(), self.mouse));
        let Some(w) = self.win.as_ref().map(|w| w.window.clone()) else { return };
        if let Some(i) = self.edge() { let _ = w.drag_resize_window(RESIZE[i].0); return }
        if y < 38.0 && matches!(self.ui.at(x, y), A::None | A::Cancel) {
            if double { w.set_maximized(!w.is_maximized()) } else { let _ = w.drag_window(); }
            return;
        }
        self.ui.press(x, y, double);
    }
}

impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.on_tray.is_some() { return }
        sys::WAYLAND.store(el.is_wayland(), SeqCst);
        if self.show { self.open(el) }
        // Everything below may take a while, so it comes after the first frame.
        let p = self.proxy.clone();
        let _ = p.send_event(Event::Snapshot);
    }

    fn user_event(&mut self, el: &ActiveEventLoop, e: Event) {
        match e {
            Event::Snapshot => {
                PENDING.store(false, SeqCst);
                if self.show && !self.ready { self.redraw(); }
                if self.on_tray.is_none() && (self.ready || !self.show) {
                    if !el.is_wayland() {
                        let p = Mutex::new(self.proxy.clone());
                        self.global = Global::new(move |a| { let _ = p.lock().unwrap().send_event(Event::Do(a)); });
                        self.register_hotkeys();
                    }
                    if !self.demo { sys::refresh_startup() }
                }
                let fallbacks = self.engine.snapshot().fallbacks;
                if fallbacks > self.fallbacks {
                    self.fallbacks = fallbacks;
                    self.ui.cfg.mode = MODE_PROFILE;
                    self.ui.dirty = true;
                    self.flush(el);
                }
                if self.ready || !self.show { self.update_tray() }
                self.redraw();
            }
            Event::Quit { force } => self.quit(el, force),
            Event::Show => self.open(el),
            Event::Do(a) => { self.ui.run(&a); self.flush(el) }
            Event::Import(f) => { common::import(&mut self.ui, &self.engine, &f); self.flush(el) }
            Event::Tray(c) => match c {
                Click::Toggle => self.toggle(el),
                Click::Show => self.open(el),
                Click::Mode(m) => { self.ui.act(A::Mode(m)); self.flush(el) }
                Click::Profile(i) => { self.ui.cfg.mode = MODE_PROFILE; self.ui.act(A::Profile(i)); self.flush(el) }
                Click::Exit => self.quit(el, false),
            },
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, e: WindowEvent) {
        let Some(w) = self.win.as_ref().filter(|w| w.window.id() == id).map(|w| w.window.clone()) else { return };
        match e {
            WindowEvent::RedrawRequested => {
                let first = !self.ready;
                self.paint();
                if first { let _ = self.proxy.send_event(Event::Snapshot); }
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => self.redraw(),
            WindowEvent::CloseRequested => self.close(el),
            WindowEvent::DroppedFile(f) => { common::import(&mut self.ui, &self.engine, &f); self.flush(el) }
            WindowEvent::Focused(false) => {
                self.blurred = Instant::now();
                if self.ui.capturing() { self.ui.stop_capture(); self.flush(el) }
            }

            WindowEvent::CursorMoved { position, .. } => {
                let p = position.to_logical::<f32>(w.scale_factor());
                self.mouse = (p.x, p.y);
                if self.ui.dragging() {
                    self.ui.drag_to(p.x, p.y);
                    if self.ui.dirty { self.flush(el) }
                    return;
                }
                w.set_cursor(self.edge().map_or(CursorIcon::Default, |i| RESIZE[i].1));
                let h = self.ui.at(p.x, p.y);
                if std::mem::replace(&mut self.ui.hover, h) != h { self.redraw() }
            }
            WindowEvent::CursorLeft { .. } => { self.ui.hover = A::None; self.redraw() }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => { self.press(); self.flush(el) }
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => if self.ui.dragging() { self.ui.release(); self.redraw() },
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Right, .. } => { self.ui.right_click(self.mouse.0, self.mouse.1); self.flush(el) }
            WindowEvent::MouseWheel { delta, .. } => {
                let d = match delta { MouseScrollDelta::LineDelta(_, y) => y, MouseScrollDelta::PixelDelta(p) => (p.y / 40.0) as f32 };
                self.ui.wheel(self.mouse.0, self.mouse.1, d);
                self.flush(el);
            }

            WindowEvent::ModifiersChanged(m) => {
                let s = m.state();
                self.mods = [(s.alt_key(), ALT), (s.control_key(), CTRL), (s.shift_key(), SHIFT), (s.super_key(), WIN)].iter().filter(|m| m.0).map(|m| m.1).sum();
                if self.ui.capturing() { self.ui.record(0x11, self.mods, true); self.redraw() }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let (vk, down) = (hotkeys::code(&event), event.state == ElementState::Pressed);
                if self.ui.capturing() {
                    if vk != 0 && !crate::keys::is_modifier(vk) { self.ui.record(vk as u32, self.mods, down) }
                } else if !down {
                    return;
                } else if self.ui.modal.is_some() && vk == 8 {
                    self.ui.type_name(None);
                } else if !self.ui.key(vk as u32) && self.mods & (CTRL | WIN) == 0 && let Some(t) = &event.text {
                    for c in t.chars() { if self.ui.modal.is_some() { self.ui.type_name(Some(c)) } else { self.ui.digit(c) } }
                }
                self.flush(el);
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if self.save_at.is_some_and(|t| t <= Instant::now()) { self.save() }
        el.set_control_flow(self.save_at.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}
