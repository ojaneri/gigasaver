//! Throttles background apps with EcoQoS. The focused app, its child processes and
//! processes sharing its executable are left alone.
use std::{collections::{HashMap, HashSet}, fs, mem};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const SYSTEM: &[&str] = &["explorer.exe", "dwm.exe", "csrss.exe", "winlogon.exe", "sihost.exe", "ctfmon.exe", "audiodg.exe", "taskmgr.exe", "fontdrvhost.exe", "startmenuexperiencehost.exe", "searchhost.exe", "shellexperiencehost.exe", "textinputhost.exe", "lockapp.exe", "logonui.exe", "applicationframehost.exe", "gigasaver.exe", "ryzenadj.exe"];

const EXCEPTIONS_HELP: &str = "# Apps GigaSaver must never throttle in the background.\r\n# One executable per line, for example:\r\n# obs64.exe\r\n";

#[derive(Default)]
pub struct Throttle { held: HashMap<u32, u64>, skip: HashSet<String> }

unsafe fn created(h: HANDLE) -> u64 {
    let mut t: [FILETIME; 4] = mem::zeroed();
    let [a, b, c, d] = &mut t;
    if GetProcessTimes(h, a, b, c, d) == 0 { return 0; }
    ((t[0].dwHighDateTime as u64) << 32) | t[0].dwLowDateTime as u64
}
unsafe fn set(h: HANDLE, on: bool) -> bool {
    let bit = if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 };
    let s = PROCESS_POWER_THROTTLING_STATE { Version: 1, ControlMask: bit, StateMask: bit };
    SetProcessInformation(h, ProcessPowerThrottling, &s as *const _ as _, mem::size_of_val(&s) as u32) != 0
}
/// True if the app already chose its own power policy; we do not interfere then.
unsafe fn self_managed(h: HANDLE) -> bool {
    let mut s = PROCESS_POWER_THROTTLING_STATE { Version: 1, ControlMask: 0, StateMask: 0 };
    GetProcessInformation(h, ProcessPowerThrottling, &mut s as *mut _ as _, mem::size_of_val(&s) as u32) != 0
        && s.ControlMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED != 0
}

impl Throttle {
    pub fn count(&self) -> usize { self.held.len() }
    pub fn load_exceptions(&mut self) {
        let f = crate::state::dir().join("exceptions.txt");
        if !f.exists() { let _ = fs::write(&f, EXCEPTIONS_HELP); }
        self.skip = SYSTEM.iter().map(|s| s.to_string()).chain(fs::read_to_string(f).unwrap_or_default().lines().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty() && !l.starts_with('#'))).collect();
    }
    pub fn save(&self) -> String { self.held.iter().map(|(p, t)| format!("{p}:{t}")).collect::<Vec<_>>().join(",") }
    pub fn restore(&mut self, s: &str) {
        for e in s.split(',') { if let Some((p, t)) = e.split_once(':') { if let (Ok(p), Ok(t)) = (p.parse(), t.parse()) { self.held.insert(p, t); } } }
    }
    unsafe fn free(pid: u32, t: u64) {
        let h = OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() { return; }
        if created(h) == t { set(h, false); }
        CloseHandle(h);
    }
    pub fn release_all(&mut self) { for (p, t) in self.held.drain() { unsafe { Self::free(p, t) } } }

    /// Sweeps the session's processes. Returns true if the throttled set changed.
    pub fn sweep(&mut self) -> bool {
        unsafe {
            let (mut fg, mut mine, me) = (0u32, 0u32, GetCurrentProcessId());
            GetWindowThreadProcessId(GetForegroundWindow(), &mut fg);
            ProcessIdToSessionId(me, &mut mine);
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE { return false; }
            let mut all: Vec<(u32, u32, String)> = Vec::with_capacity(256);
            let mut e: PROCESSENTRY32W = mem::zeroed();
            e.dwSize = mem::size_of_val(&e) as u32;
            let mut ok = Process32FirstW(snap, &mut e);
            while ok != 0 {
                let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(260);
                all.push((e.th32ProcessID, e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..n]).to_lowercase()));
                ok = Process32NextW(snap, &mut e);
            }
            CloseHandle(snap);

            let shell = |n: &str| SYSTEM.contains(&n);
            let front = all.iter().find(|p| p.0 == fg).map(|p| p.2.clone()).unwrap_or_default();
            let mut live: HashSet<u32> = HashSet::from([fg]);
            // Explorer is the parent of almost everything: for it, only the process itself counts as focused.
            if !front.is_empty() && !shell(&front) {
                live.extend(all.iter().filter(|p| p.2 == front).map(|p| p.0));
                loop {
                    let before = live.len();
                    for p in &all { if p.0 != 0 && live.contains(&p.1) { live.insert(p.0); } }
                    if live.len() == before { break; }
                }
            }
            let mut changed = false;
            let pids: HashSet<u32> = all.iter().map(|p| p.0).collect();
            let gone: Vec<(u32, u64)> = self.held.iter().filter(|(p, _)| live.contains(p) || !pids.contains(p)).map(|(p, t)| (*p, *t)).collect();
            for (p, t) in gone { Self::free(p, t); self.held.remove(&p); changed = true; }
            for (pid, _, name) in &all {
                if *pid < 8 || *pid == me || live.contains(pid) || self.skip.contains(name) { continue; }
                let mut s = 0u32;
                if ProcessIdToSessionId(*pid, &mut s) == 0 || s != mine || s == 0 { continue; }
                let h = OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION, 0, *pid);
                if h.is_null() { continue; }
                let t = created(h);
                if self.held.get(pid) != Some(&t) && !self_managed(h) && set(h, true) { self.held.insert(*pid, t); changed = true; }
                CloseHandle(h);
            }
            changed
        }
    }
}
