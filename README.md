# DMX-Tester

DMX-Tester is simple app with the goal to visualize, test and troubleshoot DMX installations. It works on Mac, Windows and Linux and can communicate in ArtNet, sACN and use DMX USB interfaces such as the Enttec DMX USB Pro, DMXking ultraDMX or Open DMX USB.

It has two windows, one for sending, the other for receiving. Each window can use its own DMX interface/network. You can open several windows at the same time.

![Input window receiving Art-Net: each square fills with the value of its address, from light blue to red, next to the signal's frame rate, timing and source details](docs/screenshots/input-grid.png)

*Input window: live values of the 512 addresses, with frame rate, jitter and source details on the side.*

![Output window in grid mode: a dial sets the value, and clicking squares sends it to those addresses](docs/screenshots/output-grid.png)

*Output window, grid mode: set a value with the dial, then click or drag across squares to send it.*

## Status

| Feature | State |
|---|---|
| sACN (E1.31) input and output, multicast or unicast | Working, tested by loopback |
| Art-Net input and output, broadcast or unicast | Working, tested by loopback |
| Enttec DMX USB Pro input and output | Working, tested on hardware |
| Enttec DMX USB Pro Mk2, port 1 | Recognised from its hardware version, then used like a standard Pro; untested |
| Enttec DMX USB Pro Mk2, port 2 | Not implemented: needs an API key issued by Enttec, and the message labels that go with that key |
| DMXking ultraDMX Micro and other "Pro compatible" interfaces | Handled as a standard Pro; untested |
| DMXking ultraDMX Pro / ultraDMX2 PRO | Recognised from the model it reports; output on port A or B, input on port A; untested. Stopping an output sends zeros, since its outputs may keep repeating the last frame |
| Enttec Open DMX USB and FTDI clones (output only) | Implemented from the published behaviour; the computer times each frame, so break and MAB come out somewhat longer than set; untested |
| Windows and Linux builds | Enttec DMX USB Pro tested on Windows 11 (ARM64) and Ubuntu 24.04 (ARM64) |

Interfaces marked untested are implemented from their published protocols (and the Open Lighting Architecture's drivers) but have not been tried on hardware. Reports of what works or not are welcome.

## Download

Installers for macOS (universal), Windows (x64 and ARM64) and Linux (x64 and ARM64, .deb and AppImage) are on the [Releases](https://github.com/DonGuig/DMX-Tester/releases) page. They are not signed: see the release notes for how to open them the first time, and for the USB driver and permission setup on Windows and Linux.

## Layout

- `crates/dmx-core`: protocols, USB interface driver, input/output engines and statistics. No UI code.
- `gui`: the windows (SvelteKit, TypeScript).
- `gui/src-tauri`: the Tauri application (window management and commands).
- `gui/scripts/third-party-licenses.js`: generates, at build time, the list of third-party software shown in the Third-Party Licenses window (Rust crates linked into the app and JavaScript packages in the bundle, with their licence texts).

## Development

Requires Rust and Node.js.

```sh
cargo test                 # core tests, including sACN and Art-Net loopback
cd gui
npm install
npm run tauri dev          # run the app
npm run tauri build        # build the installable app
npm run bundle:mac         # macOS: universal (Apple silicon + Intel) .app and .dmg
```

Releases are built by GitHub Actions (`.github/workflows/release.yml`): set the version in `Cargo.toml`, `gui/package.json` and `gui/src-tauri/tauri.conf.json`, then push a matching tag (`git tag v0.9.0 && git push origin v0.9.0`) or run the Release workflow from the Actions tab. It uploads the installers to a draft release, to review and publish on GitHub.

`bundle:mac` writes to `target/universal-apple-darwin/release/bundle/` (`macos/DMX Tester.app` and `dmg/`). It needs both Rust targets: `rustup target add aarch64-apple-darwin x86_64-apple-darwin`. The app is ad-hoc signed, not notarized. On another Mac, the first launch needs a right-click → Open, or System Settings → Privacy & Security → Open Anyway.

## License

Copyright © 2026 Guillaume Couturier

DMX-Tester is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version. It is distributed without any warranty. See [LICENSE](LICENSE) for the full text.

The third-party software included in the app keeps its own licences, listed in the app's Third-Party Licenses window.
