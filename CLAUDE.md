# TPFanCtrl3

Rust port in `src/`. The old C++ program was removed after 3.1.0; for reference, see `fancontrol/` in the tag `v3.1.0`.

- Every time the user asks for a new zipped MSI: run `packaging/build.py --bump` (patch by default, or `--bump minor|major`),
  send `dist/TPFanCtrl3-<version>.zip`, and commit the version change. Windows only upgrades in place if the version goes up.
- `packaging/msitables.py` sorts and checks the MSI tables; Wine accepts packages Windows rejects (error 2881), so never bypass it.
- Never change `UPGRADE_CODE` or the component GUIDs in `packaging/build.py`.
- The interface and installer must not mention the laptop brand or its maker. Palette: black/dark grey, slivers of silver and red.
- Keep the target 32-bit (`i686-pc-windows-gnu`) and the start fast: no GUI toolkit, slow work after the first frame.
- Safety rule: any exit or failure path returns the fan to the firmware.
- `HKLM\Software\TPFanCtrl3` values `Layout` and `Startup` are shared by the program and the installer.
- `cargo test` covers the logic; `--demo` shows the interface without hardware (also under Wine).
- After visible interface changes, renew the screenshots in `docs/` (demo mode, 200 % scaling); the README shows one per layout.
