<p align="center"><a href="https://nj-burrito.github.io/Open-Camera/"><img src="docs/hero.gif" alt="A webcam tries on a hat, glasses and a moustache; the doorbell rings and it holds up a card saying Open Camera is paused; then the real app" width="820"></a></p>

<a href="https://nj-burrito.github.io/"><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/signature/nj-signature-dark.gif">
  <img src="docs/signature/nj-signature-light.gif" alt="Nader Alzghoul's signature" width="360">
</picture></a>

# Open Camera

Free webcam effects for Windows, written in Rust. Hats, glasses, rooms, light and colour on your live picture, for calls, streams and recordings.

**[Website](https://nj-burrito.github.io/Open-Camera/)** · **[Download](https://github.com/NJ-Burrito/Open-Camera/releases/latest)** · [Report a problem](https://github.com/NJ-Burrito/Open-Camera/issues)

![The Open Camera window with a hat, glasses and a sunset room on an invented person](docs/shots/main.png)

## What it does

- **253 effects** in six groups (Face, Colour, Style, Head, Room, Shape), with tags and search. Several at once, each with its own strength.
- **Hide me:** one press, and everybody sees a "paused" card instead of you.
- **Sources:** webcams, picture files and screens, one live at a time. It also lists which programs are taking the picture.
- **Your picture stays on your PC.** Face tracking runs on the processor, drawing on the graphics card.
- Size, crop, zoom, frame rate, and light and colour by hand or automatic. Before and after on one line.
- Recording with the webcam's sound, photos, global shortcuts, a mini window.
- Your own `.cube` LUTs, pictures and effect packs.
- About 133 MB of memory in the demo at 1080p60 with four effects on (not a measurement of your webcam).

## Start

1. Download the zip and open `Open Camera.exe`.
2. Press **Start camera**. The first time, Windows asks permission to install the camera.
3. In your call or browser, choose the camera named **Open Camera**.

The program is not code-signed, so Windows may warn you the first time.

## Good to know

- It is a software camera and says so. Apps and sites that refuse software cameras will refuse it.
- Read successfully by Chrome, Edge and ffmpeg. **Not tested yet:** OBS, Zoom, Teams, Windows 10.
- "Hide me" for one program alone is built and tested in parts, but has not been tried in a real call yet. It works for programs that use the DirectShow camera.
- It decides what *its own* camera sends. It does not block other programs from opening your real webcam.
- Two sources on screen at once, and a single window as a source, are not built.

## Build

Rust stable (MSVC) and the Microsoft C++ Build Tools. In `rust/`, in this order, because the program carries the camera files inside it:

```powershell
cargo build --release -p vcam-source
cargo build --release -p vcam-dshow
cargo build --release -p vcam-dshow --target i686-pc-windows-msvc
cargo build --release -p camera-workbench
cargo test --workspace
```

Effect packs: [rust/docs/effect-pack-v1.md](rust/docs/effect-pack-v1.md).

## Licence

[MIT](rust/LICENSE-MIT). Third-party parts keep their own licences: [rust/THIRD_PARTY.md](rust/THIRD_PARTY.md). The interface is set in [NJ-Font](https://nj-burrito.github.io/NJ-Font/) (SIL Open Font License).

Open Camera uses no Snap code, lenses, models or branding, and is not made by or connected to Snap Inc.
