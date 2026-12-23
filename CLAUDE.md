# TPFanCtrl3

Rust program in `src/`: shared code there, `src/win/` and `src/linux/` for each system (same module names, chosen in `main.rs`). The old C++ program was removed after 3.1.0; for reference, see `fancontrol/` in the tag `v3.1.0`.

- Every time the user asks for a new zipped MSI: run `packaging/build.py --bump` (patch by default, or `--bump minor|major`), commit,
  push to `develop`, and send the zip from the artifact `release-windows` of the workflow run. Windows only upgrades in place if the version goes up.
- Every push to `main` publishes a release (`.github/workflows/release.yml`): MSI, zip and AppImage. Push there only when asked to.
- `packaging/appimage.py` builds the AppImage. Release builds run in `ubuntu:22.04` so that older distributions can start it.
- Linux: only the kernel driver's files (`/proc/acpi/ibm`), as a normal user; root only in `allow.sh` and `disallow.sh`. thinkfan is GPL: do not copy from it.
- The installer is WiX 5.0.2 (`packaging/installer/`; later versions have a maintenance fee) and builds on Windows only. The workflow validates it and
  tries it out with `test.ps1`; look at the wizard pictures in the artifact `installer-test`. Wine accepts packages Windows rejects, so never build it there.
- Installer speed was a user complaint: keep the restart manager enabled and the old version removed after the new files are in place. `test.ps1` times it with many processes.
- Never change `UPGRADE_CODE` or the component GUIDs in `packaging/installer/Package.wxs`.
- The interface and installer must not mention the laptop brand or its maker. Palette: black/dark grey, slivers of silver and red.
- Keep the Windows target 32-bit (`i686-pc-windows-gnu`) and the start fast: no GUI toolkit, slow work after the first frame.
- Windows drivers: TVicPort first (vendor EC ports 0x1600/0x1604), PawnIO as fallback (only the ACPI ports, which Windows uses too: a user had disturbed sensors and shutdowns with it). TVicPort's installer puts the DLL into `C:\Windows\System`. Its licence forbids bundling and disassembling it.
- Safety rule: any exit or failure path returns the fan to the firmware.
- `HKLM\Software\TPFanCtrl3` values `Layout` and `Startup` are shared by the program and the installer.
- `cargo test` covers the logic; `--demo` shows the interface without hardware (also under Wine). Check changes to shared code on both systems.
- After visible interface changes, renew the screenshots in `docs/` (demo mode, 200 % scaling); the README shows one per layout.
