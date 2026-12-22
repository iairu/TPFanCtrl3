//! Port I/O back ends: TVicPort, which the C++ versions used too, and PawnIO. TVicPort comes first because it reaches
//! the vendor's own EC ports. PawnIO's signed module only has the ACPI ports, which Windows uses at the same time.

use crate::config::Config;
use crate::ec::{ACPI, Ec, Fan, PortIo, Res, WINDOW};
use crate::engine::OpenError;
use crate::sys::{app_dir, wide};
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::System::SystemInformation::{GetSystemDirectoryW, GetSystemWindowsDirectoryW};
use windows_sys::Win32::System::Threading::*;

/// Mutexes other EC tools honour: the first by the C++ versions, the second by most hardware monitors.
struct Locks(Vec<HANDLE>);

impl Locks {
    fn new() -> Locks {
        Locks(["Access_Thinkpad_EC", "Global\\Access_EC"].iter().filter_map(|n| unsafe {
            let n = wide(n);
            let mut h = CreateMutexW(null(), 0, n.as_ptr());
            if h.is_null() { h = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE, 0, n.as_ptr()) }
            (!h.is_null()).then_some(h)
        }).collect())
    }
    fn lock(&self) -> bool {
        for (i, &h) in self.0.iter().enumerate() {
            let r = unsafe { WaitForSingleObject(h, 2000) };
            if r != WAIT_OBJECT_0 && r != WAIT_ABANDONED {
                for &h in &self.0[..i] { unsafe { ReleaseMutex(h) }; }
                return false;
            }
        }
        true
    }
    fn unlock(&self) { for &h in self.0.iter().rev() { unsafe { ReleaseMutex(h) }; } }
}
impl Drop for Locks {
    fn drop(&mut self) { for &h in &self.0 { unsafe { CloseHandle(h) }; } }
}

struct PawnIo { modules: Vec<(HANDLE, (u16, u16))>, locks: Locks }

const fn pawn_ctl(function: u32) -> u32 { 41394 << 16 | function << 2 }

impl PawnIo {
    /// `Ok(None)`: driver absent. `Err`: driver present but unusable.
    fn open() -> Res<Option<PawnIo>> {
        let mut p = PawnIo { modules: vec![], locks: Locks::new() };
        let mut err = String::from("its EC module file is missing");
        for (file, ports) in [("LpcThinkpadEC.bin", WINDOW), ("LpcACPIEC.bin", ACPI)] {
            let Ok(blob) = std::fs::read(app_dir().join(file)) else { continue };
            unsafe {
                let h = CreateFileW(wide(r"\\?\GLOBALROOT\Device\PawnIO").as_ptr(), GENERIC_READ | GENERIC_WRITE,
                    FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut());
                if h == INVALID_HANDLE_VALUE {
                    match GetLastError() {
                        ERROR_ACCESS_DENIED => return Err("access denied (run as administrator)".into()),
                        _ => return Ok(None),
                    }
                }
                let mut n = 0;
                if DeviceIoControl(h, pawn_ctl(0x821), blob.as_ptr().cast(), blob.len() as u32, null_mut(), 0, &mut n, null_mut()) != 0 {
                    p.modules.push((h, ports));
                } else {
                    err = format!("{file} was refused (error {})", GetLastError());
                    CloseHandle(h);
                }
            }
        }
        if p.modules.is_empty() { Err(err) } else { Ok(Some(p)) }
    }

    fn call(&self, port: u16, name: &str, args: &[u64], out: &mut [u64]) -> Res<()> {
        let Some((h, _)) = self.modules.iter().find(|(_, p)| (*p == ACPI) == (port < 0x100)) else {
            return Err(format!("port 0x{port:X} is not available"));
        };
        let mut buf = [0u64; 6]; // 32-byte name, then the arguments
        let bytes = unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), 48) };
        bytes[..name.len()].copy_from_slice(name.as_bytes());
        for (i, a) in args.iter().enumerate() { bytes[32 + i * 8..40 + i * 8].copy_from_slice(&a.to_le_bytes()) }
        let mut n = 0;
        let ok = unsafe {
            DeviceIoControl(*h, pawn_ctl(0x841), buf.as_ptr().cast(), 32 + 8 * args.len() as u32,
                out.as_mut_ptr().cast(), 8 * out.len() as u32, &mut n, null_mut())
        };
        if ok != 0 { Ok(()) } else { Err(format!("PawnIO error {}", unsafe { GetLastError() })) }
    }
}

impl PortIo for PawnIo {
    fn name(&self) -> &'static str { "PawnIO" }
    fn pairs(&self) -> Vec<(u16, u16)> { self.modules.iter().map(|m| m.1).collect() }
    fn inb(&self, port: u16) -> Res<u8> {
        let mut out = [0];
        self.call(port, "ioctl_pio_read", &[port as u64], &mut out)?;
        Ok(out[0] as u8)
    }
    fn outb(&self, port: u16, v: u8) -> Res<()> { self.call(port, "ioctl_pio_write", &[port as u64, v as u64], &mut []) }
    fn lock(&self) -> bool { self.locks.lock() }
    fn unlock(&self) { self.locks.unlock() }
    fn caution(&self, shared: bool) -> Option<&'static str> {
        shared.then_some("PawnIO shares its ports with Windows, which can disturb temperature readings. TVicPort is recommended instead.")
    }
}
impl Drop for PawnIo {
    fn drop(&mut self) { for (h, _) in &self.modules { unsafe { CloseHandle(*h) }; } }
}

/// TVicPort is installed, but its driver does not start.
pub static BLOCKED: AtomicBool = AtomicBool::new(false);

struct TVicPort {
    dll: HMODULE,
    read: unsafe extern "system" fn(u16) -> u8,
    write: unsafe extern "system" fn(u16, u8),
    close: unsafe extern "system" fn(),
    locks: Locks,
}

/// Where TVicPort.dll may be. Its installer puts it into the old 16-bit system folder, C:\Windows\System, which is not on
/// the usual search path. C:\TVicPortPersonal only gets documentation and examples; as any user may write there, loading
/// code from it with administrator rights would be unsafe.
fn dll_paths() -> Vec<PathBuf> {
    let dir = |f: unsafe extern "system" fn(*mut u16, u32) -> u32| {
        let mut b = [0u16; 260];
        let n = unsafe { f(b.as_mut_ptr(), b.len() as u32) } as usize;
        (1..b.len()).contains(&n).then(|| PathBuf::from(String::from_utf16_lossy(&b[..n])))
    };
    [Some(app_dir()), dir(GetSystemDirectoryW), dir(GetSystemWindowsDirectoryW).map(|w| w.join("System"))]
        .into_iter().flatten().map(|d| d.join("TVicPort.dll")).filter(|p| p.is_file()).collect()
}

impl TVicPort {
    /// `Ok(None)`: not installed. `Err`: installed but unusable.
    fn open() -> Res<Option<TVicPort>> {
        let mut r = Ok(None);
        for p in dll_paths() {
            r = Self::load(&p).map(Some);
            if r.is_ok() { break }
        }
        BLOCKED.store(r.is_err(), SeqCst);
        r
    }

    fn load(path: &std::path::Path) -> Res<TVicPort> {
        unsafe {
            let dll = LoadLibraryExW(wide(&path.to_string_lossy()).as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32);
            if dll.is_null() { return Err(format!("{} could not be loaded (error {})", path.display(), GetLastError())) }
            // From here on every failure has to let go of the library, as this is tried again every few seconds.
            Self::start(dll).inspect_err(|_| { FreeLibrary(dll); })
        }
    }

    unsafe fn start(dll: HMODULE) -> Res<TVicPort> {
        unsafe {
            let find = |name: &str, stack: u32| -> *const c_void {
                let get = |s: String| GetProcAddress(dll, s.as_ptr()).map_or(null(), |f| f as *const c_void);
                let plain = get(format!("{name}\0"));
                if plain.is_null() { get(format!("_{name}@{stack}\0")) } else { plain }
            };
            let (open, close) = (find("OpenTVicPort", 0), find("CloseTVicPort", 0));
            let (hard, read, write) = (find("SetHardAccess", 4), find("ReadPort", 4), find("WritePort", 8));
            if [open, close, hard, read, write].contains(&null()) { return Err("unexpected TVicPort.dll".into()) }
            let open: unsafe extern "system" fn() -> i32 = std::mem::transmute(open);
            let hard: unsafe extern "system" fn(i32) = std::mem::transmute(hard);
            if open() == 0 { return Err("it is installed, but Windows did not start its driver".into()) }
            hard(1);
            Ok(TVicPort { dll, read: std::mem::transmute(read), write: std::mem::transmute(write), close: std::mem::transmute(close), locks: Locks::new() })
        }
    }
}

impl PortIo for TVicPort {
    fn name(&self) -> &'static str { "TVicPort" }
    fn pairs(&self) -> Vec<(u16, u16)> { vec![WINDOW, ACPI] }
    fn inb(&self, port: u16) -> Res<u8> { Ok(unsafe { (self.read)(port) }) }
    fn outb(&self, port: u16, v: u8) -> Res<()> { unsafe { (self.write)(port, v) }; Ok(()) }
    fn lock(&self) -> bool { self.locks.lock() }
    fn unlock(&self) { self.locks.unlock() }
    fn caution(&self, shared: bool) -> Option<&'static str> {
        shared.then_some("The separate controller ports do not answer. The ones in use are shared with Windows, which can disturb temperature readings.")
    }
}
impl Drop for TVicPort {
    fn drop(&mut self) { unsafe { (self.close)(); FreeLibrary(self.dll); } }
}

pub fn open(cfg: &Config) -> Result<Box<dyn Fan>, OpenError> {
    let mut why = vec![];
    if cfg.driver != "pawnio" {
        match TVicPort::open() {
            Ok(Some(p)) => return Ok(Box::new(Ec::new(Box::new(p)))),
            Ok(None) => why.push("TVicPort is not installed".to_string()),
            Err(e) => why.push(format!("TVicPort: {e}")),
        }
    }
    if cfg.driver != "tvicport" {
        match PawnIo::open() {
            Ok(Some(p)) => return Ok(Box::new(Ec::new(Box::new(p)))),
            Ok(None) => {}
            Err(e) => why.push(format!("PawnIO: {e}")),
        }
    }
    Err(OpenError::NoDriver(format!("No driver. {}.", why.join("; "))))
}
