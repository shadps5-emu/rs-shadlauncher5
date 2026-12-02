<!--
SPDX-FileCopyrightText: 2026 rs-shadLauncher4 Project
SPDX-License-Identifier: GPL-2.0-or-later
-->

<p align="center">
  <img src="src/assets/icon.png" alt="rs-shadLauncher4 icon" width="256" height="256">
</p>

An egui-based game launcher for the shadPS5 emulator. This launcher helps you efficiently manage your PS4 library, and their compatibility statuses according to the [compatibility repo](https://github.com/shadps4-compatibility/shadps4-game-compatibility). You can launch your titles with either default or custom configurations. The launcher is written in Rust, so it's designed to be fast. Your game metadata are stored locally in a sqlite file.

---
## Features

- **Game List:** See your games in a table like format. Grid view coming soon. You can search by title ID or title, by category (Demo, TV, etc), and also make your own folders which you can add any game you want.
- **PKG Install** - Coming soon.
- **ZArchive (.zar) Support** - Coming soon.
- **Trophy Viewer** - Coming soon.
- **DLC Viewer** - Coming soon.
- **SFO Viewer** - Coming soon.
- **npbind.dat Viewer** - Coming soon.
- **Cheats & Patches** - Coming soon.
- **Game Compatibility** - View title compatibility reports, or you can submit one.
- **Crypto Key Manager** - Coming soon.
- **Network Host Overrides** - Coming soon.
- **User Accounts** - Coming soon.
- **Controls Configuration** - Coming soon.
- **Hotkeys** - Coming soon.
- **Per-Game Custom Configuration** - You can create custom configurations (settings) for each title and launch it with that.
- **Game Data Cleanup** - Coming soon.
- **Metadata Cache** - Coming soon.
- **Desktop Shortcuts** - Coming soon.
- **Settings** - General, Frontend, Graphics, User, Input, Network, Paths, Log, Debug, Experimental
- **Version Manager & Changelog** - Launch your titles with releases, pre-releases or custom shadPS4 forks.
- **Update Checker** - You can update the launcher from the launcher.
- **Logging** - View title log from the launcher, and makes it easy to submit reports
- **UI Customization** - Choose themes, background title music, background and icon for each title (if applicable), language support coming soon.


# Clone the repository
Install Git first if it is missing. On Windows, use [Git for Windows](https://git-scm.com/install/windows).

```sh
git clone --recursive https://github.com/thethunderturner/rs-shadlauncher5.git
cd rs-shadlauncher5

# If you cloned without --recursive:
git submodule update --init --recursive
```

# Build on Linux
## Arch Linux
### Installation

```sh
sudo pacman -S --needed base-devel git cmake rustup alsa-lib openal \
  libx11 libxext libxrandr libxcursor libxfixes libxi libxss libxtst libxkbcommon wayland
rustup default stable
```

## Ubuntu
### Installation

```sh
sudo apt update
sudo apt install build-essential git curl cmake pkg-config \
  libasound2-dev libopenal1 libx11-dev libxext-dev libxrandr-dev \
  libxcursor-dev libxfixes-dev libxi-dev libxss-dev libxtst-dev \
  libxkbcommon-dev libwayland-dev

curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
. "$HOME/.cargo/env"
```

## Build and run
From the repository directory, run `cargo build --release --locked` to build or
`cargo run --release --locked` to build and open the launcher. The executable is
`target/release/rs-shadLauncher4`.

# Build on Windows
## Installation
1. Install the [Visual Studio C++ Build Tools](https://rust-lang.github.io/rustup/installation/windows-msvc.html) with the **Desktop development with C++** workload and a Windows SDK.
2. Install [CMake](https://cmake.org/download/) and add it to your `PATH` during installation.
3. Install [Rust with rustup](https://rust-lang.org/tools/install/) and select the MSVC toolchain.

## Build and run
Open **Developer PowerShell for Visual Studio** and change to the repository
directory. On x64 Windows, run `rustup default stable-x86_64-pc-windows-msvc` to
select the stable MSVC toolchain. Then run `cargo build --release --locked` to build or
`cargo run --release --locked` to build and open the launcher. The executable is
`target\release\rs-shadLauncher4.exe`.
