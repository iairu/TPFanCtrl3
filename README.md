<div align="center">

<img src="docs/logo.png" alt="TPFanCtrl3 logo: a silver fan above a red bar" width="128">

# TPFanCtrl3

**Fast, native fan control for business laptops on Windows.** The successor of TPFanCtrl2!

<img src="docs/professional.png" alt="Professional mode: fan curve, profiles, sensors, history and settings on one page" width="860">

*Professional mode: everything on one page*

<img src="docs/basic.png" alt="Basic mode: overview page with readings and profile cards" width="640">

*Basic mode: larger controls on several pages*

[![Release](https://img.shields.io/github/v/release/iairu/TPFanCtrl3?label=release&color=d92b2b)](https://github.com/iairu/TPFanCtrl3/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/iairu/TPFanCtrl3/total?color=c3c7cc)](https://github.com/iairu/TPFanCtrl3/releases)
[![License: Unlicense](https://img.shields.io/badge/license-Unlicense-c3c7cc)](LICENSE)
[![Platform: Windows 10 and 11](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-44484e)](#requirements)
[![Written in Rust](https://img.shields.io/badge/written%20in-Rust-44484e?logo=rust)](https://www.rust-lang.org)
<br>
[![Last commit](https://img.shields.io/github/last-commit/iairu/TPFanCtrl3?color=44484e)](https://github.com/iairu/TPFanCtrl3/commits)
[![Issues](https://img.shields.io/github/issues/iairu/TPFanCtrl3?color=44484e)](https://github.com/iairu/TPFanCtrl3/issues)
[![Stars](https://img.shields.io/github/stars/iairu/TPFanCtrl3?color=44484e)](https://github.com/iairu/TPFanCtrl3/stargazers)
[![Pull requests welcome](https://img.shields.io/badge/pull%20requests-welcome-c3c7cc)](#contributing)
[![Code of conduct](https://img.shields.io/badge/code%20of%20conduct-read-c3c7cc)](CODE_OF_CONDUCT.md)

[Install](#install) · [Profiles](#profiles) · [Hotkeys](#hotkeys) · [Settings](#settings-and-files) · [Troubleshooting](#troubleshooting) · [Build](#build) · [Credits](#credits)

</div>

TPFanCtrl3 is a Rust rewrite of [TPFanCtrl2](https://github.com/Shuzhengz/TPFanCtrl2). It reads the laptop's embedded
controller and drives the fan by a curve you choose.

> [!WARNING]
> A curve that is too quiet for your workload lets the machine run hot. Use this at your own risk.
> The Rust version is new and has so far been tested with a simulated controller, not across real machines:
> watch the temperatures when you first use it, and please [report](https://github.com/iairu/TPFanCtrl3/issues) how it works on your model.

## Features

- **Two layouts**: a dense single page for professionals, or a basic one with several pages. Choose in setup, switch any time.
- **Eight profiles** with icons, plus your own from templates. Edit curves by mouse, wheel or keyboard.
- **Hotkeys** for every action and every profile, all configurable.
- **Two fans and up to 12 sensors**, with history, event log and optional CSV recording.
- **Safe by default**: the fan returns to the firmware on exit, sleep, closed lid, failed readings or critical temperature.
- **Small and quick**: one executable of about 1 MB, no runtime to install, tray icon, optional launch at startup.
- **Imports** your old `TPFanControl.ini`, including its curves and hotkeys.

## Requirements

- Windows 10 or 11 and administrator rights
- A ThinkPad with the classic embedded controller layout. On anything it does not recognise, the program only monitors.
- The free, signed [PawnIO](https://pawnio.eu) driver. An existing TVicPort installation works as a fallback.

The predecessor was confirmed on P53, P1 Gen 7, P16 Gen 1 AMD, T16 Gen 1 AMD, X1 Carbon Gen 12, X230T, Z13 and Z16 Gen 1/2.
Those are the best candidates here too, but they have not been retested. The P50 and ThinkBooks are known to use different registers.

## Install

1. Install the driver from [pawnio.eu](https://pawnio.eu).
2. Download `TPFanCtrl3-<version>.zip` from the [latest release](https://github.com/iairu/TPFanCtrl3/releases/latest) and unpack it.
3. Open the `.msi` and follow the wizard: notice, target folder, layout and startup options, **Install**, **Finish**.

The installer is not code-signed, so Windows may show an "unknown publisher" warning.
Close other fan control programs first, since two of them would fight over the fan.

**Update**: run a newer installer over the old version. Your folder, options, profiles and settings are kept.

**Uninstall**: Windows *Settings → Apps*. Profiles stay in `%ProgramData%\TPFanCtrl3`; delete that folder to remove them too.

**Silent installation**, from an elevated prompt:

```bat
msiexec /i TPFanCtrl3-3.1.0.msi /qn LAYOUT=pro STARTUP=1 DESKTOPSHORTCUT=1 INSTALLDIR="C:\Tools\TPFanCtrl3"
```

| Property | Values | Default |
| --- | --- | --- |
| `LAYOUT` | `pro`, `basic` | `pro` |
| `STARTUP` | `1`, `0` | `1` |
| `DESKTOPSHORTCUT` | `1`, or leave out | none |
| `INSTALLDIR` | a folder | `Program Files (x86)\TPFanCtrl3` |

## Profiles

| Profile | Meant for |
| --- | --- |
| Balanced | Everyday default |
| Silent | Fan off until 65 °C |
| Meeting | Low, steady speed without ramping |
| Battery | Few fan starts |
| Cool Touch | A cool palm rest and underside |
| Performance | Headroom for boost clocks |
| Sustained Load | Long builds and renders |
| Full Speed | Maximum airflow |

**+ New** creates a profile from any of these, from a neutral linear curve, or from a copy of the current one.
In the chart, drag a point, double-click to add one, right-click to remove one. In the table, use the wheel, the arrow keys or type a number.
Rise and fall margins delay a level change so that the fan does not hunt around a threshold.

## Hotkeys

Hotkeys work from any program. They are off until you switch on **Global hotkeys** in the settings.
**Edit…** lists every action and profile: click a shortcut, press the new keys, done. <kbd>Del</kbd> clears it, <kbd>Esc</kbd> cancels.

| Default | Action |
| --- | --- |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>B</kbd> | Firmware control |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>S</kbd> | Profile control |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>M</kbd> | Manual control |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>1</kbd> … <kbd>8</kbd> | The eight built-in profiles |
| *not set* | Toggle between two modes, next, previous or last used profile, manual level up or down, show or hide the window, your own profiles |

A shortcut needs <kbd>Ctrl</kbd>, <kbd>Alt</kbd> or <kbd>Win</kbd>, unless it is a function or media key.
One that another program already uses is outlined in red.

## Settings and files

Everything is kept in `%ProgramData%\TPFanCtrl3`: settings and profiles in `config.ini`, and the logs if you turn them on.
Close the program before editing `config.ini` by hand. Some options exist only there:

| Key | Meaning |
| --- | --- |
| `key.<action>` | Shortcut, such as `key.next=Ctrl+Alt+PgUp`, or `none` |
| `sensor1` … `sensor12`, `offset1` … | Sensor names and corrections |
| `warn1`, `warn2`, `warn3` | Temperatures at which the colours change |
| `driver` | `auto`, `pawnio` or `tvicport` |
| `force` | `1` allows fan control on unrecognised hardware, at your own risk |

Command line: `--minimized`, `--basic`, `--pro`, `--quit`, and `--demo` for a look around with simulated hardware.

## Troubleshooting

| Problem | What to do |
| --- | --- |
| "No driver" | Install [PawnIO](https://pawnio.eu); the program connects by itself. |
| "Monitoring only" | Your model was not recognised. See `force` above. |
| Second fan shows nothing | Turn off *Second fan* if the laptop has only one. |
| Wrong or stuck sensor | Click it in the sensor list to ignore it. |
| Installer error 2881 | Fixed in 3.1.0; it affected the 3.0.0 installer. |
| Something else | Turn on *Event log to file* and attach the log to an [issue](https://github.com/iairu/TPFanCtrl3/issues). |

## Build

```sh
cargo test                       # logic tests, on any system
packaging/build.py --bump        # next version, then dist/TPFanCtrl3-<version>.zip
```

The build script runs on Linux and needs the Rust target `i686-pc-windows-gnu`, `gcc-mingw-w64-i686`, `wixl`, `msitools`
and the Python package `olefile`. The program is in `src/`, the installer in `packaging/`, and `assets/render.py` draws the logo and installer art.

The C++ predecessor lives on in [TPFanCtrl2](https://github.com/Shuzhengz/TPFanCtrl2); a copy of its documentation is [kept here](docs/TPFanCtrl2.md).

## Contributing

Bug reports, test results from real machines, translations of the documentation and pull requests are all welcome.
Please follow the [code of conduct](CODE_OF_CONDUCT.md). By contributing you agree to place your contribution in the public domain:

> I dedicate any and all copyright interest in this software to the public domain. I make this dedication for the benefit
> of the public at large and to the detriment of my heirs and successors. I intend this dedication to be an overt act of
> relinquishment in perpetuity of all present and future rights to this software under copyright law.

## Credits

TPFanCtrl3 stands on two decades of work by others:

- **shimodax** and **troubadix**, authors of the original [TPFanControl](https://sourceforge.net/projects/tp4xfancontrol/)
- the [ThinkPad-Forum](https://github.com/ThinkPad-Forum/TPFanControl) community, for keeping its source available
- [**byrnes**](https://github.com/byrnes/TPFanControl), for dual fan support
- [**Shuzhengz**](https://github.com/Shuzhengz) (Tom Zhang), author of [TPFanCtrl2](https://github.com/Shuzhengz/TPFanCtrl2), which this repository is forked from
- TPFanCtrl2 contributors [FanDjango](https://github.com/FanDjango), [y1lichen](https://github.com/y1lichen),
  [mikooomich](https://github.com/mikooomich), [en1003QwQ](https://github.com/en1003QwQ) and [kganjam](https://github.com/kganjam)
- [scorpion421](https://github.com/scorpion421/TPFanCtrl2---Fan-Control-Plugin), for the Fan Control plugin
- [namazso](https://github.com/namazso), for PawnIO and its embedded controller module
- the authors of [tiny-skia](https://github.com/linebender/tiny-skia) and [windows-rs](https://github.com/microsoft/windows-rs)

## License

Public domain, under the [Unlicense](LICENSE). Bundled third-party parts keep their own licences, listed in
[THIRD-PARTY.txt](packaging/THIRD-PARTY.txt).

This is an independent project. It is not affiliated with or endorsed by Lenovo; ThinkPad and ThinkBook are its trademarks
and are named here only to describe compatibility.
