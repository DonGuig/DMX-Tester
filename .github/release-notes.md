## Downloads

| System | File |
|---|---|
| macOS 11 or later (Apple silicon and Intel) | `DMX.Tester_<version>_universal.dmg` |
| Windows 10/11, x64 | `DMX.Tester_<version>_x64-setup.exe` or `DMX.Tester_<version>_x64_en-US.msi` |
| Windows 11 on ARM | `DMX.Tester_<version>_arm64-setup.exe` |
| Linux x64 | `DMX.Tester_<version>_amd64.deb` (Debian, Ubuntu) or `DMX.Tester_<version>_amd64.AppImage` (any distribution) |
| Linux ARM64 | `DMX.Tester_<version>_arm64.deb` or `DMX.Tester_<version>_aarch64.AppImage` |

## First launch

These builds are not signed, so the system warns before opening them the first time.

- **macOS**: right-click the app and choose Open, or go to System Settings → Privacy & Security → Open Anyway.
- **Windows**: in the SmartScreen dialog, click More info → Run anyway.
- **Linux AppImage**: make it executable (`chmod +x DMX.Tester_*.AppImage`), then run it.

## USB interfaces

- **Windows** needs FTDI's VCP driver for the Enttec DMX USB Pro and other FTDI interfaces (ftdichip.com → Drivers → VCP Drivers). The app tells you when an interface is plugged in without it.
- **Linux**: your user must be in the `dialout` group (`uucp` on Arch and Fedora): `sudo usermod -aG dialout $USER`, then log out and back in.
