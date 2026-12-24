<p align="center"><img src="assets/dysk.svg" width="112" alt="The Dysk icon"></p>

# Dysk

See what fills your disk, and fly through it.

Dysk is a native disk usage explorer for macOS and Linux, written in Rust with
[GPUI](https://gpui.rs). The open folder is a 3D pie: the inner ring holds its largest items, the
outer ring what is inside them. Click a slice and it opens up into the next pie.

- **Fast.** Folders are read in parallel; the pie grows while the scan runs.
- **Small.** Memory goes to the few things that matter: a disk with 2.3 million files takes about
  65 MB plus the window's own frame buffers. When nothing moves, nothing is drawn.
- **Honest.** Sizes are what files occupy on disk. Hard links and APFS clones count once, symlinks
  and other disks are left out, and folders that could not be read are reported.

<p align="center">
  <img src="docs/pie.png" width="49%" alt="A folder as a 3D pie, with its items listed beside it">
  <img src="docs/dive.png" width="49%" alt="A slice opening into the next pie">
</p>

## Install

Get the package for your computer from the
[latest release](https://github.com/ausdavoud/dysk/releases/latest).

**Debian 13 or newer**: `amd64` is for Intel and AMD, `arm64` for ARM.

```sh
sudo apt install ./dysk_*.deb
```

**macOS**: `arm64` is for Apple silicon, `x86_64` for Intel. Unzip it and move Dysk to Applications.
The app is not notarized by Apple, so macOS blocks the first launch; allow it under System
Settings → Privacy & Security → Open Anyway.

This is not the [`dysk` command](https://github.com/Canop/dysk) that lists filesystems in a
terminal. The two are unrelated but share a command name, so installing both can hide one.

## Use

| | |
|---|---|
| Click a slice or row, `→`, `Enter` | Open it |
| Click the middle, `←`, `Esc` | Back out |
| `↑` `↓` | Move through the list |
| Drag the pie | Turn and tilt it |
| `⌘E` / `Ctrl E` | Show in the file manager |
| `⌘R` / `Ctrl R` | Rescan |
| `⌘O` / `Ctrl O` | Choose a folder |

`dysk <folder>` scans a folder right away. Dysk only reads; it never deletes anything.

On macOS some folders stay locked until you allow Dysk under System Settings → Privacy &
Security → Full Disk Access.

## Build

Needs Rust 1.100 or newer.

**macOS**: `packaging/macos.sh` builds `target/Dysk.app`. The Command Line Tools are enough.

**Debian**:

```sh
sudo apt install build-essential pkg-config libfontconfig-dev libfreetype-dev \
  libwayland-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev
cargo install cargo-deb --locked
cargo deb --install
```

It runs on Wayland and X11 and needs a Vulkan driver, which `mesa-vulkan-drivers` provides for
most graphics cards.

## Code

| File | |
|---|---|
| `src/scan.rs` | The parallel walk and the compact tree |
| `src/pie.rs` | The pie: layout, springs, camera, drawing and hit testing |
| `src/app.rs` | The window around it |
| `src/theme.rs` | Light and dark colours |

## Licences

MIT. Inter is under the [SIL Open Font License](assets/fonts/Inter-OFL.txt) and the icons are from
[Lucide](assets/icons/LICENSE) under ISC. The design took cues from
[Lycoris](https://github.com/yappologistic/Lycoris); no code comes from it.
