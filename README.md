# SiR Audio

An audio mixer for Windows. Give games, chat, music and anything else a channel of their own, with volume, equalizer and shortcuts, clean up your microphone, play sounds and change your voice, and control it all from your phone. Free, without an account, and written in Rust.

![Mixer](docs/screenshots/mixer.png)

| Channel | Mic |
| --- | --- |
| ![Channel with equalizer](docs/screenshots/channel.png) | ![Mic with noise cancellation](docs/screenshots/mic.png) |

| Soundboard | Voice changer |
| --- | --- |
| ![Soundboard](docs/screenshots/soundboard.png) | ![Voice changer](docs/screenshots/voices.png) |

| Equalizer with 32 bands | A mic for another voice changer |
| --- | --- |
| ![The advanced equalizer](docs/screenshots/equalizer-advanced.png) | ![Setting up another voice changer](docs/screenshots/voice-changer.png) |

| Themes, styles, icons and graphs | Shortcuts |
| --- | --- |
| ![Appearance](docs/screenshots/settings-appearance.png) | ![Shortcuts](docs/screenshots/settings-shortcuts.png) |

## On your phone or tablet

A remote control for the mixer, in the browser, with nothing to install on the phone. **Basic** is large volumes and mutes. **Advanced** has the app's settings, from the equalizer to where each app plays, and pages of tiles you arrange yourself. Any of those pages can become the Basic view of a device: open it under **My pages** and choose **Use as my Basic view**. Drag a tile and every place it can go lights up; pull its corner and it lays itself out for its new size.

| Basic | Advanced | On a tablet |
| --- | --- | --- |
| <img src="docs/screenshots/dashboard-phone-basic.png" width="220" alt="Basic on a phone"> | <img src="docs/screenshots/dashboard-phone-advanced.png" width="220" alt="Advanced on a phone"> | <img src="docs/screenshots/dashboard-tablet-advanced.png" width="460" alt="The equalizer of a channel on a tablet"> |

<img src="docs/screenshots/dashboard-tablet-moving.png" width="620" alt="Moving a tile on a tablet: every place it can go has a glowing outline">

| Soundboard | Voices on a phone |
| --- | --- |
| <img src="docs/screenshots/dashboard-soundboard.png" width="620" alt="The soundboard in a browser"> | <img src="docs/screenshots/dashboard-phone-voices.png" width="220" alt="Voice buttons on a phone"> |

## Download

**[Download the newest installer](https://github.com/KaMiKaZeE1221/SiR-Audio/releases/latest)** for 64-bit Windows 10 or 11. Take `SiR-Audio-Setup-….exe` and run it. After that the app tells you when there is a new version.

- **The installer isn't signed**, so Windows may say "Windows protected your PC". Choose **More info**, then **Run anyway**.
- **It installs for your own user account.** Only the sound device driver (USBip) needs permission from Windows. You can leave the driver out; everything except the app's own sound devices works without it.
- **While the driver installs, everything on USB drops out for a few seconds**: mouse, keyboard, headset, drives. Finish recordings, calls and file copies first. The driver may ask for a restart, but nothing restarts by itself.
- **To check the download**, compare its SHA-256 with the one on its release page: `Get-FileHash .\SiR-Audio-Setup-0.10.1.exe` in PowerShell.

Versions before 0.8.0 are source only. You can also [build it yourself](#build).

To remove it, use **Settings > Apps > Installed apps** in Windows. Apps get their earlier outputs back. The driver has its own entry there, as other programs may use it, and your settings stay in `%APPDATA%\SiR Audio`.

## What it does

- As many channels as you like, each with its own name, icon, volume, mute, level meter and shortcuts. Drag apps between them.
- Its own sound devices in Windows (SiR Game, SiR Mic and so on), with an optional driver.
- ChatMix slider, and a streamer mode with a second set of faders for what your stream hears.
- Up to eight more microphones, each with its own name, sources, volume, effects and shortcuts, and a guide for [other voice changers](#more-microphones-and-other-voice-changers).
- A [soundboard](#the-soundboard) for MP3, M4A, OGG (Vorbis and Opus), WAV and FLAC files, on boards of your own, with a shortcut for every sound.
- A [voice changer](#the-voice-changer) with 20 ready-made voices and an editor for your own.
- A quality of your choice for each of those devices, from 16-bit 44.1 kHz to 32-bit 192 kHz.
- Parametric equalizer per channel and mic with live spectrum: 10 bands and bass/voice/treble sliders in Basic, 32 bands to draw a curve with in Advanced. Presets you can save and share as text.
- Spatial audio, smart volume and volume boost.
- Mic: AI noise cancellation with two engines and presets, noise gate, compressor, background and impact noise reduction, and hearing yourself. The mixer lists the apps that are using the mic. Channels have a lighter noise cancellation, a gate and a compressor.
- Global keyboard shortcuts, tray icon, start with Windows, start minimized. Single keys on the number pad, function and media keys work as shortcuts without being taken from other programs.
- Eight themes, an accent colour, four styles, five icon sets, five level bars and five equalizer graphs.
- A small display for volume changes, anywhere on any screen.
- A dashboard for phones and tablets, off until you turn it on.
- [Export and import](#export-and-import) of all settings, sounds included, in one file.
- Updates: it tells you about a new version, and downloads and installs it only when you click.
- A log with two levels, in `%APPDATA%\SiR Audio\logs`, never larger than 5 MB.

## Privacy

Sound is processed on your PC and never recorded or sent. The app goes online for one thing: asking GitHub for this app's newest version. GitHub sees an ordinary web request, with your IP address like any website, and nothing about your setup. You can turn it off in Settings > General. The dashboard works only in your own network. Its connection isn't encrypted, so leave it off in networks you share with strangers.

## How it works

With its own sound devices, every channel is an output in Windows. While the mixer runs, the channel for new apps is the default output, Chat the default for calls and SiR Mic the default microphone, and other apps are sent straight to the device of their channel. The mixer plays the result on your headphones. When it stops, closes or is started after a crash, the earlier defaults and the outputs of all apps come back.

Without the driver there is another way. Windows can send each app to a chosen output, so SiR Audio sends your apps to a *spare* output (one you don't listen on), keeps it muted, records each app from there, processes it, and plays the mix on your headphones. When the mixer stops, each app gets back the output it had before.

Windows only lets an app be put back while it is open. Apps you closed while the mixer was on are put back the next time you open them with SiR Audio running (the mixer can be off). The window lists the ones still waiting.

### More microphones and other voice changers

In the mixer or the sidebar, choose **Add mic**. For a voice changer that lets you choose where it plays, SiR Audio adds a mic and an output for it:

1. In the voice changer, choose **SiR Mic** as the microphone.
2. In the voice changer, choose **To SiR Voice** as the output.
3. In Discord or your game, choose **SiR Voice** as the microphone.

For one that brings its own microphone, choose that as the source of the new mic. SiR Audio stops loops it can see. It can't look inside another program, so never let a voice changer record the mic that it feeds. Added mics need the sound device driver.

### The soundboard

Drop files on the page or choose **Add sounds**. They are copied to `%APPDATA%\SiR Audio\sounds`, so the originals can be moved or deleted. A file can be up to 100 MB and 10 minutes long. For each sound: name, icon, colour, volume, start and end on its waveform, fades, repeat, a shortcut, and what pressing it does: play once, restart, start and stop, play while held, or overlap. Each board says which mics its sounds go into and whether you hear them; a sound can differ from its board. Others and you have separate volumes.

Sounds join after noise cancellation, the gate and the voice changer, so none of those cut them up. If you turn on **Lower my voice**, it applies to the mix only and ends with the sound; the mic's own volume in Windows is never touched. The eight starter sounds are worked out by the app itself.

M4A files (AAC and Apple Lossless) are read by the decoders that come with Windows. The N editions of Windows need Microsoft's free Media Feature Pack for them.

### The voice changer

Twenty voices, from Deep and High to Robot, Whisper and Two-way radio, for SiR Mic and each added mic. Copy one or start from nothing to make your own: pitch and body size (formants) apart from each other, melody, robot, whisper, metal, chorus, tremble, distortion, filters, echo and room, with an A/B comparison. Voices can be shared as small files.

It changes your voice with effects. It doesn't imitate a particular person and uses no AI. Voices that shift pitch add 12 to 30 ms and the others none; one voice takes up to 1.3% of one processor core. After a restart it is off, unless you choose otherwise.

### Export and import

**Settings > General > Export** writes all settings to one `.siraudio` file: channels, mics, effects, presets, apps, shortcuts, voices, soundboard, appearance and dashboard pages, with the audio of your sounds unless you leave it out. **Import** shows what is in a file, what would change in Windows and what doesn't fit this PC, and lets you take all of it or only parts. Your settings are backed up first, and **Undo the import** brings them back. Headphones and mics that aren't on the new PC are replaced by its own.

Paired phones and tablets, logs and Windows' device ids aren't in the file; the names of your devices and apps are. A phone has to be paired again on another PC and then gets its pages back. The format is described in `src/backup.rs`: a checksummed description followed by the sound files as they are, not compressed. Every value is checked, and nothing in a file is used as a path.

### Sample rates

The mixer runs at 48 kHz, because the noise cancellation only knows that rate and Windows mixes everything for your headphones anyway. Devices set to another rate are converted (`src/dsp/resample.rs`), which leaves everything up to 20 kHz alone, keeps artefacts about 100 dB down and adds 0.4 to 1.7 ms. Eight devices at 192 kHz take about 10% of one processor core, against 1% at 48 kHz.

### The equalizer

Advanced has 32 third-octave bands. Neighbouring filters overlap, so gains are solved for together until the sum passes through the points you set, and the graph shows the response of the filters that really run. Every band can still be moved, widened or made a shelf. Bands at 0 dB aren't computed. Twelve channels and nine mics with all 32 bands in use take about 12% of one core.

### Noise cancellation

The strong engine is [DeepFilterNet 3](https://github.com/Rikorose/DeepFilterNet), followed by RNNoise for what is left of steady noise; the light one is RNNoise alone. Everything runs on this PC. On made-up speech with key clicks, the pauses got 8 dB quieter with RNNoise and over 80 dB quieter with the strong engine, which takes 5 to 11% of one processor core and adds 20 to 30 ms.

Loud key presses can hide a voice from the network for a few hundredths of a second. **Keep my voice smooth**, on by default, fills those gaps from the original sound, which adds 5 ms. With made-up keyboards, moments in which the voice lost more than 9 dB went from 16 to 31% of the time in 0.10.0 to about 1% or less; a loud key can be faintly heard under a word instead. `cargo run --release --example noise` measures it. Neither can tell your voice from others in the room.

### The dashboard

A small web server in the app (`src/remote`), off by default. It only answers devices with a private address in your own network. The firewall rule covers this app and the local subnet; Windows asks before it is added, and the uninstaller removes it. A device pairs once, with a QR code or six digits that work once and for three minutes; the PC keeps only a hash of its key. It can use a fixed list of mixer commands and send sound files of up to 25 MB, and nothing else. A device set to view only can do neither. The page loads nothing from the internet. The connection is plain HTTP, so it is not encrypted.

### The window

Drawn with Direct3D 12, or OpenGL if that fails. It draws only while something on it moves and somebody can see it: not while it is minimized or covered. Closed to the tray, it is really gone, together with its graphics memory. `cargo run --release --example load` measures what it costs.

### Its own sound devices

Each is a USB sound card that exists only in software (`src/cards.rs`, on top of [usbip-audio](https://github.com/network-audio/usbip-audio)), served on 127.0.0.1 and plugged into Windows by the [usbip-win2](https://github.com/vadimgrn/usbip-win2) driver, version 0.9.8.1 or later. Their USB id, 16C0:27E0, is one that [Objective Development lists for shared use](https://github.com/obdev/v-usb/blob/master/usbdrv/USB-IDs-for-free.txt) by audio class devices. It isn't assigned to SiR Audio, and the USB organisation doesn't endorse sharing. As its rules ask, every serial number starts with a domain that this app's owner holds (`thesaltygamers.net:`), the app recognises its devices by that, and Windows' own sound driver is used. The rest of the serial number comes from the channel's number and name, and says nothing about the PC or its user. Both are set in `.cargo/config.toml`. The installer carries that driver's own unmodified installer. The devices exist while the mixer is on. If one disappears from Windows meanwhile, the app brings it back as the same device, waits longer after every failed try, and writes down why. A switch in Settings keeps them from becoming the Windows defaults.

Without the driver, sending the processed mic or the stream mix to *other apps* needs a virtual cable, such as VB-CABLE.

If the app is ever killed while running, start it again: it undoes what was left behind before doing anything else.

## Build

You need Windows 10 or 11 (64-bit), [Git](https://git-scm.com/download/win), and [Rust](https://rustup.rs) with the Visual Studio C++ build tools that its installer offers.

    git clone https://github.com/KaMiKaZeE1221/SiR-Audio.git
    cd SiR-Audio
    cargo build --release

The app is `target\release\sir-audio.exe`. `cargo test` runs the tests.

For the app's own sound devices, also install [USBip 0.9.8.1](https://github.com/vadimgrn/usbip-win2/releases/tag/v.0.9.8.1). Everything on USB drops out for a few seconds while it installs. Without it, the rest of the app works.

**If you give a changed version to others**, set `SIR_AUDIO_USB_OWNER` in `.cargo/config.toml` to a domain of your own. The rules of the shared USB ID ask for one that you own.

To make an installer for yourself, run `powershell -ExecutionPolicy Bypass -File installer\build.ps1`. It needs [NSIS 3](https://nsis.sourceforge.io) and `driver\USBip-0.9.8.1-x64.exe` (from [its releases](https://github.com/vadimgrn/usbip-win2/releases/tag/v.0.9.8.1); the checksum is in the script), and puts the installer and `latest.yml` in `dist`. `installer\publish-release.ps1` makes the GitHub release, and refuses any other USB ID or owner than the agreed ones.

`sir-audio.exe --restore` closes a running copy and undoes its changes without opening a window. `sir-audio.exe --demo` shows the window with made-up sound and touches no devices.

`sir-audio-probe.exe` checks what this PC's audio allows. It only touches its own test sound and one unused output, and writes `probe-report.txt`.

After changing dependencies, rebuild the licence list: `node installer/licences.mjs`.

## Credits and licence

- [DeepFilterNet](https://github.com/Rikorose/DeepFilterNet) (MIT or Apache 2.0) and [RNNoise](https://github.com/xiph/rnnoise) through [nnnoiseless](https://github.com/jneem/nnnoiseless) (BSD) for noise cancellation
- [usbip-audio](https://github.com/network-audio/usbip-audio) (MIT) and [usbip-win2](https://github.com/vadimgrn/usbip-win2) (BSD) for the sound devices, with a [shared USB ID](https://github.com/obdev/v-usb/blob/master/usbdrv/USB-IDs-for-free.txt) listed by Objective Development
- [Symphonia](https://github.com/pdeljanov/Symphonia) and [symphonia-opus](https://crates.io/crates/symphonia-opus) (MPL 2.0) for reading sound files
- [egui](https://github.com/emilk/egui) (MIT or Apache 2.0) for the window
- [Phosphor](https://phosphoricons.com) icons (MIT) and the [Barlow](https://github.com/jpt/barlow) typeface (SIL Open Font License)

The full texts are in [assets/Licences.txt](assets/Licences.txt) and come with the app. See [CHANGELOG.md](CHANGELOG.md) for what changed in each version. SiR Audio is free software under the [GNU General Public License version 3](LICENSE.txt).
