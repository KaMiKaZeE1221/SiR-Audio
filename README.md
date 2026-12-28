# SiR Audio

A Sonar-style audio mixer for Windows, written in Rust with a native Rust window (egui).

## What it does

- As many channels as you like, each with its own name, icon, volume, mute, level meter and shortcuts. Drag apps between them.
- Its own sound devices in Windows (SiR Game, SiR Mic and so on), with an optional driver.
- ChatMix slider, and a streamer mode with a second set of faders for what your stream hears.
- 10-band parametric equalizer per channel with live spectrum, bass/voice/treble sliders, presets you can save and share as text.
- Spatial audio, smart volume and volume boost.
- Mic: AI noise cancellation with two engines and presets, noise gate, compressor, background and impact noise reduction, and hearing yourself. The mixer lists the apps that are using the mic. Channels have a lighter noise cancellation, a gate and a compressor.
- Global keyboard shortcuts, tray icon, start with Windows. Single keys on the number pad, function and media keys work as shortcuts without being taken from other programs.
- Eight themes, an accent colour, four styles, five icon sets, five level bars and five equalizer graphs.
- A dashboard for phones and tablets: a remote control for the mixer in their browser, with pages, tiles and looks of their own. Off until you turn it on.
- A log with two levels, in `%APPDATA%\SiR Audio\logs`, never larger than 5 MB.

## How it works

With its own sound devices, every channel is an output in Windows. While the mixer runs, the channel for new apps is the default output, Chat the default for calls and SiR Mic the default microphone, and other apps are sent straight to the device of their channel. The mixer plays the result on your headphones. When it stops, closes or is started after a crash, the earlier defaults and the outputs of all apps come back.

Without the driver there is another way. Windows can send each app to a chosen output, so SiR Audio sends your apps to a *spare* output (one you don't listen on), keeps it muted, records each app from there, processes it, and plays the mix on your headphones. When the mixer stops, each app gets back the output it had before.

Windows only lets an app be put back while it is open. Apps you closed while the mixer was on are put back the next time you open them with SiR Audio running (the mixer can be off). The window lists the ones still waiting.

### Noise cancellation

The strong engine is [DeepFilterNet 3](https://github.com/Rikorose/DeepFilterNet), followed by RNNoise for what is left of steady noise; the light one is RNNoise alone. Everything runs on this PC. On made-up speech with key clicks, the pauses got 8 dB quieter with RNNoise and over 80 dB quieter with the strong engine, which takes 5 to 11% of one processor core and adds 20 to 30 ms. Neither can tell your voice from others in the room.

### The dashboard

A small web server in the app (`src/remote`), off by default. It only answers devices in the same private network, and only if Windows treats that network as private. The firewall rule covers this app, private networks and the local subnet; Windows asks before it is added, and the uninstaller removes it. A device pairs once, with a QR code or six digits that work once and for three minutes; the PC keeps only a hash of its key. It can use a fixed list of mixer commands and nothing else. The page loads nothing from the internet. The connection is plain HTTP, so it is not encrypted.

### The window

Drawn with Direct3D 12, or OpenGL if that fails. It draws only while something on it moves and somebody can see it: not while it is minimized or covered. Closed to the tray, it is really gone, together with its graphics memory. `cargo run --release --example load` measures what it costs.

### Its own sound devices

Each is a USB sound card that exists only in software (`src/cards.rs`, on top of [usbip-audio](https://github.com/network-audio/usbip-audio)), served on 127.0.0.1 and plugged into Windows by the [usbip-win2](https://github.com/vadimgrn/usbip-win2) driver, version 0.9.8.1 or later. The installer carries that driver's own unmodified installer. The devices exist while the mixer is on. A switch in Settings keeps them from becoming the Windows defaults.

Without the driver, sending the processed mic or the stream mix to *other apps* needs a virtual cable, such as VB-CABLE.

If the app is ever killed while running, start it again: it undoes what was left behind before doing anything else.

## Build

    cargo test
    cargo build --release
    powershell -File installer\build.ps1

The app is `target/release/sir-audio.exe`; the last line needs NSIS 3 and `driver\USBip-0.9.8.1-x64.exe` (its checksum is in the script), and puts the installer in `dist`. `sir-audio.exe --restore` closes a running copy and undoes its changes without opening a window. `sir-audio.exe --demo` shows the window with made-up sound and touches no devices.

`sir-audio-probe.exe` checks what this PC's audio allows. It only touches its own test sound and one unused output, and writes `probe-report.txt`.

The licences of everything it is built with are in `assets/Licences.txt`. After changing dependencies: `node installer/licences.mjs`.
