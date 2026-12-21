//! Port I/O back ends: PawnIO (signed, open source, works with memory integrity) and
//! TVicPort (the legacy driver the C++ versions relied on).

use crate::config::Config;
use crate::ec::{ACPI, Ec, Fan, PortIo, Res, WINDOW};
use crate::engine::OpenError;
use crate::sys::{app_dir, wide};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::LibraryLoader::*;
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
}
impl Drop for PawnIo {
    fn drop(&mut self) { for (h, _) in &self.modules { unsafe { CloseHandle(*h) }; } }
}

struct TVicPort {
    dll: HMODULE,
    read: unsafe extern "system" fn(u16) -> u8,
    write: unsafe extern "system" fn(u16, u8),
    close: unsafe extern "system" fn(),
    locks: Locks,
}

impl TVicPort {
    fn open() -> Res<Option<TVicPort>> {
        unsafe {
            let dll = LoadLibraryExW(wide("TVicPort.dll").as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32);
            if dll.is_null() { return Ok(None) }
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
            if open() == 0 { return Err("the TVicPort driver did not start (blocked by Windows?)".into()) }
            hard(1);
            Ok(Some(TVicPort { dll, read: std::mem::transmute(read), write: std::mem::transmute(write), close: std::mem::transmute(close), locks: Locks::new() }))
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
}
impl Drop for TVicPort {
    fn drop(&mut self) { unsafe { (self.close)(); FreeLibrary(self.dll); } }
}

pub fn open(cfg: &Config) -> Result<Box<dyn Fan>, OpenError> {
    let mut why = vec![];
    if cfg.driver != "tvicport" {
        match PawnIo::open() {
            Ok(Some(p)) => return Ok(Box::new(Ec::new(Box::new(p)))),
            Ok(None) => why.push("PawnIO driver is not installed".to_string()),
            Err(e) => why.push(format!("PawnIO: {e}")),
        }
    }
    if cfg.driver != "pawnio" {
        match TVicPort::open() {
            Ok(Some(p)) => return Ok(Box::new(Ec::new(Box::new(p)))),
            Ok(None) => {}
            Err(e) => why.push(format!("TVicPort: {e}")),
        }
    }
    Err(OpenError::NoDriver(format!("No driver. {}.", why.join("; "))))
}
