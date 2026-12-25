#![windows_subsystem = "windows"]
mod eco;
mod estimate;
mod lang;
mod power;
mod ryzen;
mod state;
mod ui;

use estimate::{dur, Estimator, MIN_HOURS};
use lang::{dec, t};
use std::{mem, ptr, time::Instant};
use ui::*;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::ID2D1HwndRenderTarget;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetTickCount};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Accessibility::*;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const PERF: usize = 0;
const STD: usize = 1;
const ECO: usize = 2;
fn name(m: usize) -> &'static str {
    [t("High Performance", "Alto Desempenho"), t("Standard", "Padrão"), t("Power Saver", "Economia de Energia")][m]
}
const KEYS: [&str; 3] = ["perf", "std", "eco"];
const ECO_BRIGHTNESS: u8 = 60;

const NIN_KEYSELECT: u32 = WM_USER + 1;
const WM_TRAY: u32 = WM_APP + 1;
const WM_CMD: u32 = WM_APP + 2; // wParam: 0..2 mode, 3 open, 4 exit, 5 menu, 6 tip
const WM_FOREGROUND: u32 = WM_APP + 3;
const T_SAMPLE: usize = 1;
const T_SWEEP: usize = 2;
const T_TIP: usize = 3;
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

const MAIN: usize = 0;
const MENU: usize = 1;
const TIP: usize = 2;
const SIZES: [(f32, f32); 3] = [(780.0, 660.0), (320.0, 454.0), (300.0, 100.0)];

#[derive(Default)]
struct Win { hwnd: HWND, rt: Option<ID2D1HwndRenderTarget>, scale: f32, hot: Option<usize>, tracking: bool }

struct App {
    ctl: HWND, wins: [Win; 3], gfx: Gfx, ini: state::Ini, est: Estimator, thr: eco::Throttle,
    mode: usize, bat: power::Battery, last: Instant, saved: Instant, bright: Option<u8>, ryzen_note: &'static str,
    elevated: bool, taskbar_msg: u32, icon: HICON, menu_closed: Instant, scheme_ok: bool,
}
static mut APP: *mut App = ptr::null_mut();
/// Everything runs on the UI thread; windows re-enter the wndproc, hence the raw pointer.
fn app() -> Option<&'static mut App> { unsafe { APP.as_mut() } }
fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

impl App {
    // ---------- modes ----------
    fn leave(&mut self) {
        self.thr.release_all();
        if let Some(t) = self.ini.get("rz").map(str::to_string) { ryzen::leave(&t, self.bat.ac); self.ini.set("rz", ""); }
        let hex = |k: &str| self.ini.get(k).and_then(|v| u128::from_str_radix(v, 16).ok());
        if power::is_ours(power::active()) {
            let orig = hex("orig").filter(|o| *o != 0 && !power::is_ours(*o)).unwrap_or(power::BALANCED);
            if !power::activate(orig) { power::activate(power::BALANCED); }
        }
        if let (Some(a), Some(d)) = (hex("ov_ac"), hex("ov_dc")) { power::set_overlay(a, d); }
        if let (Some(old), Some(set)) = (self.ini.get("br_old").and_then(|v| v.parse::<u8>().ok()), self.ini.get("br_set").and_then(|v| v.parse::<u8>().ok())) {
            // If the user changed the brightness in the meantime, their choice stands.
            if power::brightness().is_some_and(|b| b.abs_diff(set) <= 2) { power::set_brightness(old); }
        }
        for k in ["br_old", "br_set", "ov_ac", "ov_dc", "held", "orig"] { self.ini.set(k, ""); }
        power::delete_copies();
        self.bright = None;
        self.ryzen_note = "";
    }
    fn apply(&mut self, m: usize) {
        self.leave();
        self.scheme_ok = true;
        if m != STD {
            let orig = power::active();
            self.ini.set("orig", format!("{orig:x}"));
            if let Some((a, d)) = power::overlay() { self.ini.set("ov_ac", format!("{a:x}")); self.ini.set("ov_dc", format!("{d:x}")); }
            let b = power::brightness();
            if m == ECO { if let Some(b) = b.filter(|b| *b > ECO_BRIGHTNESS) { self.ini.set("br_old", b); self.ini.set("br_set", ECO_BRIGHTNESS); } }
            self.ini.save(); // before changing anything: allows undoing after a crash
            self.scheme_ok = power::enter(orig, m == ECO);
            power::mode_overlay(m == ECO);
            if m == ECO {
                self.bright = match b {
                    Some(b) if b > ECO_BRIGHTNESS => power::set_brightness(ECO_BRIGHTNESS).then_some(ECO_BRIGHTNESS),
                    b => b,
                };
                self.thr.load_exceptions();
                self.thr.sweep();
                self.ini.set("held", self.thr.save());
                self.ryzen_on();
            }
        }
        self.mode = m;
        self.ini.set("mode", KEYS[m]);
        self.ini.save();
        self.est.reset();
        self.sample();
    }
    fn ryzen_on(&mut self) {
        if !self.ini.on("ryzen") { return; }
        self.ryzen_note = if !ryzen::installed() { t("RyzenAdj not installed", "RyzenAdj não instalado") }
            else if !self.elevated { t("RyzenAdj needs administrator", "RyzenAdj requer administrador") }
            else if let Some(token) = ryzen::enter() { self.ini.set("rz", token); t("RyzenAdj active", "RyzenAdj ativo") }
            else { t("RyzenAdj was refused", "RyzenAdj recusado pelo sistema") };
    }
    fn sample(&mut self) {
        let b = power::battery();
        let dt = self.last.elapsed().as_secs_f64();
        self.last = Instant::now();
        if b.ac != self.bat.ac {
            self.est.reset();
        } else if b.present && !b.ac {
            let mut li = LASTINPUTINFO { cbSize: 8, dwTime: 0 };
            let idle = unsafe { GetLastInputInfo(&mut li); GetTickCount().wrapping_sub(li.dwTime) } > 180_000;
            self.est.sample(self.mode, b.watts, dt, !idle);
        }
        let was = self.bat;
        self.bat = b;
        // Decided here because the timer may notice the change before Windows broadcasts it.
        if was.present && b.present && self.ini.on("auto") {
            let before = KEYS.iter().position(|k| Some(*k) == self.ini.get("before")).unwrap_or(STD);
            if let Some(m) = auto_mode(was.ac, b.ac, self.mode, before) {
                if !b.ac { self.ini.set("before", KEYS[self.mode]); }
                self.apply(m);
                return;
            }
        }
        // The user switched plans elsewhere: respect that and go back to Standard.
        if self.mode != STD && self.scheme_ok && !power::is_ours(power::active()) { self.apply(STD); return; }
        if self.saved.elapsed().as_secs() > 300 { self.persist(); }
        self.refresh();
    }
    fn persist(&mut self) { self.est.store(&mut self.ini); self.ini.save(); self.saved = Instant::now(); }
    fn sweep(&mut self) {
        if self.mode == ECO && self.thr.sweep() { self.ini.set("held", self.thr.save()); self.ini.save(); }
    }

    // ---------- texts ----------
    /// While the gauge settles after a mode change, the mode's own measured average is the better guess.
    fn eta(&self) -> Option<f64> {
        let known = self.est.stats[self.mode].watts().filter(|_| self.est.settling());
        let w = known.unwrap_or(self.est.watts());
        (self.bat.present && !self.bat.ac && w > 0.2).then(|| self.bat.left / w)
    }
    fn eta_of(&self, m: usize) -> String {
        if m == self.mode { if let Some(h) = self.eta() { return dur(h); } }
        match self.est.stats[m].watts() { Some(w) if self.bat.present => dur(self.bat.left / w), _ => t("not measured", "a medir").into() }
    }
    fn watts(&self) -> String {
        let w = if self.bat.ac { self.bat.watts } else { self.est.watts() };
        if w > 0.05 { dec(format!("{w:.1} W")) } else { t("measuring", "medindo").into() }
    }
    fn gain(&self) -> (String, String) {
        if self.mode == STD { return ("0%".into(), t("this mode is the baseline", "este modo é a referência do cálculo").into()); }
        if let Some(g) = self.est.gain(self.mode) {
            let p = (g * 100.0).round() as i32;
            let (s, r) = (&self.est.stats[self.mode], &self.est.stats[STD]);
            let diff = self.bat.left / s.watts().unwrap_or(1.0) - self.bat.left / r.watts().unwrap_or(1.0);
            let sign = if p > 0 { "+" } else if p < 0 { "−" } else { "" };
            return (format!("{sign}{}%", p.abs()), if lang::pt() { format!("de autonomia, {} a {} que no Padrão", dur(diff.abs()), if diff >= 0.0 { "mais" } else { "menos" }) }
                else { format!("battery life, {} {} than Standard", dur(diff.abs()), if diff >= 0.0 { "more" } else { "less" }) });
        }
        let left = |m: usize| ((MIN_HOURS - self.est.stats[m].hours).max(0.0) * 60.0).ceil() as u32;
        let need: Vec<String> = [self.mode, STD].iter().filter(|m| left(**m) > 0).map(|m| format!("{} min {} {}", left(*m), t("in", "em"), name(*m))).collect();
        (t("Calibrating", "Calibrando").into(), format!("{}: {}", t("Use on battery", "Use na bateria"), need.join(t(" and ", " e "))))
    }
    fn actions(&self) -> Vec<String> {
        let mut v: Vec<String> = match self.mode {
            PERF => vec![t("Turbo enabled", "Turbo liberado").into(), t("Wi-Fi at full performance", "Wi-Fi em desempenho máximo").into(), t("Brightness unchanged", "Brilho não é alterado").into(), t("No apps throttled", "Nenhum app contido").into()],
            STD => vec![t("Your original Windows plan", "Seu plano original do Windows").into(), t("Brightness unchanged", "Brilho não é alterado").into(), t("No apps throttled", "Nenhum app contido").into()],
            _ => vec![t("Turbo off", "Turbo desligado").into(), t("Wi-Fi at maximum saving", "Wi-Fi em economia máxima").into(),
                self.bright.map_or(t("No brightness control here", "Brilho sem controle nesta tela").into(), |b| format!("{} {b}%", t("Brightness at", "Brilho em"))),
                format!("{} {}", self.thr.count(), t("background processes throttled", "processos contidos ao fundo"))],
        };
        if !self.scheme_ok { v.drain(..2); v.insert(0, t("Could not create the power plan", "Falha ao criar o plano de energia").into()); }
        if !self.ryzen_note.is_empty() { v.push(self.ryzen_note.into()); }
        v
    }
    fn tip_lines(&self) -> (String, String, String) {
        let b = &self.bat;
        let l2 = if !b.present { t("No battery", "Sem bateria").into() }
            else if b.ac { format!("{:.0}% · {}", b.pct(), if b.charging { t("charging", "carregando") } else { t("plugged in", "na tomada") }) }
            else { match self.eta() { Some(h) => if lang::pt() { format!("{:.0}% · restam {} · {}", b.pct(), dur(h), self.watts()) } else { format!("{:.0}% · {} left · {}", b.pct(), dur(h), self.watts()) }, None => format!("{:.0}% · {}", b.pct(), t("measuring draw", "medindo consumo")) } };
        let (g, _) = self.gain();
        let l3 = if self.mode == STD { t("Baseline mode", "Modo de referência").into() } else if g == t("Calibrating", "Calibrando") { t("Gain: calibrating", "Ganho: calibrando").into() } else { format!("{g} {}", t("battery life", "de autonomia")) };
        (name(self.mode).into(), l2, l3)
    }

    // ---------- drawing ----------
    fn main_rects() -> Vec<D2D_RECT_F> {
        let w = (716.0 - 16.0) / 3.0;
        let mut v: Vec<D2D_RECT_F> = (0..3).map(|i| rect(32.0 + i as f32 * (w + 8.0), 528.0, w, 68.0)).collect();
        v.push(rect(724.0, 18.0, 40.0, 40.0));
        v
    }
    fn menu_rects() -> Vec<D2D_RECT_F> {
        let mut v = vec![];
        let mut y = 8.0;
        for i in 0..8 {
            if i == 3 || i == 6 { y += 13.0; }
            let h = if i < 3 { 50.0 } else { 46.0 };
            v.push(rect(8.0, y, 304.0, h));
            y += h + 2.0;
        }
        v
    }
    fn draw_main(&self, c: &Canvas, hot: Option<usize>) {
        let b = &self.bat;
        c.text("GigaSaver", rect(32.0, 22.0, 300.0, 32.0), 22.0, 700, TEXT, Al::L, 0.0);
        c.text(name(self.mode), rect(380.0, 22.0, 332.0, 32.0), 16.0, 400, MUTED, Al::R, 0.0);
        let r = Self::main_rects();
        if hot == Some(3) { c.fill(r[3], 4.0, CELL_HOT); }
        c.line(738.0, 32.0, 750.0, 44.0, TEXT, 1.8);
        c.line(750.0, 32.0, 738.0, 44.0, TEXT, 1.8);

        let (big, side, cap) = if !b.present { ("—".into(), String::new(), t("no battery found", "bateria não encontrada").to_string()) }
            else if b.ac { (format!("{:.0}%", b.pct()), if b.charging { t("Charging", "Carregando") } else { t("Plugged in", "Na tomada") }.into(), t("forecast resumes on battery", "previsão volta na bateria").into()) }
            else if let Some(h) = self.eta() { (dur(h), clock(h), if self.est.settling() { t("adjusting to the new draw", "ajustando ao novo consumo") } else { t("estimated end", "fim previsto") }.into()) }
            else { (format!("{:.0}%", b.pct()), t("Measuring", "Medindo").into(), t("forecast coming shortly", "previsão em instantes").into()) };
        let size = if big.chars().count() > 4 { 146.0 } else { 172.0 };
        c.text(&big, rect(26.0, 66.0, 540.0, 160.0), size, 600, ACCENT, Al::L, -5.0);
        c.text(&side, rect(500.0, 140.0, 248.0, 46.0), if side.contains(':') { 40.0 } else { 30.0 }, 600, TEXT, Al::R, 0.0);
        c.text(&cap, rect(500.0, 186.0, 248.0, 24.0), 16.0, 400, MUTED, Al::R, 0.0);

        let lit = (b.pct() / 2.5).round() as i32;
        let w = (716.0 - 39.0 * 5.0) / 40.0;
        for i in 0..40 { c.fill(rect(32.0 + i as f32 * (w + 5.0), 244.0, w, 64.0), 0.0, if i < lit { ACCENT } else { OFF }); }
        c.text(&dec(format!("{:.0}% · {:.1} {} {:.1} Wh", b.pct(), b.left, t("of", "Wh de"), b.full)), rect(32.0, 316.0, 400.0, 24.0), 16.0, 400, MUTED, Al::L, 0.0);
        c.text(&format!("{} {}", self.watts(), if b.charging { t("coming in", "entrando") } else { t("now", "agora") }), rect(448.0, 316.0, 300.0, 24.0), 16.0, 400, MUTED, Al::R, 0.0);

        let (g, gt) = self.gain();
        c.text(&g, rect(32.0, 366.0, 360.0, 62.0), if g.len() > 6 { 44.0 } else { 56.0 }, 700, TEXT, Al::L, 0.0);
        c.text(&gt, rect(32.0, 430.0, 330.0, 48.0), 16.0, 400, MUTED, Al::L, 0.0);
        for (i, a) in self.actions().iter().enumerate() { c.text(a, rect(410.0, 368.0 + i as f32 * 26.0, 338.0, 24.0), 16.0, 400, TEXT, Al::L, 0.0); }

        for i in 0..3 {
            let on = i == self.mode;
            c.fill(r[i], 3.0, if on { ACCENT } else if hot == Some(i) { CELL_HOT } else { CELL });
            c.text(name(i), r[i], 17.0, 600, if on { BG } else { TEXT }, Al::C, 0.0);
        }
        let foot = match self.est.stats[STD].watts() {
            Some(w) => format!("{} {}.", t("Draw measured on this machine. Standard baseline:", "Consumo medido nesta máquina. Referência no Padrão:"), dec(format!("{w:.1} W"))),
            None => t("Draw measured on this machine, not factory estimates.", "Consumo medido nesta máquina, sem estimativas de fábrica.").into(),
        };
        c.text(&foot, rect(32.0, 612.0, 716.0, 24.0), 14.0, 400, MUTED, Al::L, 0.0);
    }
    fn draw_menu(&self, c: &Canvas, hot: Option<usize>) {
        let r = Self::menu_rects();
        c.stroke(rect(0.5, 0.5, SIZES[MENU].0 - 1.0, SIZES[MENU].1 - 1.0), 4.0, LINE, 1.0);
        for i in [3, 6] { let y = r[i].top - 7.5; c.line(20.0, y, 300.0, y, LINE, 1.0); }
        let labels = ["", "", "", t("Auto Power Saver on battery", "Economia automática na bateria"), t("RyzenAdj in Power Saver", "RyzenAdj na Economia"), t("Start with Windows", "Iniciar com o Windows"), t("Open GigaSaver", "Abrir GigaSaver"), t("Exit", "Sair")];
        for (i, q) in r.iter().enumerate() {
            let on = i == self.mode;
            if on { c.fill(*q, 3.0, ACCENT); if hot == Some(i) { c.stroke(rect(q.left + 1.0, q.top + 1.0, 302.0, 48.0), 3.0, TEXT, 2.0); } }
            else if hot == Some(i) { c.fill(*q, 3.0, CELL_HOT); }
            let col = if on { BG } else { TEXT };
            let t = rect(q.left + 14.0, q.top, q.right - q.left - 28.0, q.bottom - q.top);
            if i < 3 {
                c.text(name(i), t, 16.0, 600, col, Al::L, 0.0);
                c.text(&self.eta_of(i), t, 16.0, 400, col, Al::R, 0.0);
            } else {
                c.text(labels[i], t, 15.0, 400, col, Al::L, 0.0);
                if (3..6).contains(&i) {
                    let v = match i { 3 => self.ini.on("auto"), 4 => self.ini.on("ryzen"), _ => autostart() };
                    let y = (q.top + q.bottom) / 2.0 - 9.0;
                    let k = rect(q.right - 32.0, y, 18.0, 18.0);
                    if v { c.fill(k, 2.0, ACCENT); c.line(k.left + 4.0, y + 9.0, k.left + 8.0, y + 13.0, BG, 2.2); c.line(k.left + 8.0, y + 13.0, k.left + 14.5, y + 5.0, BG, 2.2); }
                    else { c.stroke(rect(k.left + 0.75, y + 0.75, 16.5, 16.5), 2.0, MUTED, 1.5); }
                }
            }
        }
    }
    fn draw_tip(&self, c: &Canvas) {
        c.stroke(rect(0.5, 0.5, SIZES[TIP].0 - 1.0, SIZES[TIP].1 - 1.0), 4.0, LINE, 1.0);
        let (a, b, d) = self.tip_lines();
        c.text(&a, rect(16.0, 10.0, 270.0, 28.0), 18.0, 700, TEXT, Al::L, 0.0);
        c.text(&b, rect(16.0, 38.0, 270.0, 24.0), 15.0, 400, TEXT, Al::L, 0.0);
        c.text(&d, rect(16.0, 62.0, 270.0, 24.0), 15.0, 400, if self.mode == STD { MUTED } else { ACCENT }, Al::L, 0.0);
    }
    fn paint(&mut self, i: usize) {
        unsafe {
            let h = self.wins[i].hwnd;
            let mut rc: RECT = mem::zeroed();
            GetClientRect(h, &mut rc);
            for _ in 0..2 {
                if self.wins[i].rt.is_none() { self.wins[i].rt = self.gfx.target(h, rc.right as u32, rc.bottom as u32, self.wins[i].scale).ok(); }
                let (Some(rt), hot) = (&self.wins[i].rt, self.wins[i].hot) else { break };
                if self.gfx.frame(rt, |c| match i { MAIN => self.draw_main(c, hot), MENU => self.draw_menu(c, hot), _ => self.draw_tip(c) }) { break; }
                self.wins[i].rt = None;
            }
            ValidateRect(h, ptr::null());
        }
    }
    fn refresh(&mut self) {
        unsafe {
            for w in &self.wins { if IsWindowVisible(w.hwnd) != 0 { InvalidateRect(w.hwnd, ptr::null(), 0); } }
            let (a, b, d) = self.tip_lines();
            let old = self.icon;
            self.icon = tray_icon(self.bat.pct(), self.mode);
            let mut n = self.nid();
            n.uFlags = NIF_ICON | NIF_TIP;
            n.hIcon = self.icon;
            for (dst, src) in n.szTip.iter_mut().zip(wide(&format!("GigaSaver · {a}\n{b}\n{d}")).iter().take(127)) { *dst = *src; }
            Shell_NotifyIconW(NIM_MODIFY, &n);
            if !old.is_null() { DestroyIcon(old); }
        }
    }

    // ---------- windows ----------
    fn nid(&self) -> NOTIFYICONDATAW {
        let mut n: NOTIFYICONDATAW = unsafe { mem::zeroed() };
        n.cbSize = mem::size_of::<NOTIFYICONDATAW>() as u32;
        n.hWnd = self.ctl;
        n.uID = 1;
        n
    }
    fn add_tray(&mut self) {
        let mut n = self.nid();
        n.uFlags = NIF_MESSAGE;
        n.uCallbackMessage = WM_TRAY;
        unsafe {
            Shell_NotifyIconW(NIM_ADD, &n);
            n.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &n);
        }
        self.refresh();
    }
    fn hide(&mut self, i: usize) {
        unsafe { ShowWindow(self.wins[i].hwnd, SW_HIDE); }
        self.wins[i].rt = None;
        self.wins[i].hot = None;
        if i == TIP { unsafe { KillTimer(self.ctl, T_TIP); } }
        if i == MAIN { self.cadence(false); }
    }
    fn cadence(&self, fast: bool) { unsafe { SetCoalescableTimer(self.ctl, T_SAMPLE, if fast { 2_000 } else { 10_000 }, None, 1_000); } }
    fn show(&mut self, i: usize) {
        unsafe {
            let mut anchor: RECT = mem::zeroed();
            let id = NOTIFYICONIDENTIFIER { cbSize: mem::size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: self.ctl, uID: 1, guidItem: mem::zeroed() };
            if Shell_NotifyIconGetRect(&id, &mut anchor) != 0 {
                let mut p = POINT { x: 0, y: 0 };
                GetCursorPos(&mut p);
                anchor = RECT { left: p.x, top: p.y, right: p.x, bottom: p.y };
            }
            let mon = MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST);
            let mut mi: MONITORINFO = mem::zeroed();
            mi.cbSize = mem::size_of_val(&mi) as u32;
            GetMonitorInfoW(mon, &mut mi);
            let wa = mi.rcWork;
            let (mut dx, mut dy) = (96, 96);
            GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let (lw, lh) = SIZES[i];
            // On short screens the window shrinks to fit above the taskbar.
            let scale = (dx as f32 / 96.0).min((wa.bottom - wa.top - 16) as f32 / lh).min((wa.right - wa.left - 16) as f32 / lw);
            let (w, h) = ((lw * scale).round() as i32, (lh * scale).round() as i32);
            let h_wnd = self.wins[i].hwnd;
            let visible = IsWindowVisible(h_wnd) != 0;
            let (x, y) = if i == MAIN { ((wa.left + wa.right - w) / 2, (wa.top + wa.bottom - h) / 2) } else {
                let cy = if anchor.top > (wa.top + wa.bottom) / 2 { anchor.top.min(wa.bottom) - h - 8 } else { anchor.bottom.max(wa.top) + 8 };
                (((anchor.left + anchor.right - w) / 2).clamp(wa.left + 8, wa.right - w - 8), cy.clamp(wa.top + 8, wa.bottom - h - 8))
            };
            if !(i == MAIN && visible) {
                self.wins[i].scale = scale;
                self.wins[i].rt = None;
                SetWindowPos(h_wnd, if i == MAIN { ptr::null_mut() } else { HWND_TOPMOST }, x, y, w, h, SWP_NOACTIVATE | if i == MAIN { SWP_NOZORDER } else { 0 });
            }
            ShowWindow(h_wnd, if i == TIP { SW_SHOWNOACTIVATE } else { SW_SHOW });
            if i != TIP { SetForegroundWindow(h_wnd); SetFocus(h_wnd); }
            if i == MAIN { self.cadence(true); self.sample(); }
            InvalidateRect(h_wnd, ptr::null(), 0);
        }
    }
    fn click(&mut self, i: usize, item: usize) {
        match (i, item) {
            (_, m @ 0..=2) => { if i == MENU { self.hide(MENU); } if m != self.mode { self.apply(m); } }
            (MAIN, _) => self.hide(MAIN),
            (_, 3) => { let v = !self.ini.on("auto"); self.ini.set("auto", v as u8); self.ini.save(); if v && self.bat.present && !self.bat.ac && self.mode != ECO { self.apply(ECO); } }
            (_, 4) => self.toggle_ryzen(),
            (_, 5) => set_autostart(!autostart()),
            (_, 6) => { self.hide(MENU); self.show(MAIN); }
            _ => unsafe { DestroyWindow(self.ctl); return; },
        }
        self.refresh();
    }
    fn toggle_ryzen(&mut self) {
        let v = !self.ini.on("ryzen");
        if v && !ryzen::installed() {
            self.hide(MENU);
            message(self.ctl, t("RyzenAdj is not installed.\n\nIt relies on the WinRing0 driver, which has a known security flaw (CVE-2020-14979) and is flagged by Microsoft Defender. GigaSaver will not install it for you.\n\nTo use it anyway, put the official files in a \"ryzenadj\" folder next to GigaSaver.exe and enable this option again.", "O RyzenAdj não está instalado.\n\nEle usa o driver WinRing0, que tem uma falha de segurança conhecida (CVE-2020-14979) e é sinalizado pelo Microsoft Defender. O GigaSaver não o instala por você.\n\nSe quiser usá-lo mesmo assim, coloque os arquivos oficiais na pasta \"ryzenadj\", ao lado do GigaSaver.exe, e ative esta opção de novo."));
            return;
        }
        if v && !self.elevated { self.hide(MENU); message(self.ctl, t("RyzenAdj only works as administrator.\n\nClose GigaSaver and open it with \"Run as administrator\".", "O RyzenAdj só funciona como administrador.\n\nFeche o GigaSaver e abra-o com \"Executar como administrador\".")); return; }
        self.ini.set("ryzen", v as u8);
        if self.mode == ECO { self.apply(ECO); } else { self.ini.save(); }
    }
    fn quit(&mut self) {
        let keep = KEYS[self.mode];
        self.leave();
        self.ini.set("mode", keep);
        self.persist();
    }
}

/// Mode to enter when the charger is connected or removed, if any.
fn auto_mode(was_ac: bool, ac: bool, mode: usize, before: usize) -> Option<usize> {
    match (was_ac, ac) {
        (true, false) if mode != ECO => Some(ECO),
        (false, true) if mode == ECO && before != ECO => Some(before),
        _ => None,
    }
}

fn clock(hours: f64) -> String {
    unsafe {
        let mut st: SYSTEMTIME = mem::zeroed();
        GetLocalTime(&mut st);
        let m = st.wHour as u32 * 60 + st.wMinute as u32 + (hours.min(99.0) * 60.0).round() as u32;
        format!("{:02}:{:02}", m / 60 % 24, m % 60)
    }
}
fn message(h: HWND, s: &str) { unsafe { MessageBoxW(h, wide(s).as_ptr(), wide("GigaSaver").as_ptr(), MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND); } }

fn exe_cmd() -> String { format!("\"{}\" --hidden", std::env::current_exe().unwrap_or_default().display()) }
fn autostart() -> bool {
    unsafe {
        let mut b = [0u16; 600];
        let mut n = 1200u32;
        RegGetValueW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide("GigaSaver").as_ptr(), RRF_RT_REG_SZ, ptr::null_mut(), b.as_mut_ptr() as _, &mut n) == 0
            && String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]).eq_ignore_ascii_case(&exe_cmd())
    }
}
fn set_autostart(on: bool) {
    unsafe {
        let (k, v) = (wide(RUN_KEY), wide("GigaSaver"));
        if on { let d = wide(&exe_cmd()); RegSetKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), v.as_ptr(), REG_SZ, d.as_ptr() as _, (d.len() * 2) as u32); }
        else { RegDeleteKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), v.as_ptr()); }
    }
}

/// Icon: four charge bars on a dark tile, in the mode's colour.
fn tray_icon(pct: f64, mode: usize) -> HICON {
    unsafe {
        let s = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()).max(16);
        let mut bi: BITMAPINFO = mem::zeroed();
        bi.bmiHeader = BITMAPINFOHEADER { biSize: mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: s, biHeight: -s, biPlanes: 1, biBitCount: 32, ..mem::zeroed() };
        let mut bits: *mut core::ffi::c_void = ptr::null_mut();
        let bmp = CreateDIBSection(ptr::null_mut(), &bi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
        if bmp.is_null() || bits.is_null() { return ptr::null_mut(); }
        let px = std::slice::from_raw_parts_mut(bits as *mut u32, (s * s) as usize);
        let corner = |x: i32, y: i32| (x == 0 || x == s - 1) && (y == 0 || y == s - 1);
        for y in 0..s { for x in 0..s { px[(y * s + x) as usize] = if corner(x, y) { 0 } else { 0xff00_0000 | BG }; } }
        let lit = (pct / 25.0).ceil() as i32;
        let on = [0xff9a4d, 0xe6f6f4, ACCENT][mode];
        let (m, gap) = ((s / 8).max(2), (s / 16).max(1));
        let bw = (s - 2 * m - 3 * gap) / 4;
        let m = (s - 4 * bw - 3 * gap) / 2;
        for i in 0..4 {
            let h = (s - 2 * m) * (i + 1) / 4;
            for y in (s - m - h)..(s - m) { for x in 0..bw { px[(y * s + m + i * (bw + gap) + x) as usize] = 0xff00_0000 | if i < lit { on } else { LINE }; } }
        }
        let mask = CreateBitmap(s, s, 1, 1, ptr::null());
        let ic = CreateIconIndirect(&ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: bmp });
        DeleteObject(bmp);
        DeleteObject(mask);
        ic
    }
}

fn index(h: HWND) -> Option<usize> { app()?.wins.iter().position(|w| w.hwnd == h) }
fn items(i: usize) -> Vec<D2D_RECT_F> { match i { MAIN => App::main_rects(), MENU => App::menu_rects(), _ => vec![] } }

unsafe extern "system" fn ui_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (Some(i), Some(a)) = (index(h), app()) else { return DefWindowProcW(h, msg, wp, lp) };
    let at = |x: i32, y: i32, s: f32| { let (x, y) = (x as f32 / s, y as f32 / s); items(i).iter().position(|r| hit(r, x, y)) };
    let (x, y) = ((lp & 0xffff) as i16 as i32, (lp >> 16 & 0xffff) as i16 as i32);
    match msg {
        WM_PAINT => { a.paint(i); return 0; }
        WM_ERASEBKGND => return 1,
        WM_MOUSEMOVE => {
            let hot = at(x, y, a.wins[i].scale);
            if hot != a.wins[i].hot { a.wins[i].hot = hot; InvalidateRect(h, ptr::null(), 0); }
            if !a.wins[i].tracking { a.wins[i].tracking = true; TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 }); }
            return 0;
        }
        WM_MOUSELEAVE => { a.wins[i].tracking = false; a.wins[i].hot = None; InvalidateRect(h, ptr::null(), 0); return 0; }
        WM_LBUTTONUP => { if let Some(k) = at(x, y, a.wins[i].scale) { a.click(i, k); } return 0; }
        WM_LBUTTONDOWN if i == MAIN && at(x, y, a.wins[i].scale).is_none() && (y as f32) < 64.0 * a.wins[i].scale => {
            ReleaseCapture();
            SendMessageW(h, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
            return 0;
        }
        WM_KEYDOWN => {
            let n = items(i).len();
            match wp as u16 {
                VK_ESCAPE => a.hide(i),
                VK_DOWN | VK_RIGHT | VK_TAB if n > 0 => { let back = wp as u16 == VK_TAB && GetKeyState(VK_SHIFT as i32) < 0; a.wins[i].hot = Some(match a.wins[i].hot { None => a.mode, Some(k) => (k + if back { n - 1 } else { 1 }) % n }); InvalidateRect(h, ptr::null(), 0); }
                VK_UP | VK_LEFT if n > 0 => { a.wins[i].hot = Some(a.wins[i].hot.map_or(a.mode, |k| (k + n - 1) % n)); InvalidateRect(h, ptr::null(), 0); }
                VK_RETURN | VK_SPACE => if let Some(k) = a.wins[i].hot { a.click(i, k); },
                _ => {}
            }
            return 0;
        }
        WM_ACTIVATE if i == MENU && wp & 0xffff == 0 => { if IsWindowVisible(h) != 0 { a.menu_closed = Instant::now(); a.hide(MENU); } return 0; }
        WM_DPICHANGED if i == MAIN => {
            let r = &*(lp as *const RECT);
            let s = (wp & 0xffff) as f32 / 96.0;
            a.wins[i].scale = s;
            a.wins[i].rt = None;
            SetWindowPos(h, ptr::null_mut(), r.left, r.top, (SIZES[MAIN].0 * s) as i32, (SIZES[MAIN].1 * s) as i32, SWP_NOZORDER | SWP_NOACTIVATE);
            return 0;
        }
        WM_CLOSE => { a.hide(i); return 0; }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

unsafe extern "system" fn ctl_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(a) = app() else { return DefWindowProcW(h, msg, wp, lp) };
    match msg {
        WM_TRAY => match (lp & 0xffff) as u32 {
            NIN_SELECT | NIN_KEYSELECT | WM_CONTEXTMENU => {
                a.hide(TIP);
                // Clicking the icon while the menu is open must only close it.
                if a.menu_closed.elapsed().as_millis() > 300 { a.show(MENU); }
            }
            WM_LBUTTONDBLCLK => { a.hide(MENU); a.show(MAIN); }
            NIN_POPUPOPEN if IsWindowVisible(a.wins[MENU].hwnd) == 0 => { a.sample(); a.show(TIP); SetTimer(h, T_TIP, 15_000, None); }
            NIN_POPUPCLOSE => a.hide(TIP),
            _ => {}
        },
        WM_CMD => match wp { 0..=2 => a.click(MAIN, wp), 3 => a.show(MAIN), 4 => { DestroyWindow(h); } 5 => a.show(MENU), 6 => a.show(TIP), _ => {} },
        WM_FOREGROUND => a.sweep(),
        WM_TIMER => match wp { T_SAMPLE => a.sample(), T_SWEEP => a.sweep(), T_TIP => a.hide(TIP), _ => {} },
        WM_POWERBROADCAST => { if wp == PBT_APMPOWERSTATUSCHANGE as usize { a.sample(); } return 1; }
        WM_QUERYENDSESSION => return 1,
        WM_ENDSESSION => if wp != 0 { a.quit(); },
        WM_DESTROY => { a.quit(); Shell_NotifyIconW(NIM_DELETE, &a.nid()); PostQuitMessage(0); }
        m if m == a.taskbar_msg => a.add_tray(),
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    0
}

unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    if let Some(a) = app() { if a.mode == ECO { PostMessageW(a.ctl, WM_FOREGROUND, 0, 0); } }
}

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    let cmd = match arg.as_str() { "--perf" => Some(0usize), "--std" => Some(1), "--eco" => Some(2), "--exit" => Some(4), "--menu" => Some(5), "--tip" => Some(6), "--open" => Some(3), _ => None };
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let cls = wide("GigaSaverControl");
        CreateMutexW(ptr::null(), 0, wide("Local\\GigaSaver").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let other = FindWindowW(cls.as_ptr(), ptr::null());
            if !other.is_null() { AllowSetForegroundWindow(ASFW_ANY); PostMessageW(other, WM_CMD, cmd.unwrap_or(3), 0); }
            return;
        }
        if cmd == Some(4) { return; }
        let inst = GetModuleHandleW(ptr::null());
        let mut wc: WNDCLASSW = mem::zeroed();
        wc.hInstance = inst;
        wc.hCursor = LoadCursorW(ptr::null_mut(), IDC_ARROW);
        wc.hIcon = LoadIconW(inst, 1 as _);
        wc.lpszClassName = cls.as_ptr();
        wc.lpfnWndProc = Some(ctl_proc);
        RegisterClassW(&wc);
        let ucls = wide("GigaSaverUi");
        wc.lpszClassName = ucls.as_ptr();
        wc.lpfnWndProc = Some(ui_proc);
        RegisterClassW(&wc);
        let title = wide("GigaSaver");
        let ctl = CreateWindowExW(WS_EX_TOOLWINDOW, cls.as_ptr(), title.as_ptr(), WS_POPUP, 0, 0, 0, 0, ptr::null_mut(), ptr::null_mut(), inst, ptr::null());
        let mk = |ex| { let h = CreateWindowExW(ex, ucls.as_ptr(), title.as_ptr(), WS_POPUP, 0, 0, 10, 10, ptr::null_mut(), ptr::null_mut(), inst, ptr::null()); let r = DWMWCP_ROUNDSMALL; DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE as u32, &r as *const _ as _, 4); Win { hwnd: h, scale: 1.0, ..Default::default() } };
        let wins = [mk(WS_EX_APPWINDOW), mk(WS_EX_TOOLWINDOW | WS_EX_TOPMOST), mk(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE)];
        lang::init(None);
        let gfx = match Gfx::new() { Ok(g) => g, Err(e) => return message(ptr::null_mut(), &format!("{} {e}", t("Could not start the interface:", "Não foi possível iniciar a interface:"))) };
        let ini = state::Ini::load();
        lang::init(ini.get("lang"));
        let est = Estimator::load(&ini);
        let past = Instant::now().checked_sub(std::time::Duration::from_secs(1)).unwrap_or_else(Instant::now);
        let mut a = App { ctl, wins, gfx, est, thr: Default::default(), mode: STD, bat: power::battery(), last: Instant::now(), saved: Instant::now(), bright: None, ryzen_note: "", elevated: IsUserAnAdmin() != 0, taskbar_msg: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), icon: ptr::null_mut(), menu_closed: past, scheme_ok: true, ini };
        // If the previous session crashed, `leave` (called by `apply`) undoes what was left behind.
        if let Some(h) = a.ini.get("held").map(str::to_string) { a.thr.restore(&h); }
        let start = cmd.filter(|c| *c < 3).or_else(|| KEYS.iter().position(|k| Some(*k) == a.ini.get("mode"))).unwrap_or(STD);
        let start = if a.ini.on("auto") && a.bat.present && !a.bat.ac { ECO } else { start };
        APP = Box::into_raw(Box::new(a));
        let Some(a) = app() else { return };
        a.add_tray();
        a.apply(start);
        a.cadence(false);
        SetCoalescableTimer(ctl, T_SWEEP, 30_000, None, 5_000);
        let hook = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, ptr::null_mut(), Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT);
        match cmd { Some(5) => a.show(MENU), Some(6) => a.show(TIP), Some(3) | None if arg != "--hidden" => a.show(MAIN), _ => {} }
        let mut m: MSG = mem::zeroed();
        while GetMessageW(&mut m, ptr::null_mut(), 0, 0) > 0 { TranslateMessage(&m); DispatchMessageW(&m); }
        UnhookWinEvent(hook);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn unplugging_enters_power_saver() { assert_eq!(auto_mode(true, false, STD, STD), Some(ECO)); assert_eq!(auto_mode(true, false, ECO, STD), None); }
    #[test] fn plugging_in_goes_back() { assert_eq!(auto_mode(false, true, ECO, PERF), Some(PERF)); assert_eq!(auto_mode(false, true, STD, PERF), None); }
    #[test] fn no_change_does_nothing() { for ac in [true, false] { for m in 0..3 { assert_eq!(auto_mode(ac, ac, m, STD), None); } } }
}
