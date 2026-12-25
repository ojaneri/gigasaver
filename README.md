<h1 align="center">GigaSaver</h1>

<p align="center">
  Power modes in your Windows 11 tray, with a battery forecast measured on your own machine.<br>
  Written in Rust. One 690 KB executable, about 2.5 MB of private memory while idle in the tray.
</p>

<p align="center">
  <a href="https://github.com/ojaneri/gigasaver/releases/latest"><b>Download</b></a> ·
  <a href="https://ojaneri.github.io/gigasaver/"><b>Website</b></a> ·
  <a href="#measured-not-promised"><b>Measurements</b></a>
</p>

<p align="center">
  <img src="docs/power-saver.png" width="720" alt="GigaSaver in Power Saver mode: 11h02 left, estimated end at 23:23, 46 percent more battery life than Standard">
</p>

<p align="center"><sub>The gain in these screenshots comes from an idle test, where it is all due to the dimmer screen. See <a href="#measured-not-promised">the measurements</a>.</sub></p>

## From the tray

| Hover | Click |
|:---:|:---:|
| <img src="docs/tray-hover.png" width="300" alt="Tray tooltip with the current mode, charge, time left and gain"> | <img src="docs/tray-menu.png" width="320" alt="Tray menu with the three modes, options, Open and Exit"> |
| Current mode, time left, draw and gain | Switch modes, set options or open the window |

## Modes

| Mode | What it does |
|---|---|
| **High Performance** | Turbo enabled, Wi‑Fi at full performance, Windows "Best performance" power mode |
| **Standard** | Your original Windows plan, untouched. This is the baseline |
| **Power Saver** | Turbo off, Wi‑Fi at maximum saving, brightness capped at 60%, screen off after 3 minutes on battery, background apps throttled with [EcoQoS](https://devblogs.microsoft.com/performance-diagnostics/introducing-ecoqos/) |

**Auto Power Saver on battery** switches to Power Saver when you unplug and goes back when you plug in.

## It cleans up after itself

GigaSaver never edits your power plan. It activates a temporary copy and deletes it when you return to Standard or exit. Brightness, power mode and app throttling are restored too. If the app is killed, the next launch undoes whatever was left behind.

If you change the brightness or the power plan yourself, your choice wins.

## Measured, not promised

The gain compares the average draw in Standard with the average draw in the current mode, read from the battery driver. Each mode needs 10 minutes of use on battery; until then GigaSaver says "Calibrating" instead of guessing.

Results on one laptop (Ryzen 5 7520U, 39.7 Wh battery, Windows 11). Battery life is relative to Standard under the same load:

| Situation | Standard | Power Saver | Battery life | Power Saver, screen not dimmed |
|---|---:|---:|---:|---:|
| Medium load, same work done | 6.65 W | 3.95 W | **+68%** | 5.45 W (+22%) |
| Full CPU load | 12.18 W | 5.44 W | **+124%**, 30% slower | not measured |
| Idle, screen on | 4.14 W | 2.53 W | **+64%** | 4.21 W (no gain) |

High Performance at full load drew 21.78 W: 19% faster than Standard, with 44% less battery life.

What this says:

- **Idle, the whole gain is the screen.** Power Saver lowers brightness from 100% to 60%. If you already keep it at 60% or below, expect no gain at idle.
- **Under load, turning turbo off does real work.** With the screen left at 100%, the same medium work took 18% less power.
- **It costs speed.** At full load Power Saver completed 30% less work per second. Medium work finished just as fast.

<details>
<summary>How it was measured</summary>

Each figure averages two or three runs of 110 seconds, taken after a 65 second wait for the battery gauge to settle. The order was reversed in every other round. The display was kept on. Medium load repeats a fixed amount of work every 50 ms on 4 threads; full load runs 8 threads flat out.

The load was exempt from background throttling, so it stands for the app you are using. EcoQoS savings on busy background apps were not measured. The draw comes from the battery gauge; the drop in stored charge, a coarser check, showed gains of 71%, 108% and 83% in the same three situations. The idle runs saw occasional input from normal use of the laptop.

Raw data is in [`bench/results.csv`](bench/results.csv). Rounds 3 and 4 are a second session that added the missing cases. To repeat it on your laptop, unplug the charger, close GigaSaver and run:

```powershell
pwsh ./bench/run.ps1
```

It takes about 55 minutes and needs Rust.

</details>

Doing very different work in each mode skews the gain shown in the app, because it compares averages.

## Install

Download the zip from the [latest release](https://github.com/ojaneri/gigasaver/releases/latest), extract it to any folder you can write to and run `GigaSaver.exe`. There is no installer. Settings live in `GigaSaver.ini` beside it.

The executable is not code signed, so Windows SmartScreen may warn you the first time. The release page lists its SHA‑256 so you can check the download.

### Build from source

You need [Rust](https://rustup.rs) with the `x86_64-pc-windows-gnu` toolchain and PowerShell 7:

```powershell
git clone https://github.com/ojaneri/gigasaver
cd gigasaver
pwsh ./build.ps1
```

Run the unit tests with `cargo test`.

## Languages

English and Brazilian Portuguese. GigaSaver follows the Windows display language; add `lang=en` or `lang=pt` to `GigaSaver.ini` to choose one.

<details>
<summary>Portuguese screenshot</summary>
<img src="docs/power-saver-pt-br.png" width="720" alt="GigaSaver window in Brazilian Portuguese">
</details>

## Command line

Flags are sent to the running instance, so they work well with shortcuts and hotkey tools.

| Flag | Action |
|---|---|
| `--eco`, `--std`, `--perf` | Switch mode |
| `--open`, `--menu`, `--tip` | Show the window, menu or tooltip |
| `--hidden` | Start in the tray only |
| `--exit` | Restore everything and quit |

To keep an app from being throttled, add its executable name to `exceptions.txt`. The list is reloaded each time you enter Power Saver.

## RyzenAdj (optional, off by default)

GigaSaver can call [RyzenAdj](https://github.com/FlyGoat/RyzenAdj) in Power Saver, but does not ship or download it.

> [!WARNING]
> On Windows, RyzenAdj loads the WinRing0 driver, which has a known vulnerability (CVE‑2020‑14979) and is [flagged by Microsoft Defender](https://support.microsoft.com/en-us/windows/security/threat-malware-protection/microsoft-defender-antivirus-alert-vulnerabledriver-winnt-winring0).

If you accept that risk, put the official files in a `ryzenadj` folder beside `GigaSaver.exe` and run GigaSaver as administrator. Power limits are lowered only if the original values can be read, so they can be restored. Other chips get `--power-saving` instead. This integration has only been tested with a stand‑in executable, not the real driver.

## Known limits

- Developed and tested on a single Windows 11 laptop.
- The automatic switch on plugging and unplugging is covered by unit tests, but has not been tested with a real charger yet.
- Brightness control covers built‑in displays only.
- Battery gauges can take a minute or two to reflect a mode change. The window says so while it settles.

## Credits

Ideas from [EnergyStar](https://github.com/imbushuo/EnergyStar), [PowerPlanSwitcher](https://github.com/SebastianBecker2/PowerPlanSwitcher) and [Battery Mode](https://github.com/tarcode-apps/BatteryMode). No code was copied from them. The Chakra Petch typeface is used under the [SIL Open Font License](assets/OFL.txt).

## License

Copyright (C) 2026 Osvaldo Janeri Filho

GigaSaver is free software: you can redistribute it and/or modify it under the terms of the [GNU General Public License](LICENSE), version 3 or, at your option, any later version. It comes with no warranty.

The bundled Chakra Petch font keeps its own license, the [SIL Open Font License](assets/OFL.txt).
