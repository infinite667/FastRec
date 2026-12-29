<div align="center">

<img src="assets/logo/fastrec-app-icon.svg" alt="" width="88" />

# FastRec

**Press F8 and keep what just happened: in a game, on a call, anywhere on your screen.**<br />
A light clipper for Windows, written in Rust. No account. No overlay. No uploads.

[Download](https://github.com/infinite667/FastRec/releases/latest) · [Report a problem](https://github.com/infinite667/FastRec/issues) · [Privacy](docs/PRIVACY.md)

<img src="docs/images/home.jpg" alt="FastRec's home page: a stopwatch dial with the seconds a clip would have, laid over the latest clip" width="100%" />

</div>

## The dial

One turn is the length of your clip. The purple hand is this moment, and the lit marks
behind it are the seconds you would keep if you pressed <kbd>F8</kbd> now. Click the dial and it
does the same.

## What it does

- **Clips after the fact:** the last 15 seconds to 30 minutes, or a recording from start to stop
- **Games and everything else:** leave the game for a Discord call or the browser, and FastRec records the screen you are on. Go back, and it records the game
- **Up to 4K at 60 fps:** 720p, 1080p, 1440p, 4K or what your screen has, with 30, 60 or 120 fps
- **Fits Discord:** new clips are compressed to 20 MB right after you save them. Or pick 10, 50 or 100 MB, or keep the full size
- **Light:** your graphics card does the recording. Close the window, and only a small recorder stays. The replay keeps 24 MB in memory and the rest in temporary files
- **Library:** sorted by game, with folders, favorites, search and a Trash
- **Player and editor:** trim, several tracks, text, music, pictures, drawings, speed and colors
- **Screenshots:** <kbd>F7</kbd> for an area, a window or a screen, with a photo editor and copy text
- **A mixer for each clip:** game, microphone and up to four apps stay on tracks of their own. Keep only one of them, or make each louder or quieter from -30 to +20 dB
- **Sound test:** hear how loud you are next to your game before you clip
- **Updates itself** from the releases on this page, after checking the file against its checksum

FastRec records the picture that Windows shows. It never reads a game's memory, loads
nothing into it and draws nothing over it. Every anti-cheat makes its own decisions
though, so nobody can promise anything for every game.

<img src="docs/images/library.jpg" alt="The library" width="100%" />

<sub>The clips in the pictures are made up.</sub>

## Install

Download **[FastRec-Setup-x64.exe](https://github.com/infinite667/FastRec/releases/latest/download/FastRec-Setup-x64.exe)**
and run it. It does not need administrator rights.

> [!NOTE]
> FastRec is not signed yet, so Windows may show a warning: choose **More info**, then
> **Run anyway**. Each release lists the SHA-256 of its file.

## Keys

| Key | What it does |
| :---: | --- |
| <kbd>F8</kbd> | Save a clip |
| <kbd>F9</kbd> | Mark a moment |
| <kbd>F10</kbd> | Start or stop recording |
| <kbd>F7</kbd> | Open the snipping tool |
| <kbd>Ctrl</kbd> + <kbd>F7</kbd> | Take a screenshot at once |
| <kbd>Ctrl</kbd> + <kbd>M</kbd> | Microphone on or off |

All of them can be changed in the settings.

## Only games, please

Out of the box, FastRec keeps the last seconds of your screen in memory and in temporary
files when no game is in front. Those files delete themselves, and nothing becomes a clip
until you press the key. If you would rather record games only,
choose **Settings > Clips > What to record > Games**.

## Where it comes from

FastRec is a **changed version of [Rewarp](https://github.com/reqonn/Rewarp) by reqonn**, based on Rewarp
2.5.6. The recorder, the library and the editors are Rewarp's work, and FastRec would not
exist without them. Rewarp is inspired by [Rewind](https://github.com/BioBuch/Rewind) by BioBuch and has
parts of it. FastRec is a separate project: please report its bugs here, not there.

New in FastRec: recording that follows you to any window, the dial and the whole look, copies
that fit Discord, updates that install themselves, and smaller clips by default.

## Build it

See [CONTRIBUTING.md](CONTRIBUTING.md). [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) shows how the parts fit
together, [DESIGN.md](DESIGN.md) what it should look like.

## License

[GPL v3](LICENSE) with the [extra terms](NOTICE.md) of Rewarp: keep the credit, say that it is
changed, use your own name and logo.
