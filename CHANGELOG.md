# Changelog

## [1.0.5] - 2026-12-31

### Added
- A button in Settings > General opens the latest release on GitHub in your browser. It is always there, next to "Look now", and replaces "What's new".

### Changed
- Settings > Devices: the switches at the end of the Mic and Stream mix rows are gone, so all the quality boxes line up. SiR Mic can still be turned off on the Mic page. SiR Stream had no other switch and is now always there while SiR Audio's own sound devices are on. If you had turned it off, it comes back.

### Fixed
- Mixer: the line between the mic and the channel before it was missing, and so was the one before Master when it wasn't the first. Now there is a line between all of them, in any order.
- Dashboard: Basic fits the screen of a phone as soon as the page opens. Until now its rows were a little too high at first, so ChatMix was cut off until you switched to Advanced and back.

## [1.0.4] - 2026-12-30

### Added
- Dashboard: a button next to Basic/Advanced keeps the screen of your phone or tablet on while the page is open. A sun means it stays on, a moon that it turns off as usual. It is the same choice as "Keep the screen on" under Appearance, now one touch away on every page, and each device remembers its own.

### Changed
- Dashboard: on narrow phones, the names of your pages have a line of their own below the buttons.

## [1.0.3] - 2026-12-30

### Fixed
- The app starts much faster when you have several sound devices. With 8 of them it could take 25 to 33 seconds until all were ready, and now it takes about 3. Windows paused for 4 seconds, again and again, when new devices came too quickly one after another, so they are now plugged in a moment apart.
- Windows no longer refuses to send an app to its own channel while the devices are starting.

### Changed
- A sound device that doesn't answer no longer holds up the others for long, and one that was refused gets a second try right away.
- The advanced log also shows which answers from Windows took long, and which build is running.

### Known issues
- On a much slower PC the devices might need more time between them than they get now. Starting then takes longer, as before.

## [1.0.2] - 2026-12-30

First published as 0.10.2 on 2026-12-29.

### Added
- **Ready-made layouts for the dashboard's own pages.** The + under My pages opens a gallery with a live preview of each: Full mixer, Gaming, Stream deck, Streaming, Music, Voice changer, Discord call, Meters, One-handed and Big buttons. They are made from your own channels, mics, sounds and voices, fill the screen of the phone or tablet, and lay themselves out again when you turn it or add a channel. Once you edit one, it stays the way you made it.
- A layout can be added as a new page, become the Basic view right away, or replace the page that is open. Undo brings the page back.
- **Save a page as a layout** to use it on all your paired devices. Layouts can be renamed and deleted, and are part of the export.
- The version number is in the title bar.

### Changed
- General is the first tab in Settings and the one that opens, in the app and on the dashboard.

### Fixed
- Going from a page of your own to the dashboard's standard Basic view could change the widths of tiles on that page.

### Known issues
- The layouts were tested in a browser at the sizes of phones and tablets, not on real ones.

## [1.0.1] - 2026-12-30

First published as 0.10.1 on 2026-12-29.

### Added
- **Export and import of all settings**, in Settings > General: one file with channels, mics, effects, presets, apps, shortcuts, voices, appearance, dashboard pages and the soundboard, with or without its audio. Before an import you see what is in the file, what changes in Windows and what doesn't fit this PC, and choose everything or only parts. Voices and sounds can also be added to yours. Your settings are backed up first and come back with one click. A damaged file changes nothing.
- **M4A files on the soundboard**, with AAC or Apple Lossless inside, also when sent from a phone. Windows' own decoders read them.
- **Keep my voice smooth**, a switch in AI noise cancellation, on by default. See below.
- **Master and Mic can be moved in the mixer** like channels, by dragging or from their menu, and so can added mics. The dashboard's mixer has the same order and can change it too.
- **Dashboard: any of your own pages can be the Basic view** of a device, with "Use as my Basic view" on the page or under "This device". It opens there after a reload, and shows only the tiles. Tabs for the other pages are optional.
- **Dashboard: the soundboard and the voice changer start with only their large buttons.** "Settings" shows the rest, and each device remembers its choice.
- If one of the app's sound devices disappears from Windows, the app brings it back by itself as the same device, makes it the default again if it was, says so in the mixer, and writes the reason to the log.

### Changed
- The mixer's faders show percent, from 100% at the top to 0%, instead of decibels. So does the volume of a sound. Nothing gets louder or quieter.
- "Add channel" and "Add mic" are at the top of the mixer, next to "You listen on" and "Your mic".
- Settings has a section of its own in the sidebar, below the mics.

### Fixed
- **AI noise cancellation tore holes into your voice while you typed**, which made it sound jittery. On loud key presses the strong engine skipped parts of its network, and the voice with them. It no longer does, and what is still missing is filled in from the original sound. A loud key can now be faintly heard under a word. With this, your voice arrives 5 ms later and the engine takes about 8 instead of 5% of one processor core.
- **SiR Mic could be turned off by accident**, with a switch on the Mic page that looked like those of the effects. It is a button now, the app asks first, and the mixer shows when SiR Mic is off, with a button to turn it on. The same question protects SiR Stream and the switch for all devices.

### Known issues
- Going from a page of your own to the dashboard's standard Basic view can change the widths of tiles on that page (fixed in 1.0.2).
- Bringing back a lost device was only tested with made-up devices.
- HE-AAC, the kind some radio stations use, should work in M4A files but wasn't tried.

## [1.0.0] - 2026-12-30

First published as 0.10.0 on 2026-12-29.

### Added
- **A soundboard.** Add MP3, OGG (Vorbis and Opus), WAV and FLAC files by dropping them on the page or choosing them. The app keeps its own copies. Sounds sit on boards you name and arrange, with search, icons and colours. Each has its volume, start and end on a waveform, fades, repeat, a shortcut, and one of five ways to play: once, restart, start and stop, while held, or overlapping. Sounds can be made equally loud, and one button or shortcut stops them all.
- Each board plays into SiR Mic, any added mic, your headphones, or several of these, and a sound can differ from its board. Others and you have separate volumes. Your voice can be lowered while a sound plays; that is off unless you turn it on.
- **A voice changer**, for SiR Mic and each added mic: 20 ready-made voices, and an editor to make your own from any of them or from nothing. Compare before and after, undo, duplicate, and share voices as files. Pitch and body size are separate. Voices that shift pitch add up to about 30 ms.
- Shortcuts for every sound and voice, for voices also while a key is held, for stopping all sounds, and for turning the voice changer on and off. The rules are the same as before.
- A voice that is on is shown in the sidebar, on the mic and in the tray. After a restart it is off, unless you choose otherwise.
- **Both on the dashboard**, with large buttons that show what is playing and which voice is on. They are pages in Advanced, tiles for your own pages, and tabs in Basic if you turn them on. Sounds of up to 25 MB can be sent from a phone, and voices can be edited there. Devices set to view only can't do any of this.

### Changed
- Start and end, a route of its own and the shortcut of a sound are set on the PC, not on the dashboard.
- Going back to 0.9.2 works; it ignores the new shortcuts, and the next change you make there forgets sounds and voices. The sound files stay.

### Known issues
- **AI noise cancellation makes your voice jittery while you type** (fixed in 1.0.1).
- SiR Mic can be turned off by accident with the "Own sound device" switch on the Mic page (1.0.1 asks first). Turn it back on there.

## [0.9.2] - 2026-12-29

### Changed
- While the app starts, the sidebar shows how many of its devices are ready, such as "Starting: 3 of 5 devices". A device counts only once Windows can use it.
- The log says when each device was ready, and when Windows took more than a second to answer.

### Fixed
- **Taking over Windows' sound could take about 10 to 17 seconds after the app opened.** The app waited for all of its devices before it became the default for any of them, and Windows often paused for 2 or 4 seconds before each one. Now sound, calls and recording are each taken over as soon as their own device is there. The channel for new apps, Chat and SiR Mic go first. The app also no longer asks Windows' sound service to report every change, which is when those pauses began, in 0.6.1; it watches Windows' own list of devices instead.
- An app that Windows wouldn't move right after a device appeared is tried again after a third of a second instead of two.
- Headphones that turn up only after you sign in to Windows are used at once instead of after three seconds.
- When Windows switched to one of several new devices by itself, switching back could take longer with each one.

### Known issues
- Other qualities than 24-bit 48 kHz were only tested with a made-up driver.

## [0.9.1] - 2026-12-29

### Fixed
- **Shortcuts on single keys, such as + on the number pad, could stop working** although Settings still showed them, until you removed and set them again. Windows tells only one window of a program about its keys, and opening the app's window took that away from the shortcuts. It happened after any start, not only after an update, and always when the app started in the tray and its window was opened later. Shortcuts you have already set work again as they are. This fault has been there since 0.4.0, which added them.
- If you left the window while it was waiting for new shortcut keys, all shortcuts could stay paused.
- A single key that Windows doesn't let the app listen for is now marked in yellow, with the reason.
- "Start with Windows" showed as on when it had been switched off in the Task Manager.

### Known issues
- After the start it can take 10 seconds or more until the app takes over Windows' sound (fixed in 0.9.2).

## [0.9.0] - 2026-12-29

### Added
- **More microphones of your own**, up to eight besides SiR Mic. Each shows up in Windows under its own name, such as "SiR Voice", and has its own icon, colour, volume, mute, shortcuts, level meter, equalizer and effects, and a list of the apps that use it. It can be made from SiR Mic, your microphone without any processing, another mic that is plugged in, another of your added mics, or a mix of up to six of them. SiR Mic stays the default microphone.
- **A guide for voice changers.** Add a mic for one and SiR Audio also adds an output, "To SiR Voice", that only the voice changer plays into. The guide says what to choose in the voice changer and in Discord, and ticks off what it sees. Voice changers that bring a microphone of their own work too. You don't hear the result yourself unless you turn on "Hear yourself".
- **Loops are blocked.** A mic can't be made from itself, not even by way of another one. If an app plays into a mic that it also records, that mic takes nothing from it and the app says why.
- **The quality of each sound device**: 16, 24 or 32-bit at 44.1, 48, 96 or 192 kHz, and 16 kHz for microphones. One setting for all, and one of its own for any device that needs it. It stays at 24-bit and 48 kHz unless you change it. The mixer works at 48 kHz, so a higher rate adds no detail; it is there for programs that insist on one.
- **An equalizer with 32 bands**, a third of an octave apart from 16 Hz to 20 kHz, for every channel and mic. Choose Advanced above the graph. Draw a curve across it, select a group and move it, type exact values, or use the arrow keys. The bands are worked out together, so what you hear is the curve you see. It starts out sounding like your Basic bands, and both are kept when you switch.
- **Make room**, next to a warning when raised bands could make loud sounds distort: it turns the channel down by just as much as the curve needs.
- All of this is on the dashboard too, in Advanced, with an equalizer made for fingers. Added mics can be tiles, and are in Basic while everything still fits.
- Six more icons: mask, robot, ghost, alien, skull and fire.

### Changed
- Presets remember whether they were made in Basic or Advanced. Presets and settings from before are Basic and sound the same.
- The sidebar lists microphones apart from channels.

### Known issues
- **Shortcuts on single keys, such as + on the number pad, can stop working** once the app's window has been opened, although Settings still shows them (fixed in 0.9.1). Until you update, set them again after opening the window, or use shortcuts with Ctrl or Alt.
- After the start it can take 10 seconds or more until the app takes over Windows' sound (fixed in 0.9.2).
- Other qualities than 24-bit 48 kHz were only tested with a made-up driver.

## [0.8.0] - 2026-12-29

### Added
- **You see where things can go while you drag them.** Every possible place gets a soft glowing outline, and the one it will land in a strong one. On the dashboard that is for tiles, also onto another page. In the app it is for channels, which now make room as you drag, and for apps. Places that can't take it are dimmed.
- **Undo** while arranging the dashboard's pages. Escape puts back what you are dragging.

### Changed
- **Moving tiles on the dashboard is smooth.** The tile stays under your finger and the others slide out of its way. Hold a tile anywhere to pick it up, or use its handle; a swipe still scrolls. The handles are larger, and the page scrolls along near its edges.
- **Tiles lay themselves out for their size** instead of shrinking. A tall, narrow ChatMix or slider stands upright, a wide one lies down, the choices for noise cancellation go below each other, and small tiles keep what matters most. Sliders can't be made too small to use.
- **The sound devices have a new USB ID**, 16C0:27E0, which may be given to others under [its sharing rules](https://github.com/obdev/v-usb/blob/master/usbdrv/USB-IDs-for-free.txt). Their serial numbers start with `thesaltygamers.net:`, as those rules ask. Windows sees them as new devices once: channels, app choices and the app's settings stay, but an app where you picked SiR Mic or another SiR device by hand may need it picked again, and a volume set for one of them in Windows itself starts over.

### Removed
- The message above the mixer about apps that still play on their old output. Those apps are marked in yellow, and pointing at one says what to do.

### Fixed
- A device that was left in Advanced mode could show an empty page when the dashboard was opened again.
- After turning a tablet, the tiles could keep the number of columns from before.

## [0.7.0] - 2026-12-29

### Added
- **The dashboard's Advanced mode now has the app's settings**, in sections: Mixer, ChatMix, Apps, every channel, Microphone, Devices, Appearance and General. That includes the equalizer with a curve you drag, all effects and noise cancellation, presets of your own, names, icons and colours, where apps play, and the volume display. On a tablet the sections are listed beside the page; on a phone the list opens each page, with a way back. You can search all settings, and every card can be reset. Switching devices, removing a channel and turning the mixer off ask first. Basic is as it was, and the pages you arranged are under "My pages".
- **Minimize to the tray**, in Settings > General. Separate from what the close button does.
- **Start minimized**, in the tray or in the taskbar, whichever the minimize button uses. Also when the app starts with Windows. The mixer, shortcuts and dashboard run right away.

### Changed
- The settings of the volume display moved from Shortcuts to Appearance. What you chose is kept.
- Pairing, the dashboard itself, the firewall, updates, shortcuts and the sound device driver can still only be changed on the PC. View-only devices see everything and change nothing.

### Fixed
- When a phone and the window changed something at the same moment, one of the two changes could be lost.
- Opening the app a second time could bring up a folder window named "SiR Audio" instead of the app.

## [0.6.1] - 2026-12-29

### Added
- If the app ever crashes, the reason is written to its log, also for faults inside Windows, and also with the log switched off.

### Fixed
- **The app could crash about a second after it opened.** It asks Windows to announce changes of sound devices, but let go of the part that listens, so Windows could call something that was no longer there. 0.5.0 has the same fault.

## [0.6.0] - 2026-12-29

### Added
- **Basic and Advanced mode on the phone and tablet dashboard.** Basic shows large volumes, mutes, the mic and ChatMix, with nothing to set up. Advanced has everything from before. Switch at the top of the page; each device remembers its choice. New devices start in Basic, and devices you already paired keep what they had.
- **Move the volume display.** Pick one of nine places or drag it where you want it, choose the screen, and set how long it stays, from half a second to ten. "Show it" tries it out. It always stays on a screen, even if monitors change.
- **Update checker.** Looks at this app's GitHub releases shortly after the start and once a day, and marks Settings when there is a new version. Nothing is downloaded or installed until you click, and the installer is checked against its published SHA-256 first. It can be turned off.

### Changed
- The dashboard works whether Windows calls your network private or public. The firewall rule still covers only this app and your local network. A rule from 0.5.0 is updated the next time you allow the dashboard, with one question from Windows.
- The USB id of the app's sound devices is one build setting. Channels, app choices and defaults don't depend on it.

### Fixed
- **Copying works.** Copy buttons for the dashboard's address and for presets, and pasting presets, never reached the Windows clipboard.
- The build no longer leaves folder names of the PC it was made on in the program.

### Known issues
- **The app could crash about a second after it opened** (fixed in 0.6.1).

## [0.5.0] - 2026-12-29

### Added
- **Dashboard for phones and tablets**: a remote control for the mixer in the browser, with pages, tiles and looks of its own. Off by default. It answers only devices in your own network, and each pairs once with a QR code or six digits.
- **Icon and colour for the mic and for Master**, like every other channel.

### Changed
- **Lighter window.** It draws only while something on it moves and can be seen, not while it is minimized or covered. Closed to the tray it is really gone, with its graphics memory.
- Windows is asked about devices and apps far less often.

### Known issues
- **The app could crash when a sound device came, went or changed** (fixed in 0.6.1).
- The copy button for the dashboard's address didn't copy (fixed in 0.6.0).
- The dashboard refused networks that Windows calls public (changed in 0.6.0).

## [0.4.0] - 2026-12-29

### Added
- **The app's own devices become the Windows defaults** while the mixer runs, and apps play straight into the device of their channel. Everything is put back afterwards.
- **Stronger AI noise cancellation** for the mic with DeepFilterNet 3, presets and more settings.
- **Themes, styles, icon sets, level bars and equalizer graphs.**
- The mixer lists the apps that are using the microphone.
- A log with two levels.

### Changed
- Single keys, such as + on the number pad, work as shortcuts and still do their normal job in other programs.

### Removed
- **The whine filter and howl protection for the mic.** They could turn the microphone down by themselves.
- Mic options in the mixer that were already in the mic's own settings.

### Fixed
- Apps such as Steam jumping between channels, and the mixer switching itself on and off.

### Known issues
- The mic couldn't have its own icon and colour (added in 0.5.0).

## [0.3.1] - 2026-12-29

### Added
- `/NODRIVER` for the installer.

### Fixed
- Devices are found again after they move to another USB port.
- The window no longer overwrites the notes used to clean up sound devices after a crash.

### Known issues
- **The mixer could switch itself on and off over and over, and apps such as Steam could jump between channels** (fixed in 0.4.0).
- **The whine filter and howl protection could turn the microphone down** (removed in 0.4.0).
- A shortcut on a single key, such as + on the number pad, took that key away from every other program (fixed in 0.4.0).

## [0.3.0] - 2026-12-29

### Added
- **The app's own sound devices in Windows**, such as SiR Game and SiR Mic. They are software sound cards that exist while the mixer is on, and need the USBip driver, which the installer can add. Without it everything works as before.

### Known issues
- The same as in 0.3.1.
- A device that moved to another USB port wasn't found again (fixed in 0.3.1).

## [0.2.0] - 2026-12-29

### Added
- **As many channels as you like**, each with a name, icon and colour. Add, rename, reorder, duplicate and remove them. Settings from 0.1.0 are carried over.
- **Shortcuts for every channel**, the mic and Master, to mute and change the volume, with a small display that shows the change.
- **New window**: mixer, channel and settings pages, new icons, the real icons of apps, and a tray icon that shows a muted mic.
- A filter for USB whine on the mic, and protection against howling while hearing yourself (removed again in 0.4.0).
- The licences of everything the app is built with.

### Known issues
- The whine filter and howl protection could turn the microphone down (removed in 0.4.0).
- A shortcut on a single key took that key away from every other program (fixed in 0.4.0).

## [0.1.0] - 2026-12-28

### Added
- First version: Game, Chat, Media and Aux channels with volume, mute and level meters, ChatMix, and streamer mode.
- Parametric equalizer with live spectrum, presets, spatial audio, smart volume and volume boost.
- Mic with noise cancellation, noise gate and compressor.
- Global keyboard shortcuts, tray icon and start with Windows.
- Installer for your own user account. Closing the mixer gives every app its earlier output back.

### Known issues
- Preset text couldn't be copied to or pasted from other programs (up to 0.5.0, fixed in 0.6.0).
- The installer carried only the licence of the typeface, not those of the libraries (fixed in 0.2.0).
