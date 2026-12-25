//! Power plans, Windows power mode, brightness and battery readings.
//! The user's plan is never edited: we work on temporary copies of it.
use std::{mem, ptr};
use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::System::Power::*;
use windows_sys::Win32::System::IO::DeviceIoControl;

pub const BALANCED: u128 = 0x381b4222_f694_41f0_9685_ff5bb260df2e;
const ECO: u128 = 0x6a5a0001_6769_4761_5361_766572000001;
const PERF: u128 = 0x6a5a0002_6769_4761_5361_766572000002;
const OV_ECO: u128 = 0x961cc777_2547_4f9d_8174_7d86181b8a7a;
const OV_PERF: u128 = 0xded574b5_45a0_4f42_8737_46345c09c238;

const CPU: u128 = 0x54533251_82be_4824_96c1_47b60b740d00;
const BOOST: u128 = 0xbe337238_0d82_4146_a960_4f3749d470c7;
const EPP: u128 = 0x36687f9e_e3a5_4dbf_b1dc_15eb381c6863;
const CPU_MIN: u128 = 0x893dee8e_2bef_41e0_89c6_b55d0929964c;
const CORES_MIN: u128 = 0x0cc5b647_c1df_4637_891a_dec35c318583;
const WIFI: u128 = 0x19cbb8fa_5279_450e_9fac_8a3d5fedd0c1;
const WIFI_SAVE: u128 = 0x12bbebe6_58d6_4636_95bb_3217ef867c1a;
const PCIE: u128 = 0x501a4d13_42af_4429_9fd1_a8218c268e20;
const ASPM: u128 = 0xee12f906_d277_404b_b6da_e5fa1a576df5;
const USB: u128 = 0x2a737441_1930_4402_8d77_b2bebba308a3;
const USB_SUSPEND: u128 = 0x48e6b7a6_50f5_4782_a5d4_53bb8f07e226;
const VIDEO: u128 = 0x7516b95f_f776_4464_8c53_06167f40cc99;
const VIDEO_IDLE: u128 = 0x3c0bc021_c8a8_4e07_a973_6b14cbcb2b7e;

fn g(v: u128) -> GUID { GUID::from_u128(v) }
fn num(x: &GUID) -> u128 {
    ((x.data1 as u128) << 96) | ((x.data2 as u128) << 80) | ((x.data3 as u128) << 64) | u64::from_be_bytes(x.data4) as u128
}
pub fn is_ours(s: u128) -> bool { s == ECO || s == PERF }

pub fn active() -> u128 {
    unsafe {
        let mut p: *mut GUID = ptr::null_mut();
        if PowerGetActiveScheme(ptr::null_mut(), &mut p) != 0 || p.is_null() { return 0; }
        let v = num(&*p);
        LocalFree(p as _);
        v
    }
}
pub fn activate(s: u128) -> bool { unsafe { PowerSetActiveScheme(ptr::null_mut(), &g(s)) == 0 } }

/// Copies the user's plan, applies the mode's settings and activates the copy.
pub fn enter(orig: u128, eco: bool) -> bool {
    let id = if eco { ECO } else { PERF };
    let (src, dst) = (g(orig), g(id));
    unsafe {
        PowerDeleteScheme(ptr::null_mut(), &dst);
        let mut p = &dst as *const GUID as *mut GUID;
        if PowerDuplicateScheme(ptr::null_mut(), &src, &mut p) != 0 { return false; }
        let name: Vec<u16> = if eco { "GigaSaver Power Saver\0" } else { "GigaSaver Performance\0" }.encode_utf16().collect();
        PowerWriteFriendlyName(ptr::null_mut(), &dst, ptr::null(), ptr::null(), name.as_ptr() as _, (name.len() * 2) as u32);
        let set = |sub: u128, key: u128, v: u32| {
            PowerWriteACValueIndex(ptr::null_mut(), &dst, &g(sub), &g(key), v);
            PowerWriteDCValueIndex(ptr::null_mut(), &dst, &g(sub), &g(key), v);
        };
        if eco {
            for (s, k, v) in [(CPU, BOOST, 0), (CPU, EPP, 100), (CPU, CPU_MIN, 5), (CPU, CORES_MIN, 10), (WIFI, WIFI_SAVE, 3), (PCIE, ASPM, 2), (USB, USB_SUSPEND, 1)] { set(s, k, v); }
            let mut idle = 0u32;
            PowerReadDCValueIndex(ptr::null_mut(), &dst, &g(VIDEO), &g(VIDEO_IDLE), &mut idle);
            if idle == 0 || idle > 180 { PowerWriteDCValueIndex(ptr::null_mut(), &dst, &g(VIDEO), &g(VIDEO_IDLE), 180); }
        } else {
            for (s, k, v) in [(CPU, BOOST, 2), (CPU, EPP, 0), (CPU, CORES_MIN, 100), (WIFI, WIFI_SAVE, 0), (PCIE, ASPM, 0)] { set(s, k, v); }
        }
    }
    activate(id)
}

pub fn delete_copies() {
    let now = active();
    for s in [ECO, PERF] { if s != now { unsafe { PowerDeleteScheme(ptr::null_mut(), &g(s)); } } }
}

// The power mode functions only exist on Windows 11, so they are resolved at run time.
unsafe fn proc(name: &[u8]) -> Option<unsafe extern "system" fn(*mut GUID) -> u32> {
    let dll: Vec<u16> = "powrprof.dll\0".encode_utf16().collect();
    let h = LoadLibraryExW(dll.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
    if h.is_null() { return None; }
    GetProcAddress(h, name.as_ptr()).map(|f| mem::transmute(f))
}
pub fn overlay() -> Option<(u128, u128)> {
    unsafe {
        let (mut a, mut d) = (g(0), g(0));
        if proc(b"PowerGetUserConfiguredACPowerMode\0")?(&mut a) != 0 || proc(b"PowerGetUserConfiguredDCPowerMode\0")?(&mut d) != 0 { return None; }
        Some((num(&a), num(&d)))
    }
}
pub fn set_overlay(ac: u128, dc: u128) {
    unsafe {
        if let Some(f) = proc(b"PowerSetUserConfiguredACPowerMode\0") { f(&mut g(ac)); }
        if let Some(f) = proc(b"PowerSetUserConfiguredDCPowerMode\0") { f(&mut g(dc)); }
    }
}
pub fn mode_overlay(eco: bool) { let v = if eco { OV_ECO } else { OV_PERF }; set_overlay(v, v); }

const IOCTL_QUERY_BRIGHTNESS: u32 = 0x0023_0498;
const IOCTL_SET_BRIGHTNESS: u32 = 0x0023_049C;
unsafe fn lcd(code: u32, buf: &mut [u8; 3], input: bool) -> bool {
    let n: Vec<u16> = "\\\\.\\LCD\0".encode_utf16().collect();
    let h = CreateFileW(n.as_ptr(), GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, ptr::null(), OPEN_EXISTING, 0, ptr::null_mut());
    if h == INVALID_HANDLE_VALUE { return false; }
    let mut got = 0u32;
    let p = buf.as_mut_ptr() as *mut core::ffi::c_void;
    let ok = if input { DeviceIoControl(h, code, p, 3, ptr::null_mut(), 0, &mut got, ptr::null_mut()) } else { DeviceIoControl(h, code, ptr::null(), 0, p, 3, &mut got, ptr::null_mut()) };
    CloseHandle(h);
    ok != 0
}
pub fn brightness() -> Option<u8> {
    let mut b = [0u8; 3];
    if unsafe { !lcd(IOCTL_QUERY_BRIGHTNESS, &mut b, false) } { return None; }
    Some(if b[0] == 1 { b[1] } else { b[2] })
}
pub fn set_brightness(v: u8) -> bool { unsafe { lcd(IOCTL_SET_BRIGHTNESS, &mut [3, v, v], true) } }

#[derive(Clone, Copy, Default)]
pub struct Battery { pub present: bool, pub ac: bool, pub charging: bool, pub left: f64, pub full: f64, pub watts: f64 }
impl Battery {
    pub fn pct(&self) -> f64 { if self.full > 0.0 { (self.left / self.full * 100.0).clamp(0.0, 100.0) } else { 0.0 } }
}
const BATTERY_CLASS: u128 = 0x72631e54_78a4_11d0_bcf7_00aa00b7b32a;
const IOCTL_TAG: u32 = 0x0029_4040;
const IOCTL_STATUS: u32 = 0x0029_404C;

fn battery_paths() -> Vec<Vec<u16>> {
    let mut out = vec![];
    unsafe {
        let class = g(BATTERY_CLASS);
        let set = SetupDiGetClassDevsW(&class, ptr::null(), ptr::null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if set == INVALID_HANDLE_VALUE as isize { return out; }
        for i in 0..8 {
            let mut d: SP_DEVICE_INTERFACE_DATA = mem::zeroed();
            d.cbSize = mem::size_of_val(&d) as u32;
            if SetupDiEnumDeviceInterfaces(set, ptr::null(), &class, i, &mut d) == 0 { break; }
            let mut buf = [0u32; 512]; // aligned for the structure, which starts with a u32
            let p = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*p).cbSize = mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &d, p, 2048, ptr::null_mut(), ptr::null_mut()) == 0 { continue; }
            let s = std::slice::from_raw_parts((buf.as_ptr() as *const u16).add(2), 1022);
            out.push(s.iter().copied().take_while(|c| *c != 0).chain([0]).collect());
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    out
}
/// Charge (mWh) and power (mW) read from the driver. The Windows summary API repeats the same power
/// for minutes, which would ruin the comparison between modes.
fn driver_status() -> Option<(f64, f64)> {
    let (mut cap, mut rate, mut any) = (0.0, 0.0, false);
    for path in battery_paths() {
        unsafe {
            let h = CreateFileW(path.as_ptr(), GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, ptr::null(), OPEN_EXISTING, 0, ptr::null_mut());
            if h == INVALID_HANDLE_VALUE { continue; }
            let (wait, mut tag, mut n) = (0u32, 0u32, 0u32);
            if DeviceIoControl(h, IOCTL_TAG, &wait as *const _ as _, 4, &mut tag as *mut _ as _, 4, &mut n, ptr::null_mut()) != 0 && tag != 0 {
                let q = BATTERY_WAIT_STATUS { BatteryTag: tag, ..mem::zeroed() };
                let mut s: BATTERY_STATUS = mem::zeroed();
                if DeviceIoControl(h, IOCTL_STATUS, &q as *const _ as _, mem::size_of_val(&q) as u32, &mut s as *mut _ as _, mem::size_of_val(&s) as u32, &mut n, ptr::null_mut()) != 0 && s.Capacity != u32::MAX {
                    cap += s.Capacity as f64;
                    if s.Rate != i32::MIN { rate += s.Rate as f64; }
                    any = true;
                }
            }
            CloseHandle(h);
        }
    }
    any.then_some((cap, rate.abs()))
}
/// Energy in Wh and power in W. `watts` is zero while the gauge has not reported yet.
pub fn battery() -> Battery {
    unsafe {
        let mut s: SYSTEM_BATTERY_STATE = mem::zeroed();
        if CallNtPowerInformation(SystemBatteryState, ptr::null(), 0, &mut s as *mut _ as _, mem::size_of_val(&s) as u32) != 0 { return Battery::default(); }
        let (cap, rate) = driver_status().unwrap_or((s.RemainingCapacity as f64, (s.Rate as i32).unsigned_abs() as f64));
        let watts = if rate > 300_000.0 { 0.0 } else { rate / 1000.0 };
        Battery { present: s.BatteryPresent != 0, ac: s.AcOnLine != 0, charging: s.Charging != 0, left: cap / 1000.0, full: s.MaxCapacity as f64 / 1000.0, watts }
    }
}
