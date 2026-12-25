//! Battery life forecast. The gain compares average draws measured on this machine.
use crate::state::Ini;

pub const MIN_HOURS: f64 = 10.0 / 60.0;
const WINDOW: f64 = 3.0; // hours of history that count for each mode
const SETTLE: f64 = 120.0; // s ignored after a mode change: the gauge only updates every ~60 s
const TAU: f64 = 120.0;

#[derive(Clone, Copy, Default)]
pub struct Stat { pub hours: f64, pub wh: f64 }
impl Stat {
    pub fn watts(&self) -> Option<f64> { (self.hours >= MIN_HOURS && self.wh > 0.0).then(|| self.wh / self.hours) }
}

#[derive(Default)]
pub struct Estimator { pub stats: [Stat; 3], avg: f64, since: f64 }
impl Estimator {
    pub fn load(ini: &Ini) -> Self {
        let mut e = Self::default();
        for i in 0..3 { e.stats[i] = Stat { hours: ini.num(&format!("hours{i}")).max(0.0), wh: ini.num(&format!("wh{i}")).max(0.0) }; }
        e
    }
    pub fn store(&self, ini: &mut Ini) {
        for (i, s) in self.stats.iter().enumerate() { ini.set(&format!("hours{i}"), format!("{:.4}", s.hours)); ini.set(&format!("wh{i}"), format!("{:.4}", s.wh)); }
    }
    pub fn reset(&mut self) { self.avg = 0.0; self.since = 0.0; }
    /// `count` means the user is present, so unattended time does not skew the comparison.
    pub fn sample(&mut self, mode: usize, watts: f64, dt: f64, count: bool) {
        if watts <= 0.0 || dt <= 0.0 { return; }
        if dt > 60.0 { self.reset(); return; } // resumed from sleep
        self.since += dt;
        self.avg = if self.avg == 0.0 { watts } else { self.avg + (watts - self.avg) * dt / self.since.min(TAU).max(dt) };
        if count && self.since > SETTLE {
            let s = &mut self.stats[mode];
            let h = dt / 3600.0;
            if s.hours + h > WINDOW { let k = (WINDOW - h) / s.hours; s.hours *= k; s.wh *= k; }
            s.hours += h; s.wh += watts * h;
        }
    }
    pub fn watts(&self) -> f64 { self.avg }
    /// Right after a change the battery gauge still reflects the previous draw.
    pub fn settling(&self) -> bool { self.since < SETTLE }
    /// Fraction of extra (or lost) battery life compared with Standard.
    pub fn gain(&self, mode: usize) -> Option<f64> { Some(self.stats[1].watts()? / self.stats[mode].watts()? - 1.0) }
}

pub fn dur(hours: f64) -> String {
    let m = (hours.clamp(0.0, 99.9) * 60.0).round() as u32;
    if m < 60 { format!("{m}min") } else { format!("{}h{:02}", m / 60, m % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn feed(e: &mut Estimator, m: usize, w: f64, secs: u32) { e.reset(); for _ in 0..secs / 5 { e.sample(m, w, 5.0, true); } }
    #[test] fn gain_needs_both_modes() {
        let mut e = Estimator::default();
        feed(&mut e, 2, 4.9, 1200); assert!(e.gain(2).is_none());
        feed(&mut e, 1, 6.1, 1200); assert!((e.gain(2).unwrap() - (6.1 / 4.9 - 1.0)).abs() < 1e-6);
    }
    #[test] fn window_and_sleep() {
        let mut e = Estimator::default();
        feed(&mut e, 1, 9.0, 4 * 3600); feed(&mut e, 1, 5.0, 4 * 3600);
        assert!(e.stats[1].hours <= WINDOW + 1e-9); assert!(e.stats[1].watts().unwrap() < 6.6);
        let h = e.stats[1].hours; e.sample(1, 5.0, 7200.0, true); assert_eq!(e.stats[1].hours, h);
    }
    #[test] fn format() { assert_eq!(dur(7.18), "7h11"); assert_eq!(dur(0.75), "45min"); assert_eq!(dur(0.9999), "1h00"); }
}
