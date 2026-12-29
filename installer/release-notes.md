SiR Audio is a free audio mixer for Windows 10 and 11 (64-bit). Games, chat, music and anything else each get a volume, mute, equalizer and effects of their own, and show up in Windows as sound devices such as "SiR Game". Your mic gets noise cancellation, a gate, a compressor and an equalizer, and other apps can use the result as "SiR Mic". You can add more microphones, for a voice changer for example. You can control it all from a phone or tablet in your own network. No account, no ads.

[Pictures and everything it does](https://github.com/KaMiKaZeE1221/SiR-Audio#readme)

## Installing

1. Download **SiR-Audio-Setup-{version}.exe** below and run it. `latest.yml` is only for the app's update checker.
2. The installer isn't signed, so Windows may say "Windows protected your PC". Choose **More info**, then **Run anyway**.
3. For its own sound devices the app needs the USBip driver, which the installer brings along. Windows asks for permission. **While it installs, everything on USB drops out for a few seconds**: mouse, keyboard, headset, drives. Finish recordings, calls and file copies first. You can leave the driver out; the rest works without it, with a spare output or a virtual cable.

## Good to know

- Close other mixers, such as SteelSeries GG, while you use this one. Two of them fight over your apps.
- A few apps hold on to the output they started with. They are marked in yellow; restart them once.
- The phone and tablet page is off until you turn it on. It works in your own network only, and its connection isn't encrypted.
- The sound devices use a USB ID that is [shared by many makers' devices](https://github.com/obdev/v-usb/blob/master/usbdrv/USB-IDs-for-free.txt) and isn't assigned to this app. A clash with another device isn't expected, but can't be ruled out.
