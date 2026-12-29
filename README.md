<h1 align="center">FastRec</h1>

<div align="center">

<img src="assets/logo/fastrec-app-icon.svg" width="96" alt="FastRec logo">

![Language: Rust](https://img.shields.io/badge/Language-Rust-B7410E?style=flat-square) ![Platform: Windows](https://img.shields.io/badge/Platform-Windows-0078D6?style=flat-square) ![Licence: GPL v3](https://img.shields.io/badge/Licence-GPL%20v3-8052EF?style=flat-square) [![Latest version](https://img.shields.io/github/v/release/infinite667/FastRec?style=flat-square&label=Version&color=8052EF)](https://github.com/infinite667/FastRec/releases/latest)

*Press a key and keep what just happened: in a game, on a call, anywhere on your screen.*

**Developed by [Murat Mehmeti — infinite667](https://github.com/infinite667)**

[**Download the latest version**](https://github.com/infinite667/FastRec/releases/latest)

<img src="docs/images/home.jpg" width="820" alt="The FastRec start page: a stopwatch dial with the seconds a clip would have, beside the latest clip">

</div>

---

## Table of Contents

- [Overview](#overview)
- [Project Details](#project-details)
- [Features](#features)
- [How It Works](#how-it-works)
- [Compressing for Discord](#compressing-for-discord)
- [Sound](#sound)
- [Editors](#editors)
- [Performance](#performance)
- [Installation](#installation)
- [Keyboard Shortcuts](#keyboard-shortcuts)
- [Games and Anti-Cheat](#games-and-anti-cheat)
- [Privacy and Security](#privacy-and-security)
- [Architecture](#architecture)
- [Limitations](#limitations)
- [Building](#building)
- [Licence](#licence)
- [Developer](#developer)

---

## Overview

**FastRec** is a light clipper for Windows, written in Rust. It always remembers the last moments of your screen. When something worth keeping happens, press <kbd>F8</kbd> and it is a clip.

It focuses on three things: staying light while you play, recording more than games, and keeping everything on your PC. There is no account, no overlay and no upload.

---

## Project Details

| Property | Description |
|---|---|
| Project | FastRec |
| Developer and Publisher | Murat Mehmeti |
| Type | Game and desktop clipper |
| Programming Language | Rust |
| Platform | Windows 10 (version 2004 or newer) and Windows 11, 64-bit |
| Setup Size | 7.5 MB |
| Graphics Cards | NVIDIA, AMD and Intel. Without a suitable one, the processor records |
| App Languages | English, German, Greek |
| Updates | From GitHub, by itself. You can turn that off |
| Licence | GPL v3 |

---

## Features

| Feature | Description |
|---|---|
| Instant Replay | Saves the last 5 seconds to 30 minutes when you press a key |
| Recording | Records from start to stop, for as long as you want |
| Any Window | Records the game you play, and your screen when you switch to Discord, a browser or anything else |
| Quality | 720p, 1080p, 1440p, 4K or your screen's own size, at 30, 60 or 120 FPS |
| Formats | H.264, HEVC or AV1, as MP4 or MKV |
| Compress | Makes a copy of 10, 20, 30, 50 MB or your own size, ready to paste into a chat |
| Mixer | Keeps game, microphone and apps apart, so you can change each one after the clip |
| Microphone | Noise reduction, push to talk and a sound test |
| Library | Sorts clips by game, with folders, favorites, search and a Trash |
| Video Editor | Several tracks, text, music, pictures, drawings, speed and colors |
| Projects | Edited and compressed clips are saved by themselves, in the folders `Projects\EDITED` and `Projects\COMPRESSED` |
| Outro and watermark | Edited clips end with a short FastRec outro. A FastRec watermark can be switched on in the video editor |
| Montage | Joins several clips into one video |
| Screenshots | Captures an area, a window or a screen, and copies text out of a picture |
| Photo Editor | Arrows, shapes, blur, text, numbered steps and layers |
| Bookmarks | Mark a moment while you play and find it later |
| Import | Brings clips from Medal, ShadowPlay, OBS, SteelSeries, Outplayed and Game Bar |
| Settings per Game | Other quality for one game than for the rest |
| Storage Limit | Deletes the oldest clips when your limit is reached, if you want. Favorites stay |
| Backups | Brings back names, folders and favorites of your library |

<div align="center">
<img src="docs/images/library.jpg" width="820" alt="The FastRec library with clips of several games">
</div>

---

## How It Works

1. FastRec waits in the tray and keeps the last 30 seconds. You can choose 5 seconds to 30 minutes.
2. Press <kbd>F8</kbd>, in the game or anywhere else.
3. The clip is in your library, in full quality.

The dial on the start page shows the same thing. One turn is the length of your clip. The purple hand is this moment, and the lit marks behind it are the seconds you would keep. A click on the dial saves them too.

If FastRec should record games only, choose **Settings > Clips > What to record > Games**.

---

## Compressing for Discord

No clip is compressed by itself. It stays as it was recorded, and your game does not share the graphics card with a compression.

<div align="center">
<img src="docs/images/compress.jpg" width="820" alt="Compress offers 10, 20, 30 and 50 MB and shows the result before it starts">
</div>

1. Open a clip and press **Compress**.
2. Pick **Keep the quality**, which finds the smallest size at which the clip still looks like the original. Or pick 10, 20, 30 or 50 MB, or type your own size. FastRec shows the resolution, the frame rate and the size you will get.
3. Pick how it is made:
   - **Plays everywhere** makes H.264, which every phone, PC, TV and app can play.
   - **Smallest file** (**Best quality** when you pick a size) makes AV1, which is much smaller, or much sharper at the same size. Older phones and TVs can't play it.
4. Press **Compress and copy**, then paste it into your chat. The compressed clip is also saved under **Projects**.
5. FastRec asks whether to delete the original or keep both.

The clip keeps its resolution. For a size you picked it goes down to 30 FPS first, and gets a smaller picture only where it would be a blur otherwise. An original you delete waits in the Trash first.

<div align="center">
<img src="docs/images/projects.jpg" width="820" alt="The Projects page with edited clips on top and compressed clips below">
</div>

Both are made on the processor, with [x264](https://www.videolan.org/developers/x264.html) and [SVT-AV1](https://gitlab.com/AOMediaCodec/SVT-AV1). That takes longer than on the graphics card and looks much better. It only starts when you press the button.

**Copy** is quicker and made on the graphics card: a clip over 20 MB is copied as a smaller version. Under **Settings > Clips > Size of copied clips** you can choose another size or full size.

---

## Sound

<div align="center">
<img src="docs/images/mixer.jpg" width="820" alt="The mixer of a clip with one slider for the game and one for the microphone">
</div>

With **Separate tracks** on, the game, your microphone and up to four apps each have a track of their own. The mixer of a clip can then keep only the game, only your voice, or make each one louder or quieter, from -30 to +20 dB. Copy, Compress and Save use that mix.

**Test your sound** in the audio settings records you and your PC for six seconds, plays it back and tells you whether your voice can be heard over the game.

<div align="center">
<img src="docs/images/audio.jpg" width="640" alt="Audio settings with a volume in decibels for each source">
</div>

---

## Editors

| Video editor | Photo editor |
|---|---|
| <img src="docs/images/video-editor.jpg" alt="The video editor with a text on the picture and tracks for video, game and microphone"> | <img src="docs/images/photo-editor.jpg" alt="The photo editor with an arrow and a frame drawn on a screenshot"> |
| Cut, split, speed, text, music, pictures, drawings and colors. Your original clip stays as it is, and every edit is kept as a project. | Pen, marker, arrows, shapes, blur, text, steps and layers. You can restore the original at any time. |

---

## Performance

Measured on one gaming laptop on 29 December 2026.

| Measurement | Result |
|---|---:|
| Setup file | **7.5 MB** |
| Space on the disk | **23 MB** |
| Memory of the recorder, window closed | **38 MB** |
| Memory of the window, left alone in the background | **7 MB** |
| Processor while recording at 1080p and 60 FPS | **Under 1%** |
| Lost pictures while recording at 60 FPS | **None** |
| Compressing 1 minute of 1080p to 20 MB | **About 10 s** |

<details>
<summary>How it was tested</summary>

- PC: AMD Ryzen 5 5600H with Radeon graphics, NVIDIA RTX 3050 Laptop, 14 GB of memory, Windows 11 Pro.
- Versions: sizes, processor use and lost pictures are from FastRec 1.4.0. The memory of the window and the time to compress are from builds shortly before it.
- Memory: what Task Manager shows. The recorder was read after half an hour with the microphone on. The replay itself lies in temporary files, which Windows may keep in spare memory.
- Processor: 7 to 10% of one core with something moving on the screen. The processor has 6 cores and 12 threads.
- Lost pictures: test clips were checked for missing pictures. 120 FPS was not measured.
- Compressing: on the NVIDIA card. The AMD graphics of the same PC took about 27 seconds.
- Recording costs a game some FPS, as with every recorder. A test game that was limited by the processor lost 8 to 11%. Your games can lose less or more.

</details>

---

## Installation

| System | File | How |
|---|---|---|
| Windows 10 and 11 (x64) | [`FastRec-Setup-x64.exe`](https://github.com/infinite667/FastRec/releases/latest/download/FastRec-Setup-x64.exe) | Run it. It needs no administrator rights |

All versions are on the [releases page](https://github.com/infinite667/FastRec/releases). Each one has a `.sha256` file with its checksum.

FastRec is not signed, so Windows may show a SmartScreen warning. Choose **More info**, then **Run anyway**.

---

## Keyboard Shortcuts

| Action | Shortcut |
|---|---|
| Save a clip | <kbd>F8</kbd> |
| Mark a moment | <kbd>F9</kbd> |
| Start or stop recording | <kbd>F10</kbd> |
| Take a screenshot of an area, a window or a screen | <kbd>F7</kbd> |
| Take a screenshot at once | <kbd>Ctrl</kbd> + <kbd>F7</kbd> |
| Microphone on or off | <kbd>Ctrl</kbd> + <kbd>M</kbd> |

You can change all of them in the settings.

---

## Games and Anti-Cheat

FastRec records the picture that Windows shows.

- It never reads or changes the memory of a game.
- It loads nothing into a game and draws nothing over it.
- It finds a game by its name, its file and its window.
- Some games, such as League of Legends, keep hotkeys from other programs. While a game is in front, FastRec therefore also checks whether one of your own hotkeys is held down, and no other key.

Every anti-cheat makes its own decisions, so nobody can promise anything for every game.

---

## Privacy and Security

- FastRec has no account, no tracking and no statistics. No clip is ever uploaded.
- It goes online for new versions on GitHub, and for more text languages if you choose to download them.
- An update is installed only if the file matches the checksum on GitHub.
- The moments before a clip wait in memory and in temporary files, which Windows deletes by itself.
- A problem report is a page on GitHub that you see before you post it.

[Privacy](docs/PRIVACY.md) has the details.

---

## Architecture

| Layer | Built with |
|---|---|
| Recorder | A small program of its own that keeps running when the window is closed |
| Capture | Windows Graphics Capture and Direct3D 11 |
| Video | NVENC and Media Foundation, on the graphics card |
| Small clips | x264 and SVT-AV1, on the processor, and dav1d to play AV1 |
| Sound | WASAPI, one track for each source |
| Interface | egui, drawn with Direct3D 11 |
| Library | SQLite |

[Architecture](docs/ARCHITECTURE.md) explains how the parts fit together, and [Design](DESIGN.md) how FastRec should look.

---

## Limitations

- FastRec runs only on Windows. It was tested on Windows 11.
- The files are not signed.
- Clips in full quality are large: about 130 MB for a minute at 1080p and 60 FPS.
- HEVC clips need an extension from the Microsoft Store on some PCs. H.264 and AV1 clips always play in FastRec.
- Compressing a long clip into a small size costs quality.

---

## Building

You need Windows 11, stable [Rust](https://rustup.rs) and the Windows SDK.

```powershell
git clone https://github.com/infinite667/FastRec.git
cd FastRec
cargo build --release --bin fastrec --bin fastrec-recorder
```

[Contributing](CONTRIBUTING.md) explains how to test a change.

---

## Licence

[GPL v3](LICENSE) with [extra terms](NOTICE.md). FastRec is a changed version of [Rewarp](https://github.com/reqonn/Rewarp) by reqonn.

The games, clips and people in the pictures are made up.

---

## Developer

<div align="center">

### Murat Mehmeti

[![GitHub](https://img.shields.io/badge/GITHUB-INFINITE667-181717?style=for-the-badge&logo=github&logoColor=white&labelColor=555555)](https://github.com/infinite667)

</div>
