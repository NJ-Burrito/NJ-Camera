<p align="center"><a href="https://nj-burrito.github.io/NJ-Camera/"><img src="docs/hero.webp" alt="A webcam tries on a hat, glasses and a moustache; the doorbell rings and it holds up a card saying NJ-Camera is paused; then the real app" width="960"></a></p>

<p align="center"><a href="https://nj-burrito.github.io/"><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/signature/nj-signature-dark.gif">
  <img src="docs/signature/nj-signature-light.gif" alt="Nader Alzghoul's signature" width="380">
</picture></a></p>

<h1 align="center">NJ-Camera</h1>

<p align="center"><b>Dress up your webcam.</b> Free effects for Windows, live in your calls, streams and recordings.<br>
<a href="https://nj-burrito.github.io/NJ-Camera/">Website</a> · <a href="https://github.com/NJ-Burrito/NJ-Camera/releases/latest">Download</a> · <a href="https://github.com/NJ-Burrito/NJ-Camera/issues">Report a problem</a></p>

<p align="center">
  <a href="https://nj-burrito.github.io/NJ-Camera/"><img src="https://img.shields.io/badge/website-nj--burrito.github.io%2FNJ--Camera-F4B63F?labelColor=13100E" alt="website: nj-burrito.github.io/NJ-Camera"></a>
  <a href="https://github.com/NJ-Burrito/NJ-Camera/releases/latest"><img src="https://img.shields.io/github/v/release/NJ-Burrito/NJ-Camera?label=release&color=F4B63F&labelColor=13100E" alt="Latest release"></a>
  <a href="https://github.com/NJ-Burrito/NJ-Camera/actions/workflows/check.yml"><img src="https://github.com/NJ-Burrito/NJ-Camera/actions/workflows/check.yml/badge.svg" alt="check"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-MIT-F4B63F?labelColor=13100E" alt="licence: MIT"></a>
  <img src="https://img.shields.io/badge/Rust-wgpu-F4B63F?labelColor=13100E" alt="Rust: wgpu">
</p>

<table><tr><td width="33%"><img src="docs/readme/wizard.webp" alt="The webcam in a wizard hat and heart glasses"></td><td width="33%"><img src="docs/readme/card.webp" alt="The webcam holding up a card: NJ-Camera is paused"></td><td width="33%"><img src="docs/readme/box.webp" alt="The webcam in an open box"></td></tr></table>

<p align="center"><img src="docs/shots/main.webp" alt="The NJ-Camera window: an invented person with a top hat and round glasses in front of a sunset" width="960"></p>

## 🚀 Start in a minute

1. **[Download the zip](https://github.com/NJ-Burrito/NJ-Camera/releases/latest)** and open `NJ-Camera.exe`.
2. Press **Start camera**. The first time, Windows asks permission to install the camera.
3. In your call or browser, choose the camera named **NJ-Camera**.

> [!NOTE]
> The program is not code-signed, so Windows may warn you the first time.

## ✨ What it does

| | |
|---|---|
| 🎩 **253 effects** | Face, Colour, Style, Head, Room and Shape, with tags and search. Several at once, each with its own strength. |
| 🚪 **Hide me** | One press, and everybody sees a "paused" card instead of you. |
| 👀 **Who is using it** | A list of the programs taking the picture right now. |
| 🔒 **Stays on your PC** | Face tracking and drawing both happen on your computer. The program goes online only when you press **Check for updates**, and then only to GitHub. |
| 🎛️ **Sources** | Webcams, picture files and screens, one live at a time. Crop, zoom, light and colour, by hand or automatic. |
| ⏺️ **Record** | Video with the webcam's sound, photos, global shortcuts and a mini window. |
| 🧩 **Your own** | `.cube` LUTs, PNG and SVG pictures, and effect packs. |
| 🪶 **Light** | About 133 MB of memory in the demo at 1080p60 with four effects on. |

<table>
  <tr>
    <td width="50%"><img src="docs/shots/list.webp" alt="The list of effects"><br>Every effect is shown on your own picture before you pick it</td>
    <td width="50%"><img src="docs/shots/sources.webp" alt="The Sources panel"><br>What comes in, what goes out, and who is using it</td>
  </tr>
</table>

## 📋 Tested, and not yet

| | |
|---|---|
| ✅ Read by | Chrome, Edge, ffmpeg |
| ⏳ Not tried yet | OBS, Zoom, Teams, Windows 10 |
| ⏳ Built, not tried in a real call | hiding from one program alone (for programs that use the DirectShow camera) |
| 🚫 Not built | two sources on screen at once, a single window as a source |

It is a software camera and says so: an app or site that refuses software cameras will refuse this one. It decides what its own camera sends; it does not block other programs from opening your real webcam.

## 🔧 Build

<details>
<summary><b>Rust stable (MSVC) and the Microsoft C++ Build Tools</b></summary>

In `rust/`, in this order, because the program carries the camera files inside it:

```powershell
cargo build --release -p vcam-source
cargo build --release -p vcam-dshow
cargo build --release -p vcam-dshow --target i686-pc-windows-msvc
cargo build --release -p camera-workbench
cargo test --workspace
```

Effect packs: [rust/docs/effect-pack-v1.md](rust/docs/effect-pack-v1.md).

</details>

## ⚖️ Licence

[MIT](LICENSE). Third-party parts keep their own: [rust/THIRD_PARTY.md](rust/THIRD_PARTY.md). Set in [NJ-Font](https://nj-burrito.github.io/NJ-Font/) (SIL OFL). The person in the pictures is invented.

It was called Open Camera until version 0.8. NJ-Camera uses no Snap code, lenses, models or branding, and is not made by or connected to Snap Inc.

## 🧩 More free tools by NJ-Burrito

- 🔤 [NJ-Font](https://nj-burrito.github.io/NJ-Font/): four free Arabic and Latin font families
- 🧪 [QA-Wrap](https://nj-burrito.github.io/QA-Wrap/): writes the bug report from a test session
- 🧰 [NJ-Kit](https://nj-burrito.github.io/NJ-Kit/): a working method in 64 skills
- 📅 [Profile-Wrap](https://nj-burrito.github.io/Profile-Wrap/): plans, writes and checks LinkedIn posts
- 📄 [Business-Wrap](https://nj-burrito.github.io/Business-Wrap/): Arabic and English requirements documents
- 🎯 [NJ-Whip](https://nj-burrito.github.io/NJ-Whip/): an on-screen whip for Windows
- 🚽 [NJ-Flush](https://nj-burrito.github.io/NJ-Flush/): frees RAM, CPU and GPU
- 🗂️ [NJ-Sort](https://nj-burrito.github.io/NJ-Sort/): puts desktop icons back
- 🖼️ [NJ-Wallpaper](https://nj-burrito.github.io/NJ-Wallpaper/): a light live wallpaper
- 🎬 [Story-Wrap](https://nj-burrito.github.io/story-wrap/): Arabic animated story reels
