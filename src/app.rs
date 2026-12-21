//! Window, tray icon, hotkeys, power events and the glue between UI and engine.

use crate::config::*;
use crate::curve::label;
use crate::ec::{Ec, Sim};
use crate::engine::{self, Handle, Host, Link, OpenError, Snapshot};
use crate::gfx::{Align, Canvas, blit, r};
use crate::sys::{self, NAME, wide};
use crate::ui::{A, Cmd, Ui};
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Diagnostics::Debug::Beep;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::System::Pipes::*;
use windows_sys::Win32::System::Power::*;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_SNAPSHOT: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
const WM_STARTUP: u32 = WM_APP + 3; // wparam: is the logon task installed?
const WM_REMOTE: u32 = WM_APP + 4; // wparam: 1 quit, 0 show
const TIMER_SAVE: usize = 1;
const WAIT: Duration = Duration::from_secs(6);

struct App {
    ui: Ui,
    engine: Handle,
    canvas: Option<Canvas>,
    tray: Option<(String, u32)>, // text and colour on display
    alarms: u32,
    fallbacks: u32,
    demo: bool,
    lid_closed: bool,
    suspended: bool,
    tracking: bool,
    hotkeys: Vec<String>, // action of each registered id, counting from 1
    pipe: Arc<Mutex<String>>,
    started: Instant,
    painted: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static EDIT: Cell<HWND> = const { Cell::new(null_mut()) };
    static EDIT_BRUSH: Cell<HBRUSH> = const { Cell::new(null_mut()) };
}
static ENGINE: OnceLock<Mutex<Handle>> = OnceLock::new();
static PENDING: AtomicBool = AtomicBool::new(false);
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

/// Access the state unless a nested message arrives while it is in use.
fn with<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

// ---- engine host ---------------------------------------------------------------------------

struct WinHost { hwnd: isize, demo: bool, known: bool }

impl Host for WinHost {
    fn open(&mut self, cfg: &Config) -> Result<Ec, OpenError> {
        if self.demo { Ok(Ec::new(Box::new(Sim::new()))) } else { crate::driver::open(cfg) }
    }
    fn recognised(&self) -> bool { self.known }
    fn changed(&self) {
        if !PENDING.swap(true, SeqCst) { unsafe { PostMessageW(self.hwnd as HWND, WM_SNAPSHOT, 0, 0) }; }
    }
    fn beep(&self, f: i32, ms: i32) { unsafe { Beep(f as u32, ms as u32) }; }
    fn time(&self) -> String { sys::local_time() }
    fn append(&self, file: &str, line: &str) {
        if self.demo { return }
        let path = sys::data_dir().join(file);
        let size = std::fs::metadata(&path).map_or(0, |m| m.len());
        if size > 5 << 20 { let _ = std::fs::rename(&path, path.with_extension("old")); }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            use std::io::Write;
            if size == 0 {
                let _ = write!(f, "{} {}\r\n", sys::local_date(), if file.ends_with("csv") { "time;s1..s12;fan1;fan2;register;max" } else { sys::VERSION });
            }
            let _ = f.write_all(line.as_bytes());
        }
    }
}

// ---- start-up ------------------------------------------------------------------------------

pub fn run(args: &[String]) {
    let started = Instant::now();
    let has = |f: &str| args.iter().any(|a| a == f);
    let demo = has("--demo");
    if !demo && sys::claim_instance(!has("--minimized")).is_none() { return }

    let file = sys::data_dir().join("config.ini");
    let cfg = if demo { Config::default() } else { std::fs::read(&file).map(|b| Config::parse(&String::from_utf8_lossy(&b))).unwrap_or_default() };
    let basic = if has("--basic") { true } else if has("--pro") { false } else { sys::basic_layout() };
    let hidden = has("--minimized") || cfg.start_minimized;
    sys::set_priority(cfg.priority);

    std::panic::set_hook(Box::new(|info| {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(sys::data_dir().join("crash.log")) {
            let _ = writeln!(f, "{} {} v{}: {info}", sys::local_date(), sys::local_time(), sys::VERSION);
        }
        // The engine thread recovers by itself; for any other thread, have it return the fan.
        if std::thread::current().name() == Some("main") && let Some(e) = ENGINE.get().and_then(|e| e.try_lock().ok()) { e.quit(WAIT); }
    }));

    unsafe {
        let hinst = GetModuleHandleW(null());
        dark_menus();
        let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()));
        let class = wide("TPFanCtrl3.Main");
        let icon = |m| LoadImageW(hinst, 1 as _, IMAGE_ICON, GetSystemMetrics(m), GetSystemMetrics(m), 0) as HICON;
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32, style: CS_DBLCLKS, lpfnWndProc: Some(wndproc), hInstance: hinst,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW), lpszClassName: class.as_ptr(), hIcon: icon(SM_CXICON), hIconSm: icon(SM_CXSMICON),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&wc);
        let (x, y, w, h) = placement(Ui::default_size(basic), GetDpiForSystem() as f32 / 96.0, null_mut());
        let hwnd = CreateWindowExW(if cfg.on_top { WS_EX_TOPMOST } else { 0 }, class.as_ptr(), wide(NAME).as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, x, y, w, h, null_mut(), null_mut(), hinst, null());
        if hwnd.is_null() { return }
        frame_style(hwnd);

        let edit = CreateWindowExW(0, wide("EDIT").as_ptr(), null(), WS_CHILD | ES_AUTOHSCROLL as u32, 0, 0, 10, 10, hwnd, null_mut(), hinst, null());
        SendMessageW(edit, EM_LIMITTEXT, 28, 0);
        EDIT.set(edit);
        EDIT_BRUSH.set(CreateSolidBrush(0x0E0D0C));

        let host = WinHost { hwnd: hwnd as isize, demo, known: demo || sys::recognised_hardware() };
        let engine = engine::spawn(cfg.clone(), host);
        let _ = ENGINE.set(Mutex::new(engine.clone()));
        let pipe = Arc::new(Mutex::new(String::new()));
        if cfg.status_pipe && !demo { serve_status(pipe.clone()) }
        let mut ui = Ui::new(cfg, basic, demo);
        if demo { ui.startup = Some(false) }
        APP.with(|a| *a.borrow_mut() = Some(App {
            ui, engine, canvas: None, tray: None, alarms: 0, fallbacks: 0, demo, lid_closed: false, suspended: false,
            tracking: false, hotkeys: vec![], pipe, started, painted: false,
        }));

        if !hidden { ShowWindow(hwnd, SW_SHOWNORMAL); UpdateWindow(hwnd); }
        // Everything below may be slow, so it comes after the first frame.
        ChangeWindowMessageFilterEx(hwnd, *TASKBAR_CREATED.get().unwrap(), MSGFLT_ALLOW, null_mut());
        update_tray(hwnd);
        register_hotkeys(hwnd);
        RegisterPowerSettingNotification(hwnd, &LID, DEVICE_NOTIFY_WINDOW_HANDLE);
        let h = hwnd as isize;
        if !demo {
            sys::listen(move |quit| { PostMessageW(h as HWND, WM_REMOTE, quit as usize, 0); });
            std::thread::spawn(move || PostMessageW(h as HWND, WM_STARTUP, sys::startup_enabled() as usize, 0));
        }

        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            // Enter and Escape belong to the dialog, not to the name field.
            if m.message == WM_KEYDOWN && m.hwnd == EDIT.get() && [VK_RETURN as usize, VK_ESCAPE as usize].contains(&m.wParam) {
                m.hwnd = hwnd;
            }
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

const LID: windows_sys::core::GUID = windows_sys::core::GUID::from_u128(0xBA3E0F4D_B817_4094_A2D1_D56379E6A0F3);

/// Window rectangle: the wanted logical size, limited to and centred on the work area.
unsafe fn placement(size: (f32, f32), scale: f32, hwnd: HWND) -> (i32, i32, i32, i32) {
    unsafe {
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY), &mut mi);
        let a = mi.rcWork;
        let w = ((size.0 * scale) as i32).min(a.right - a.left);
        let h = ((size.1 * scale) as i32).min(a.bottom - a.top);
        (a.left + (a.right - a.left - w) / 2, a.top + (a.bottom - a.top - h) / 2, w, h)
    }
}

unsafe fn frame_style(hwnd: HWND) {
    unsafe {
        // One pixel of real frame is what keeps the system drop shadow on a borderless window.
        DwmExtendFrameIntoClientArea(hwnd, &MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 0, cyBottomHeight: 1 });
        for (attr, v) in [(DWMWA_USE_IMMERSIVE_DARK_MODE, 1u32), (DWMWA_BORDER_COLOR, 0x302C2A)] {
            DwmSetWindowAttribute(hwnd, attr as u32, (&raw const v).cast(), 4);
        }
        SetWindowPos(hwnd, null_mut(), 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// uxtheme's unnamed SetPreferredAppMode; purely cosmetic, skipped when absent.
unsafe fn dark_menus() {
    unsafe {
        let ux = LoadLibraryExW(wide("uxtheme.dll").as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        // Ordinal 135 had another signature before Windows 10 1903, where 136 did not exist as an export.
        if ux.is_null() || GetProcAddress(ux, 136 as _).is_none() { return }
        if let Some(f) = GetProcAddress(ux, 135 as _) {
            let f: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            f(2);
        }
    }
}

// ---- status pipe ---------------------------------------------------------------------------

/// The C++ version's named pipe, kept so that existing plugins continue to work.
fn serve_status(text: Arc<Mutex<String>>) {
    std::thread::spawn(move || unsafe {
        let name = wide(r"\\.\pipe\TPFanControl01");
        let pipes: Vec<HANDLE> = (0..8).map(|_| CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_OUTBOUND,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS, 8, 1024, 1024, 0, null()))
            .filter(|h| *h != INVALID_HANDLE_VALUE).collect();
        if pipes.is_empty() { return }
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let msg = text.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if msg.is_empty() { continue }
            for &p in &pipes {
                ConnectNamedPipe(p, null_mut());
                match GetLastError() {
                    ERROR_PIPE_CONNECTED => {
                        let mut n = 0;
                        WriteFile(p, msg.as_ptr(), msg.len() as u32, &mut n, null_mut());
                    }
                    ERROR_NO_DATA => { DisconnectNamedPipe(p); }
                    _ => {}
                }
            }
        }
    });
}

fn status_line(cfg: &Config, s: &Snapshot) -> String {
    if !s.live() { return String::new() }
    let t = if cfg.fahrenheit { crate::ui::fahrenheit(s.max_temp) } else { s.max_temp };
    let colour = if s.mode == MODE_FIRMWARE { 10 } else { 11 + [cfg.warn1, cfg.warn2, cfg.warn3].iter().filter(|w| s.max_temp >= **w).count() };
    format!("{} {t} {} {colour} {} {} \0", s.mode, cfg.sensor_names[s.max_sensor], s.status.rpm[0].unwrap_or(0), s.status.fan_reg)
}

// ---- tray ----------------------------------------------------------------------------------

unsafe fn tray_icon(text: &str, colour: u32) -> HICON {
    unsafe {
        let n = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem());
        let mut c = Canvas::new(n, n, n as f32 / 16.0);
        c.fill(r(0.0, 0.0, 16.0, 16.0), colour);
        let ink = if colour & 0xFF00 > 0x9000 { 0xFF0C0D0E } else { 0xFFFFFFFF };
        c.text(r(-3.0, -0.5, 22.0, 16.0), text, if text.len() > 2 { 9.0 } else { 12.0 }, true, ink, Align::Center);
        c.make_opaque();
        let mask = CreateBitmap(n, n, 1, 1, vec![0u8; (n * n) as usize].as_ptr().cast());
        // A bitmap cannot be read while selected into a DC, so hand over a copy.
        let colour = CopyImage(c.bitmap(), IMAGE_BITMAP, 0, 0, LR_CREATEDIBSECTION) as HBITMAP;
        let icon = CreateIconIndirect(&ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: colour });
        DeleteObject(mask);
        DeleteObject(colour);
        icon
    }
}

/// Text for a fixed-size, NUL-terminated field. By value, as NOTIFYICONDATAW is packed on x86.
fn fixed<const N: usize>(s: &str) -> [u16; N] {
    let mut a = [0; N];
    for (d, c) in a[..N - 1].iter_mut().zip(s.encode_utf16()) { *d = c }
    a
}

unsafe fn update_tray(hwnd: HWND) {
    let Some((text, colour, tip, alarm, fresh)) = with(|a| {
        let s = a.engine.snapshot().clone();
        let c = &a.ui.cfg;
        let text = if s.live() { a.ui.temp(s.max_temp).trim_end_matches('°').to_string() } else { "–".into() };
        let colour = match s.max_temp {
            _ if !s.live() => 0xFF3A3D42,
            _ if s.critical => crate::ui::RED,
            _ if c.tray_by_fan => {
                let k = 0x20 + (s.status.rpm[0].unwrap_or(0) as u32 / 1000).min(6) * 0x1C;
                0xFF000000 | k << 16 | k << 8 | k
            }
            t if t >= c.warn3 => crate::ui::RED,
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
            Link::Ok { .. } => format!("{NAME}\n{} · level {} · {} rpm\n{mode}", a.ui.temp(s.max_temp), label(s.status.fan_reg), s.status.rpm[0].unwrap_or(0)),
            Link::NoDriver => format!("{NAME}\nNo driver"),
            Link::Failing => format!("{NAME}\nEC not responding"),
            Link::Starting => NAME.into(),
        };
        let alarm = s.alarms > a.alarms;
        a.alarms = s.alarms;
        let fresh = a.tray.replace((text.clone(), colour)).is_none_or(|t| t != (text.clone(), colour));
        (text, colour, tip, alarm.then(|| format!("{} reached. The firmware controls the fan until it cools down.", a.ui.temp(s.max_temp))), fresh)
    }) else { return };
    unsafe {
        let mut d: NOTIFYICONDATAW = std::mem::zeroed();
        d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        (d.hWnd, d.uID, d.uCallbackMessage) = (hwnd, 1, WM_TRAY);
        d.uFlags = NIF_MESSAGE | NIF_TIP;
        d.szTip = fixed(&tip);
        if fresh { d.uFlags |= NIF_ICON; d.hIcon = tray_icon(&text, colour) }
        if let Some(t) = alarm {
            d.uFlags |= NIF_INFO;
            d.dwInfoFlags = NIIF_WARNING;
            d.szInfoTitle = fixed("Critical temperature");
            d.szInfo = fixed(&t);
        }
        if Shell_NotifyIconW(NIM_MODIFY, &d) == 0 {
            if d.hIcon.is_null() { d.uFlags |= NIF_ICON; d.hIcon = tray_icon(&text, colour) }
            Shell_NotifyIconW(NIM_ADD, &d);
        }
        if !d.hIcon.is_null() { DestroyIcon(d.hIcon); }
    }
}

unsafe fn tray_menu(hwnd: HWND) {
    let Some((mode, active, names, level)) = with(|a| {
        let c = &a.ui.cfg;
        (c.mode, c.active_index(), c.profiles.iter().map(|p| p.name.clone()).collect::<Vec<_>>(), label(c.manual_level as u8))
    }) else { return };
    unsafe {
        let m = CreatePopupMenu();
        let add = |id: usize, on: bool, s: &str| AppendMenuW(m, MF_STRING | if on { MF_CHECKED } else { 0 }, id, wide(&s.replace('&', "&&")).as_ptr());
        let line = || AppendMenuW(m, MF_SEPARATOR, 0, null());
        add(1, false, "Open TPFanCtrl3");
        SetMenuDefaultItem(m, 1, 0);
        line();
        add(2, mode == MODE_FIRMWARE, "Firmware control");
        add(3, mode == MODE_MANUAL, &format!("Manual, level {level}"));
        line();
        for (i, n) in names.iter().enumerate() { add(100 + i, mode == MODE_PROFILE && i == active, n); }
        line();
        add(4, false, "Exit");
        let mut p = POINT { x: 0, y: 0 };
        GetCursorPos(&mut p);
        SetForegroundWindow(hwnd); // otherwise the menu does not close on an outside click
        let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, 0, hwnd, null()) as usize;
        DestroyMenu(m);
        match id {
            1 => show(hwnd),
            2 => act(hwnd, A::Mode(MODE_FIRMWARE)),
            3 => act(hwnd, A::Mode(MODE_MANUAL)),
            4 => quit(hwnd, true),
            100.. => { with(|a| a.ui.cfg.mode = MODE_PROFILE); act(hwnd, A::Profile(id - 100)) }
            _ => {}
        }
    }
}

// ---- actions -------------------------------------------------------------------------------

unsafe fn show(hwnd: HWND) {
    unsafe {
        ShowWindow(hwnd, if IsIconic(hwnd) != 0 { SW_RESTORE } else { SW_SHOW });
        SetForegroundWindow(hwnd);
    }
}

fn act(hwnd: HWND, a: A) {
    with(|app| app.ui.act(a));
    flush(hwnd);
}

/// Bring the registered shortcuts in line with the settings. Paused while one is being recorded.
unsafe fn register_hotkeys(hwnd: HWND) {
    with(|a| unsafe {
        for i in 0..a.hotkeys.len() { UnregisterHotKey(hwnd, i as i32 + 1); }
        a.hotkeys.clear();
        if a.ui.capturing() || !a.ui.cfg.hotkeys { return }
        let mut refused = vec![];
        for (action, h) in &a.ui.cfg.keys {
            a.hotkeys.push(action.clone());
            if RegisterHotKey(hwnd, a.hotkeys.len() as i32, h.mods as u32 | MOD_NOREPEAT, h.vk as u32) == 0 { refused.push(action.clone()) }
        }
        if !refused.is_empty() && refused != a.ui.refused {
            let list: Vec<_> = refused.iter().map(|r| sys::hotkey_text(a.ui.cfg.keys[r])).collect();
            a.engine.note(format!("In use by another program: {}", list.join(", ")));
        }
        a.ui.refused = refused;
    });
}

fn modifiers() -> u8 {
    let held = |k: u16| unsafe { GetKeyState(k as i32) } < 0;
    [(VK_MENU, 1), (VK_CONTROL, 2), (VK_SHIFT, 4), (VK_LWIN, 8), (VK_RWIN, 8)].into_iter().filter(|k| held(k.0)).fold(0, |m, k| m | k.1)
}

unsafe fn toggle_window(hwnd: HWND) {
    unsafe {
        if IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 && GetForegroundWindow() == hwnd { ShowWindow(hwnd, SW_HIDE); } else { show(hwnd) }
    }
}

fn save() {
    with(|a| {
        if a.demo { return }
        let file = sys::data_dir().join("config.ini");
        let tmp = file.with_extension("tmp");
        // Write then rename, so a crash or power loss cannot leave half a file.
        if let Err(e) = std::fs::write(&tmp, a.ui.cfg.to_text()).and_then(|_| std::fs::rename(&tmp, &file)) {
            a.engine.note(format!("Could not save settings: {e}"));
        }
    });
}

/// Pass changes on after UI input: config to the engine, commands to the window system.
fn flush(hwnd: HWND) {
    let Some(cmds) = with(|a| {
        if std::mem::take(&mut a.ui.dirty) {
            a.engine.configure(&a.ui.cfg);
            unsafe { SetTimer(hwnd, TIMER_SAVE, 400, None) };
        }
        std::mem::take(&mut a.ui.cmds)
    }) else { return };
    unsafe { InvalidateRect(hwnd, null(), 0) };
    for c in cmds { unsafe { command(hwnd, c) } }
}

unsafe fn command(hwnd: HWND, c: Cmd) {
    unsafe {
        let demo = with(|a| a.demo).unwrap_or(false);
        // Through Explorer, so that browser and folder windows do not run elevated.
        let explorer = |arg: &str| { ShellExecuteW(null_mut(), null(), wide("explorer.exe").as_ptr(), wide(arg).as_ptr(), null(), SW_SHOWNORMAL); };
        match c {
            Cmd::Minimize => { ShowWindow(hwnd, SW_MINIMIZE); }
            Cmd::Close => { PostMessageW(hwnd, WM_CLOSE, 0, 0); }
            Cmd::OnTop(on) => { SetWindowPos(hwnd, if on { HWND_TOPMOST } else { HWND_NOTOPMOST }, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
            Cmd::Hotkeys => register_hotkeys(hwnd),
            Cmd::ToggleWindow => toggle_window(hwnd),
            Cmd::Driver => explorer("https://pawnio.eu"),
            Cmd::Folder => explorer(&format!("\"{}\"", sys::data_dir().display())),
            Cmd::Startup(on) => {
                if demo { with(|a| a.ui.startup = Some(on)); return }
                with(|a| a.ui.startup = None); // shown as undecided until the task scheduler answers
                let (h, engine) = (hwnd as isize, with(|a| a.engine.clone()));
                std::thread::spawn(move || {
                    if !sys::set_startup(on, None) && let Some(e) = engine { e.note("Could not change the start-up task.".into()) }
                    PostMessageW(h as HWND, WM_STARTUP, sys::startup_enabled() as usize, 0);
                });
            }
            Cmd::Layout(basic) => {
                if !demo { sys::set_basic_layout(basic) }
                ShowWindow(hwnd, SW_SHOWNORMAL);
                let (x, y, w, h) = placement(Ui::default_size(basic), GetDpiForWindow(hwnd) as f32 / 96.0, hwnd);
                SetWindowPos(hwnd, null_mut(), x, y, w, h, SWP_NOZORDER);
            }
            Cmd::OpenEdit(text) => {
                let e = EDIT.get();
                SetWindowTextW(e, wide(&text).as_ptr());
                UpdateWindow(hwnd); // lays out the dialog, which positions the field
                ShowWindow(e, SW_SHOW);
                SetFocus(e);
                SendMessageW(e, EM_SETSEL, 0, -1);
            }
            Cmd::CloseEdit => { ShowWindow(EDIT.get(), SW_HIDE); SetFocus(hwnd); }
            Cmd::Import => import(hwnd),
        }
    }
}

unsafe fn import(hwnd: HWND) {
    let mut path = [0u16; 1024];
    let filter: Vec<u16> = "TPFanControl settings (*.ini)\0*.ini\0All files\0*.*\0\0".encode_utf16().collect();
    let picked = unsafe {
        let mut o: OPENFILENAMEW = std::mem::zeroed();
        o.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        (o.hwndOwner, o.lpstrFilter, o.lpstrFile, o.nMaxFile) = (hwnd, filter.as_ptr(), path.as_mut_ptr(), 1024);
        o.Flags = OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_HIDEREADONLY;
        GetOpenFileNameW(&mut o) != 0
    };
    if !picked { return }
    let end = path.iter().position(|c| *c == 0).unwrap_or(0);
    let file = String::from_utf16_lossy(&path[..end]);
    with(|a| match std::fs::read(&file) {
        Ok(b) => {
            let n = a.ui.cfg.import_legacy(&String::from_utf8_lossy(&b));
            a.ui.dirty = true;
            let (on_top, engine) = (a.ui.cfg.on_top, a.engine.clone());
            a.ui.cmds.extend([Cmd::OnTop(on_top), Cmd::Hotkeys]);
            engine.note(format!("Imported settings and {n} profile(s)."));
        }
        Err(e) => a.engine.note(format!("Import failed: {e}")),
    });
    flush(hwnd);
}

unsafe fn quit(hwnd: HWND, ask: bool) {
    let Some(engine) = with(|a| a.engine.clone()) else { return };
    unsafe {
        while !engine.quit(WAIT) && ask {
            let r = MessageBoxW(hwnd, wide("The fan could not be returned to firmware control.\n\nTry again? Cancel keeps the program running.").as_ptr(),
                wide(NAME).as_ptr(), MB_RETRYCANCEL | MB_ICONWARNING);
            if r != IDRETRY { engine.release("Exit cancelled"); return }
        }
        save();
        let mut d: NOTIFYICONDATAW = std::mem::zeroed();
        (d.cbSize, d.hWnd, d.uID) = (size_of::<NOTIFYICONDATAW>() as u32, hwnd, 1);
        Shell_NotifyIconW(NIM_DELETE, &d);
        DestroyWindow(hwnd);
    }
}

fn hold(closed_or_asleep: impl FnOnce(&mut App) -> &'static str) {
    if let Some((e, why)) = with(|a| { let why = closed_or_asleep(a); (a.engine.clone(), why) }) { e.hold(why, Duration::from_millis(1800)); }
}
fn release(f: impl FnOnce(&mut App) -> &'static str) {
    with(|a| { let why = f(a); if !a.lid_closed && !a.suspended { a.engine.release(why) } });
}

// ---- window procedure ----------------------------------------------------------------------

fn paint(hwnd: HWND, dc: HDC) {
    let edit = with(|a| unsafe {
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut rc);
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        if a.canvas.as_ref().is_none_or(|c| (c.w, c.h, c.scale) != (rc.right.max(1), rc.bottom.max(1), scale)) {
            a.canvas = Some(Canvas::new(rc.right, rc.bottom, scale));
        }
        let c = a.canvas.as_mut().unwrap();
        let s = a.engine.snapshot().clone();
        a.ui.draw(c, &s);
        c.make_opaque();
        blit(dc, c);
        if !std::mem::replace(&mut a.painted, true) {
            GdiFlush();
            a.engine.note(format!("Window ready in {} ms.", a.started.elapsed().as_millis()));
        }
        a.ui.modal.is_some().then(|| (a.ui.edit_rect, scale, c.font(13.0, false)))
    }).flatten();
    if let Some((q, k, font)) = edit {
        unsafe {
            SendMessageW(EDIT.get(), WM_SETFONT, font as usize, 0);
            SetWindowPos(EDIT.get(), null_mut(), (q.x * k) as i32, (q.y * k) as i32, (q.w * k) as i32, (q.h * k).ceil() as i32, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

fn point(l: LPARAM) -> (i32, i32) { (l as i16 as i32, (l >> 16) as i16 as i32) }

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let scale = || GetDpiForWindow(hwnd) as f32 / 96.0;
        let logical = |p: (i32, i32)| (p.0 as f32 / scale(), p.1 as f32 / scale());
        match msg {
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                paint(hwnd, dc);
                EndPaint(hwnd, &ps);
            }
            WM_ERASEBKGND => return 1,
            WM_SIZE => { InvalidateRect(hwnd, null(), 0); }
            WM_NCCALCSIZE if wp != 0 => {
                // No system frame. A maximised window overhangs the screen by the frame width.
                if IsZoomed(hwnd) != 0 {
                    let dpi = GetDpiForWindow(hwnd);
                    let b = GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                    let q = &mut (*(lp as *mut NCCALCSIZE_PARAMS)).rgrc[0];
                    (q.left, q.top, q.right, q.bottom) = (q.left + b, q.top + b, q.right - b, q.bottom - b);
                }
            }
            WM_NCACTIVATE => return DefWindowProcW(hwnd, msg, wp, -1), // -1: do not paint a caption
            WM_NCHITTEST => {
                let (x, y) = point(lp);
                let mut p = POINT { x, y };
                ScreenToClient(hwnd, &mut p);
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let b = (6.0 * scale()) as i32;
                if IsZoomed(hwnd) == 0 {
                    let col = if p.x < b { 0 } else if p.x >= rc.right - b { 2 } else { 1 };
                    let row = if p.y < b { 0 } else if p.y >= rc.bottom - b { 2 } else { 1 };
                    let edge = [[HTTOPLEFT, HTTOP, HTTOPRIGHT], [HTLEFT, HTCLIENT, HTRIGHT], [HTBOTTOMLEFT, HTBOTTOM, HTBOTTOMRIGHT]][row][col];
                    if edge != HTCLIENT { return edge as LRESULT }
                }
                let (lx, ly) = logical((p.x, p.y));
                let free = with(|a| matches!(a.ui.at(lx, ly), A::None | A::Cancel)).unwrap_or(false);
                return if ly < 38.0 && free { HTCAPTION } else { HTCLIENT } as LRESULT;
            }
            WM_GETMINMAXINFO => {
                let (w, h) = with(|a| Ui::min_size(a.ui.basic)).unwrap_or((400.0, 300.0));
                let mm = &mut *(lp as *mut MINMAXINFO);
                let k = scale();
                mm.ptMinTrackSize = POINT { x: ((w * k) as i32).min(GetSystemMetrics(SM_CXSCREEN)), y: ((h * k) as i32).min(GetSystemMetrics(SM_CYSCREEN)) };
            }
            WM_DPICHANGED => {
                let q = &*(lp as *const RECT);
                SetWindowPos(hwnd, null_mut(), q.left, q.top, q.right - q.left, q.bottom - q.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }

            WM_MOUSEMOVE => {
                let (x, y) = logical(point(lp));
                let track = with(|a| !std::mem::replace(&mut a.tracking, true)).unwrap_or(false);
                if track {
                    TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 });
                }
                let changed = with(|a| {
                    if a.ui.dragging() { a.ui.drag_to(x, y); return a.ui.dirty }
                    let h = a.ui.at(x, y);
                    std::mem::replace(&mut a.ui.hover, h) != h
                }).unwrap_or(false);
                if changed { flush(hwnd) }
            }
            WM_MOUSELEAVE => {
                with(|a| { a.tracking = false; a.ui.hover = A::None });
                InvalidateRect(hwnd, null(), 0);
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let (x, y) = logical(point(lp));
                if with(|a| { a.ui.press(x, y, msg == WM_LBUTTONDBLCLK); a.ui.dragging() }) == Some(true) { SetCapture(hwnd); }
                flush(hwnd);
            }
            WM_LBUTTONUP | WM_CAPTURECHANGED => {
                if with(|a| { let d = a.ui.dragging(); a.ui.release(); d }) == Some(true) {
                    if msg == WM_LBUTTONUP { ReleaseCapture(); }
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            WM_RBUTTONUP => { let (x, y) = logical(point(lp)); with(|a| a.ui.right_click(x, y)); flush(hwnd) }
            WM_MOUSEWHEEL => {
                let (x, y) = point(lp);
                let mut p = POINT { x, y };
                ScreenToClient(hwnd, &mut p);
                let (x, y) = logical((p.x, p.y));
                with(|a| a.ui.wheel(x, y, (wp >> 16) as i16 as f32 / 120.0));
                flush(hwnd);
            }
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP if with(|a| a.ui.capturing()) == Some(true) => {
                let down = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
                with(|a| a.ui.record(wp as u32, modifiers(), down));
                flush(hwnd);
            }
            // The rest of an Alt combination that was just recorded must not open the system menu.
            WM_SYSCHAR | WM_SYSKEYUP if with(|a| a.ui.shortcuts.is_some()) == Some(true) => {}
            WM_KILLFOCUS => { if with(|a| { let c = a.ui.capturing(); a.ui.stop_capture(); c }) == Some(true) { flush(hwnd) } }
            WM_KEYDOWN => { if with(|a| a.ui.key(wp as u32)) == Some(true) { flush(hwnd) } }
            WM_CHAR => { with(|a| a.ui.digit(char::from_u32(wp as u32).unwrap_or(' '))); flush(hwnd) }
            WM_HOTKEY => {
                with(|a| if let Some(action) = a.hotkeys.get(wp.wrapping_sub(1)).cloned() { a.ui.run(&action) });
                flush(hwnd);
            }

            WM_CTLCOLOREDIT => {
                SetTextColor(wp as HDC, 0xE8E6E4);
                SetBkColor(wp as HDC, 0x0E0D0C);
                return EDIT_BRUSH.get() as LRESULT;
            }
            WM_COMMAND if lp as HWND == EDIT.get() && (wp >> 16) as u32 == EN_CHANGE => {
                let mut buf = [0u16; 64];
                let n = GetWindowTextW(EDIT.get(), buf.as_mut_ptr(), 64) as usize;
                with(|a| a.ui.name_typed(String::from_utf16_lossy(&buf[..n])));
            }

            WM_TIMER if wp == TIMER_SAVE => { KillTimer(hwnd, TIMER_SAVE); save() }
            WM_SNAPSHOT => {
                PENDING.store(false, SeqCst);
                with(|a| {
                    let s = a.engine.snapshot().clone();
                    if s.fallbacks > a.fallbacks {
                        a.fallbacks = s.fallbacks;
                        a.ui.cfg.mode = MODE_PROFILE;
                        a.ui.dirty = true;
                    }
                    *a.pipe.lock().unwrap_or_else(|e| e.into_inner()) = status_line(&a.ui.cfg, &s);
                });
                update_tray(hwnd);
                if with(|a| a.ui.dirty) == Some(true) { flush(hwnd) }
                if IsWindowVisible(hwnd) != 0 { InvalidateRect(hwnd, null(), 0); }
            }
            WM_STARTUP => { with(|a| a.ui.startup = Some(wp != 0)); InvalidateRect(hwnd, null(), 0); }
            WM_REMOTE => if wp == 1 { quit(hwnd, false) } else { show(hwnd) },
            WM_TRAY => match lp as u32 {
                WM_LBUTTONUP => {
                    toggle_window(hwnd);
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => tray_menu(hwnd),
                _ => {}
            },

            WM_POWERBROADCAST => {
                match wp as u32 {
                    PBT_APMSUSPEND => hold(|a| { a.suspended = true; "Suspend" }),
                    PBT_APMRESUMEAUTOMATIC => release(|a| { a.suspended = false; "Resume" }),
                    PBT_POWERSETTINGCHANGE => {
                        let p = &*(lp as *const POWERBROADCAST_SETTING);
                        if p.PowerSetting.data1 == LID.data1 {
                            let closed = p.Data[0] == 0;
                            if closed && with(|a| a.ui.cfg.lid_firmware) == Some(true) { hold(|a| { a.lid_closed = true; "Lid closed" }) }
                            else if !closed && with(|a| a.lid_closed) == Some(true) { release(|a| { a.lid_closed = false; "Lid opened" }) }
                        }
                    }
                    _ => {}
                }
                return 1;
            }
            WM_CLOSE => {
                if with(|a| a.ui.cfg.close_to_tray).unwrap_or(false) { ShowWindow(hwnd, SW_HIDE); } else { quit(hwnd, true) }
            }
            WM_ENDSESSION => { if wp != 0 { quit(hwnd, false) } }
            WM_DESTROY => PostQuitMessage(0),
            _ if Some(&msg) == TASKBAR_CREATED.get() => { with(|a| a.tray = None); update_tray(hwnd) }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

