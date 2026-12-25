//! Optional RyzenAdj integration (ryzenadj\ryzenadj.exe next to the app, not distributed here).
//! Limits are lowered only after the originals could be read; otherwise they could not be restored.
use std::{os::windows::process::CommandExt, path::PathBuf, process::{Command, Stdio}, time::{Duration, Instant}};

const CAP_SUSTAINED: u32 = 8_000; // mW
const CAP_FAST: u32 = 10_000;

fn exe() -> PathBuf { crate::state::dir().join("ryzenadj").join("ryzenadj.exe") }
pub fn installed() -> bool { exe().is_file() }

fn run(args: &[String]) -> Option<(bool, String)> {
    let mut c = Command::new(exe()).args(args).current_dir(exe().parent()?).creation_flags(0x0800_0000)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let t = Instant::now();
    loop {
        match c.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if t.elapsed() < Duration::from_secs(5) => std::thread::sleep(Duration::from_millis(25)),
            _ => { let _ = c.kill(); let _ = c.wait(); return None; }
        }
    }
    let o = c.wait_with_output().ok()?;
    Some((o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned()))
}

/// Limits in mW: (sustained, fast, slow).
type Limits = (u32, u32, u32);

fn parse(table: &str) -> Option<Limits> {
    let find = |name: &str| table.lines().find_map(|l| {
        let mut c = l.split('|').map(str::trim).skip(1);
        if c.next()? != name { return None; }
        let w: f64 = c.next()?.parse().ok()?;
        (w.is_finite() && (3.0..200.0).contains(&w)).then_some((w * 1000.0).round() as u32)
    });
    Some((find("STAPM LIMIT")?, find("PPT LIMIT FAST")?, find("PPT LIMIT SLOW")?))
}
fn read() -> Option<Limits> { parse(&run(&["-i".into()])?.1) }
fn write(l: Limits) -> bool {
    run(&[format!("--stapm-limit={}", l.0), format!("--fast-limit={}", l.1), format!("--slow-limit={}", l.2)]).is_some_and(|r| r.0)
}
/// Applies the saving and returns what `leave` needs to undo it.
/// Power is capped only when the original limits could be read. On chips without that support
/// (such as Mendocino, Ryzen 5 7520U) we use --power-saving, which has a known inverse.
pub fn enter() -> Option<String> {
    if let Some(l) = read() {
        if write(capped(l)) { return Some(format!("{},{},{}", l.0, l.1, l.2)); }
        write(l);
        return None;
    }
    run(&["--power-saving".into()])?.0.then(|| "s".to_string())
}
/// On battery the firmware already uses power-saving, so we return to maximum only on AC.
pub fn leave(token: &str, ac: bool) {
    let v: Vec<u32> = token.split(',').filter_map(|x| x.parse().ok()).collect();
    if let [a, b, c] = v[..] { write((a, b, c)); } else if token == "s" && ac { run(&["--max-performance".into()]); }
}
fn capped(l: Limits) -> Limits { (l.0.min(CAP_SUSTAINED), l.1.min(CAP_FAST), l.2.min(CAP_SUSTAINED)) }

#[cfg(test)]
mod tests {
    use super::*;
    const T: &str = "PM Table Version: 1\n|        Name         |   Value   |     Parameter      |\n| STAPM LIMIT         |    15.000 | stapm-limit        |\n| PPT LIMIT FAST      |    20.000 | fast-limit         |\n| PPT LIMIT SLOW      |     7.500 | slow-limit         |\n";
    #[test] fn reads_limits() { assert_eq!(parse(T), Some((15000, 20000, 7500))); }
    #[test] fn never_raises() { assert_eq!(capped((15000, 20000, 7500)), (8000, 10000, 7500)); }
    #[test] fn refuses_unknown() { assert_eq!(parse(&T.replace("15.000", "nan")), None); assert_eq!(parse("Unable to init"), None); }
}
