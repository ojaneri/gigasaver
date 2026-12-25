//! Interface language: Portuguese when Windows is displayed in Portuguese, English otherwise.
//! `lang=en` or `lang=pt` in GigaSaver.ini overrides the detection.
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

static PT: AtomicBool = AtomicBool::new(false);
const LANG_PORTUGUESE: u16 = 0x16;

pub fn init(forced: Option<&str>) {
    let pt = match forced {
        Some(l) if l.eq_ignore_ascii_case("pt") => true,
        Some(l) if l.eq_ignore_ascii_case("en") => false,
        _ => unsafe { GetUserDefaultUILanguage() & 0x3ff == LANG_PORTUGUESE },
    };
    PT.store(pt, Ordering::Relaxed);
}
pub fn pt() -> bool { PT.load(Ordering::Relaxed) }
pub fn t(en: &'static str, br: &'static str) -> &'static str { if pt() { br } else { en } }
/// Uses the decimal separator of the interface language.
pub fn dec(s: String) -> String { if pt() { s.replace('.', ",") } else { s } }
