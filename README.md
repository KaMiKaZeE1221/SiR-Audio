# SiR Audio

A Sonar-style audio mixer for Windows, written in Rust with a native Rust window (egui).

## What it does

- As many channels as you like, each with its own name, icon, volume, mute, level meter and shortcuts. Drag apps between them.
- Its own sound devices in Windows (SiR Game, SiR Mic and so on), with an optional driver.
- ChatMix slider, and a streamer mode with a second set of faders for what your stream hears.
- 10-band parametric equalizer per channel with live spectrum, bass/voice/treble sliders, presets you can save and share as text.
- Spatial audio, smart volume and volume boost.
- Mic (and Chat): AI noise cancellation, noise gate, compressor. The mic also has background and impact noise reduction and lets you hear yourself, with a whine filter and protection against howling.
- Global keyboard shortcuts, tray icon, start with Windows.

## How it works

The mixer itself needs no driver.
Windows can send each app to a chosen output. SiR Audio sends your apps to a *spare* output (one you don't listen on), keeps it muted, records each app from there, processes it, and plays the mix on your headphones. When the mixer stops, each app gets back the output it had before.

Windows only lets an app be put back while it is open. Apps you closed while the mixer was on are put back the next time you open them with SiR Audio running (the mixer can be off). The window lists the ones still waiting.

### Its own sound devices

Each is a USB sound card that exists only in software (`src/cards.rs`, on top of [usbip-audio](https://github.com/network-audio/usbip-audio)), served on 127.0.0.1 and plugged into Windows by the [usbip-win2](https://github.com/vadimgrn/usbip-win2) driver, version 0.9.8.1 or later. The installer carries that driver's own unmodified installer. The devices exist while the mixer is on. Windows' default devices stay as they were unless you press the button for it, and come back when the mixer stops.

Without the driver, sending the processed mic or the stream mix to *other apps* needs a virtual cable, such as VB-CABLE.

If the app is ever killed while running, start it again: it undoes what was left behind before doing anything else.

## Build

    cargo test
    cargo build --release
    powershell -File installer\build.ps1

The app is `target/release/sir-audio.exe`; the last line needs NSIS 3 and `driver\USBip-0.9.8.1-x64.exe` (its checksum is in the script), and puts the installer in `dist`. `sir-audio.exe --restore` closes a running copy and undoes its changes without opening a window. `sir-audio.exe --demo` shows the window with made-up sound and touches no devices.

`sir-audio-probe.exe` checks what this PC's audio allows. It only touches its own test sound and one unused output, and writes `probe-report.txt`.

The licences of everything it is built with are in `assets/Licences.txt`. After changing dependencies: `node installer/licences.mjs`.
