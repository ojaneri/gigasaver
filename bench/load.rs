//! Repeatable CPU load for bench/run.ps1. Usage: load <idle|paced|full> <seconds>
//! Keeps the display on, so screen timeouts never count as savings.
//! paced: the same amount of work every 50 ms on 4 threads. full: 8 threads, as fast as possible.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[link(name = "kernel32")]
extern "system" { fn SetThreadExecutionState(flags: u32) -> u32; }

static UNITS: AtomicU64 = AtomicU64::new(0);
static LATE: AtomicU64 = AtomicU64::new(0);

fn unit(mut x: u64) -> u64 {
    for i in 0..400_000u64 { x = (x ^ (x >> 13)).wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(i); }
    x
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let secs = Duration::from_secs(a[2].parse().unwrap());
    unsafe { SetThreadExecutionState(0x8000_0000 | 0x2 | 0x1); }
    let start = Instant::now();
    let threads = match a[1].as_str() { "paced" => 4, "full" => 8, _ => 0 };
    let paced = a[1] == "paced";
    let hs: Vec<_> = (0..threads).map(|t| std::thread::spawn(move || {
        let (mut x, mut next) = (t as u64 + 1, start);
        while start.elapsed() < secs {
            for _ in 0..if paced { 24 } else { 8 } { x = std::hint::black_box(unit(x)); UNITS.fetch_add(1, Relaxed); }
            if paced {
                next += Duration::from_millis(50);
                match next.checked_duration_since(Instant::now()) { Some(d) => std::thread::sleep(d), None => { LATE.fetch_add(1, Relaxed); next = Instant::now(); } }
            }
        }
    })).collect();
    for h in hs { h.join().unwrap(); }
    if let Some(d) = secs.checked_sub(start.elapsed()) { std::thread::sleep(d); }
    println!("{},{}", UNITS.load(Relaxed), LATE.load(Relaxed));
}
