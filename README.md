# DMX-Tester

DMX-Tester is simple app with the goal to visualize, test and troubleshoot DMX installations. It works on Mac, Windows and Linux and can communicate in ArtNet, sACN and use DMX USB interfaces such as the Enttec DMX USB Pro.

It has two windows, one for sending, the other for receiving. Each window can use its own DMX interface/network. You can open several windows at the same time.
## Status

| Feature | State |
|---|---|
| sACN (E1.31) input and output, multicast or unicast | Working, tested by loopback |
| Art-Net input and output, broadcast or unicast | Working, tested by loopback |
| Enttec DMX USB Pro input and output | Implemented, not yet tried on hardware |
| Enttec DMX USB Pro Mk2, port 1 | Same messages as the standard Pro |
| Enttec DMX USB Pro Mk2, port 2 | Not implemented: needs an API key issued by Enttec, and the message labels that go with that key |
| Windows and Linux builds | Not yet built or tested |

## Layout

- `crates/dmx-core`: protocols, USB interface driver, input/output engines and statistics. No UI code.
- `gui`: the windows (SvelteKit, TypeScript).
- `gui/src-tauri`: the Tauri application (window management and commands).

## Development

Requires Rust and Node.js.

```sh
cargo test                 # core tests, including sACN and Art-Net loopback
cd gui
npm install
npm run tauri dev          # run the app
npm run tauri build        # build the installable app
```
