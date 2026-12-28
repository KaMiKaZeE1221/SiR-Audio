# SiR Audio

A Sonar-style audio mixer for Windows, written in Rust with a native Rust window (egui).

## What it does

- Separate Game, Chat, Media, Aux and Mic channels, each with volume, mute and level meter. Drag apps between them.
- ChatMix slider, and a streamer mode with a second set of faders for what your stream hears.
- 10-band parametric equalizer per channel with live spectrum, bass/voice/treble sliders, presets you can save and share as text.
- Spatial audio, smart volume and volume boost.
- Mic (and Chat): AI noise cancellation, noise gate, compressor. The mic also has background and impact noise reduction and lets you hear yourself.
- Global keyboard shortcuts, tray icon, start with Windows.

## How it works without a driver

Windows can send each app to a chosen output. SiR Audio sends your apps to a *spare* output (one you don't listen on), keeps it muted, records each app from there, processes it, and plays the mix on your headphones. When the mixer stops, each app gets back the output it had before.

Windows only lets an app be put back while it is open. Apps you closed while the mixer was on are put back the next time you open them with SiR Audio running (the mixer can be off). The window lists the ones still waiting.

Sending the processed mic or the stream mix to *other apps* does need a virtual cable, such as VB-CABLE.

If the app is ever killed while running, start it again: it undoes what was left behind before doing anything else.

## Build

    cargo test
    cargo build --release
    powershell -File installer\build.ps1

The app is `target/release/sir-audio.exe`; the last line needs NSIS 3 and puts the installer in `dist`. `sir-audio.exe --restore` closes a running copy and undoes its changes without opening a window. `sir-audio.exe --demo` shows the window with made-up sound and touches no devices.

`sir-audio-probe.exe` checks what this PC's audio allows. It only touches its own test sound and one unused output, and writes `probe-report.txt`.

The Barlow font is under the SIL Open Font License (`assets/Barlow-OFL.txt`).
