<div align="center">

<img src="docs/logo.png" alt="TPFanCtrl3 logo: a silver fan above a red bar" width="128">

# TPFanCtrl3

**Fast, native fan control for business laptops on Windows and Linux.** The successor of TPFanCtrl2!

<img src="docs/professional.png" alt="Professional mode: fan curve, profiles, sensors, history and settings on one page" width="860">

*Professional mode: everything on one page*

<img src="docs/basic.png" alt="Basic mode: overview page with readings and profile cards" width="640">

*Basic mode: larger controls on several pages*

[![Release](https://img.shields.io/github/v/release/iairu/TPFanCtrl3?label=release&color=d92b2b)](https://github.com/iairu/TPFanCtrl3/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/iairu/TPFanCtrl3/total?color=c3c7cc)](https://github.com/iairu/TPFanCtrl3/releases)
[![License: Unlicense](https://img.shields.io/badge/license-Unlicense-c3c7cc)](LICENSE)
[![Platform: Windows 10 and 11, Linux](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011%20%7C%20Linux-44484e)](#requirements)
[![Release workflow](https://img.shields.io/github/actions/workflow/status/iairu/TPFanCtrl3/release.yml?branch=main&label=build)](https://github.com/iairu/TPFanCtrl3/actions/workflows/release.yml)
[![Written in Rust](https://img.shields.io/badge/written%20in-Rust-44484e?logo=rust)](https://www.rust-lang.org)
<br>
[![Last commit](https://img.shields.io/github/last-commit/iairu/TPFanCtrl3?color=44484e)](https://github.com/iairu/TPFanCtrl3/commits)
[![Issues](https://img.shields.io/github/issues/iairu/TPFanCtrl3?color=44484e)](https://github.com/iairu/TPFanCtrl3/issues)
[![Stars](https://img.shields.io/github/stars/iairu/TPFanCtrl3?color=44484e)](https://github.com/iairu/TPFanCtrl3/stargazers)
[![Pull requests welcome](https://img.shields.io/badge/pull%20requests-welcome-c3c7cc)](#contributing)
[![Code of conduct](https://img.shields.io/badge/code%20of%20conduct-read-c3c7cc)](CODE_OF_CONDUCT.md)

[Install](#install) · [Profiles](#profiles) · [Hotkeys](#hotkeys) · [Settings](#settings-and-files) · [Troubleshooting](#troubleshooting) · [Build](#build) · [macOS](#macos) · [Credits](#credits)

</div>

TPFanCtrl3 is a Rust rewrite of [TPFanCtrl2](https://github.com/Shuzhengz/TPFanCtrl2). It reads the laptop's
temperatures and drives the fan by a curve you choose: through the embedded controller on Windows, through the kernel's own driver on Linux.

> [!WARNING]
> A curve that is too quiet for your workload lets the machine run hot. Use this at your own risk.
> The Rust version is new and has so far been tested with simulated hardware, not across real machines:
> watch the temperatures when you first use it, and please [report](https://github.com/iairu/TPFanCtrl3/issues) how it works on your model.

## Features

- **Two layouts**: a dense single page for professionals, or a basic one with several pages. Choose in setup, switch any time.
- **Eight profiles** with icons, plus your own from templates. Edit curves by mouse, wheel or keyboard.
- **Hotkeys** for every action and every profile, all configurable.
- **Two fans and up to 12 sensors**, with history, event log and optional CSV recording.
- **Safe by default**: the fan returns to the firmware on exit, sleep, closed lid, failed readings or critical temperature.
- **Small and quick**: about 1 MB on Windows, one 3 MB AppImage on Linux, no runtime to install, tray icon, optional launch at startup.
- **Imports** your old `TPFanControl.ini`, including its curves and hotkeys.

## Requirements

A ThinkPad. On hardware it does not recognise, the program only monitors, or shows no readings at all. In addition:

| Windows | Linux |
| --- | --- |
| Windows 10 or 11, administrator rights | 64-bit x86, glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36 and later) |
| The [TVicPort](https://www.entechtaiwan.com/dev/port/index.shtm) driver, free for personal use (recommended). [PawnIO](https://pawnio.eu) works too; see [Which driver](#which-driver) | The kernel driver `thinkpad_acpi`, which common distributions include and load by themselves |
| The classic embedded controller layout | X11 or Wayland |

The predecessor was confirmed on P53, P1 Gen 7, P16 Gen 1 AMD, T16 Gen 1 AMD, X1 Carbon Gen 12, X230T, Z13 and Z16 Gen 1/2, on Windows.
Those are the best candidates here too, but they have not been retested. The P50 and ThinkBooks are known to use different registers.

## Install

Close other fan control programs first, since two of them would fight over the fan. On Linux, that includes the `thinkfan` service.

### Windows

1. Download [TVicPort](https://www.entechtaiwan.com/dev/port/index.shtm) and install it with its default options.
2. Download `TPFanCtrl3-<version>.zip` from the [latest release](https://github.com/iairu/TPFanCtrl3/releases/latest) and unpack it.
3. Open the `.msi` and follow the wizard: notice, options (professional or basic layout, launch at startup, desktop shortcut, folder), **Install**, **Finish**.

#### Which driver

| | TVicPort (recommended) | PawnIO |
| --- | --- | --- |
| Way to the fan controller | The vendor's own ports, where the model has them | Only the ports that Windows uses at the same time |
| Risk | The driver is from 2006 and lets any program on the computer access hardware and memory | Collisions with Windows can disturb temperature readings, also in other programs. One user reported shutdowns with a hardware fault |
| Windows security | May be blocked, [see below](#windows-does-not-start-tvicport) | Works with memory integrity |

If both are installed, TPFanCtrl3 uses TVicPort. The event log shows the connection: `EC 0x1600` means separate ports, `EC 0x62` shared ones.
If the computer shuts down or shows wrong temperatures, exit TPFanCtrl3, uninstall PawnIO, restart, and please
[report it](https://github.com/iairu/TPFanCtrl3/issues).

The installer is not code-signed, so Windows may show an "unknown publisher" warning.

**Update**: run a newer installer over the old version. Your folder, options, profiles and settings are kept.

**Uninstall**: Windows *Settings → Apps*. Profiles stay in `%ProgramData%\TPFanCtrl3`; delete that folder to remove them too.

**Silent installation**, from an elevated prompt:

```bat
msiexec /i TPFanCtrl3-3.4.1.msi /qn LAYOUT=pro STARTUP=1 DESKTOPSHORTCUT=1 INSTALLDIR="C:\Tools\TPFanCtrl3"
```

| Property | Values | Default |
| --- | --- | --- |
| `LAYOUT` | `pro`, `basic` | `pro` |
| `STARTUP` | `1`, `0` | `1` |
| `DESKTOPSHORTCUT` | `1`, or leave out | none |
| `INSTALLDIR` | a folder | `Program Files (x86)\TPFanCtrl3` |

### Linux

1. Download `TPFanCtrl3-<version>-x86_64.AppImage` from the [latest release](https://github.com/iairu/TPFanCtrl3/releases/latest)
   and put it where it can stay, such as `~/Applications`.
2. Make it executable, in the file manager or with `chmod +x`, and start it. It runs as your normal user.
3. Click **Allow…** and enter your password once. Without this step it only monitors. A restart may be needed.

**What "Allow" changes**: it switches on fan control in the kernel driver (`/etc/modprobe.d/tpfanctrl3.conf`) and gives your user
the fan file `/proc/acpi/ibm/fan` at every start (`/etc/udev/rules.d/90-tpfanctrl3.rules`). From then on, any program you run can set the fan.
Running the AppImage with `--disallow` takes both back.

**If the program is killed**, the kernel itself returns the fan to the firmware after 30 to 120 seconds, depending on *Update every*.

**Update**: replace the file. **Uninstall**: turn off *Launch at startup*, run it with `--disallow`, then delete the file and `~/.config/TPFanCtrl3`.

**Desktops**: GNOME shows tray icons only with the [AppIndicator extension](https://extensions.gnome.org/extension/615/appindicator-support/).
Without a tray, closing the window ends the program. Wayland does not let programs set global hotkeys or stay on top, so those settings
are missing there; see [Hotkeys](#hotkeys) for the alternative.

### macOS

TPFanCtrl3 does not run on macOS. For a ThinkPad running macOS we recommend [ReYogaSMC](https://github.com/hoaug-tran/ReYogaSMC):
a kernel extension and app with manual fan levels, custom curves, hotkeys, charge thresholds and keyboard backlight.
It needs OpenCore, Lilu and VirtualSMC, and is a separate project with its own support.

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

**Steady fan** in the settings, on by default, smooths the temperature over several seconds and keeps a level for at least 20 seconds before
lowering it, so short processor spikes no longer make the fan speed up and down. From 85 °C on, every reading counts at once.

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

On Linux under Wayland, set up shortcuts in the desktop's own keyboard settings instead, with one of these commands:

```sh
TPFanCtrl3-<version>-x86_64.AppImage --do profile:silent    # or balanced, meeting, battery, …
TPFanCtrl3-<version>-x86_64.AppImage --do firmware          # or profile, manual, next, previous, level-up, …
```

`--help` lists all actions.

## Settings and files

Everything is kept in `%ProgramData%\TPFanCtrl3` on Windows and `~/.config/TPFanCtrl3` on Linux: settings and profiles in `config.ini`, and the logs if you turn them on.
Close the program before editing `config.ini` by hand. Some options exist only there:

| Key | Meaning |
| --- | --- |
| `key.<action>` | Shortcut, such as `key.next=Ctrl+Alt+PgUp`, or `none` |
| `sensor1` … `sensor12`, `offset1` … | Sensor names and corrections |
| `warn1`, `warn2`, `warn3` | Temperatures at which the colours change |
| `driver` | `auto` (TVicPort first, then PawnIO), `tvicport` or `pawnio` (Windows) |
| `force` | `1` allows fan control on unrecognised hardware, at your own risk (Windows) |

Command line: `--minimized`, `--basic`, `--pro`, `--quit`, and `--demo` for a look around with simulated hardware.
On Linux also `--do <action>`, `--allow`, `--disallow`, `--version` and `--help`.

## Troubleshooting

| Problem | What to do |
| --- | --- |
| "Driver needed" on Windows | Install [TVicPort](https://www.entechtaiwan.com/dev/port/index.shtm); the program connects by itself. |
| "Driver blocked" on Windows | See [below](#windows-does-not-start-tvicport). |
| "Monitoring only" on Windows | Your model was not recognised. See `force` above. |
| "Monitoring only" on Linux | Click **Allow…**, then restart if asked to. |
| The AppImage does not start | Start it in a terminal to see why. If mounting is the problem, add `--appimage-extract-and-run`. |
| Second fan shows nothing | Turn off *Second fan* if the laptop has only one. |
| The fan speed goes up and down | Keep *Steady fan* on. If it still does, choose *Manual* with a fixed level for some minutes and see the event log: it notes when the firmware changes the level, or when the speed varies although the level does not. |
| Wrong or stuck sensor | Click it in the sensor list to ignore it. |
| Installer stays at "Validating install" | Fixed in 3.4.1. Older installers get there after up to a minute or so; let them finish. |
| Installer error 2881 | Fixed in 3.1.0; it affected the 3.0.0 installer. |
| Something else | Turn on *Event log to file* and attach the log to an [issue](https://github.com/iairu/TPFanCtrl3/issues). |

### Windows does not start TVicPort

First restart the computer. If the message stays, one of these protections is probably blocking the driver, because of its age:

- **Memory integrity**, in *Windows Security → Device security → Core isolation*, on Windows 10 and 11.
- **Microsoft's driver policy** on Windows 11 24H2 and later, which is ending the trust in old driver signatures. *Event Viewer →
  Applications and Services Logs → Microsoft → Windows → CodeIntegrity → Operational* names a driver that was blocked.

Turning memory integrity off makes Windows easier to attack, so decide whether fan control is worth that. The alternative is PawnIO,
with the drawbacks [listed above](#which-driver). Without either driver, the firmware simply keeps controlling the fan.

## Build

```sh
cargo test                       # logic tests
cargo run --release -- --demo    # on Linux, with simulated hardware
packaging/build.py --bump        # next version, then the program for Windows
packaging/build.py msi           # on Windows: dist/TPFanCtrl3-<version>.zip with the installer
packaging/appimage.py            # dist/TPFanCtrl3-<version>-x86_64.AppImage
```

The Windows program is built on Linux with the Rust target `i686-pc-windows-gnu` and `gcc-mingw-w64-i686`. Its installer, in
`packaging/installer/`, needs Windows and the [WiX Toolset](https://github.com/wixtoolset/wix) 5.0.2; the workflow builds it and tries it out. The AppImage needs `squashfs-tools` and the libraries listed in `packaging/appimage.py`.
The program is in `src/` (`src/win/` and `src/linux/` for each system), and `assets/render.py` draws the logo and installer art.

**Releases are automatic**: every push to `main` runs [release.yml](.github/workflows/release.yml), which tests, builds both packages and
publishes them as a new version. It uses the version in `Cargo.toml` if that is new, and otherwise raises the last number of the latest release.
Pushes to `develop` and pull requests are tested and built, but not released; the packages are attached to the workflow run.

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
- [EnTech Taiwan](https://www.entechtaiwan.com), for TVicPort
- [namazso](https://github.com/namazso), for PawnIO and its embedded controller module
- the authors of the Linux kernel's [thinkpad_acpi](https://docs.kernel.org/admin-guide/laptops/thinkpad-acpi.html) driver, which does the work on Linux
- [vmatare](https://github.com/vmatare/thinkfan) and the other authors of thinkfan, a reference for the Linux version (no code was copied)
- the authors of [Inter](https://rsms.me/inter/), [winit](https://github.com/rust-windowing/winit), [ksni](https://github.com/iovxw/ksni),
  [zbus](https://github.com/z-galaxy/zbus) and the [AppImage](https://appimage.org) runtime
- the authors of [tiny-skia](https://github.com/linebender/tiny-skia) and [windows-rs](https://github.com/microsoft/windows-rs)

## License

Public domain, under the [Unlicense](LICENSE). Bundled third-party parts keep their own licences, listed in
[THIRD-PARTY.txt](packaging/THIRD-PARTY.txt) for Windows and in `usr/share/doc` inside the AppImage.

This is an independent project. It is not affiliated with or endorsed by Lenovo; ThinkPad and ThinkBook are its trademarks
and are named here only to describe compatibility.
