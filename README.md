<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="Images/carbonstrap-white.png">
  <img src="Images/carbonstrap-main.png" width="420" alt="CarbonStrap">
</picture>

A fast, dark, native replacement for the standard Roblox bootstrapper on Windows.

[![License][shield-license]][license]
[![Build][shield-build]][actions]
[![Downloads][shield-downloads]][releases]
[![Version][shield-version]][latest]
[![Stars][shield-stars]][stars]

[Website][website] - [Download](#download-and-install) - [Features](#features) - [Building](#building) - [Credits](#credits-and-license)

</div>

> [!CAUTION]
> The only official places to get CarbonStrap are [its website][website] and this repository. Files from anywhere else are not ours.

> [!IMPORTANT]
> CarbonStrap is new and still improving. Bug reports and contributions of any kind are welcome.

<p align="center">
  <img src="Images/settings.png" width="720" alt="The settings window of CarbonStrap">
</p>

## What it does

When you press Play on the Roblox website, a small program called the bootstrapper updates and starts Roblox. CarbonStrap takes over that job and adds the things the standard one does not have. It does not modify the running game.

CarbonStrap is written in Rust and draws its own interface with Direct2D. It is a single exe file and does not need .NET or any other runtime.

## Features

- **Loading screen** - shows every step of a launch as it happens, from checking for updates to starting Roblox
- **Launch styles** - choose from nine built-in looks or make your own in XML with the built-in theme editor
- **Engine settings** - change graphics options such as anti-aliasing and texture quality
- **Fast flag editor** - add, edit, search, import and export your own FastFlags. Roblox ignores most of them in the player, but not in Studio.
- **Deployment** - stay on a certain version of Roblox or Studio, choose a channel, or download any build to a folder. Version names are checked with Roblox before they are used.
- **Mods** - use your own font, older cursors, sounds and emoji, or any file from your mods folder
- **Activity tracking** - see which game and server you are in, and rejoin earlier ones
- **Discord Rich Presence** - show the game you are playing on your Discord profile
- **Custom integrations** - start other programs together with Roblox
- **Roblox Studio** - can be managed and launched as well
- **Translations** - available in many languages

<p align="center">
  <img src="Images/loading.png" width="360" alt="The loading screen of CarbonStrap">
</p>

## Download and install

CarbonStrap needs a 64-bit version of Windows 10 or later. Download `CarbonStrap.exe` from [the website][download] and open it. It installs itself: choose the folder and shortcuts, then you are done.

It is installed for your user account only, without administrator rights. To remove it, use **Installed apps** in the Windows settings.

If Windows shows a SmartScreen warning, the file is not signed or not well known yet. Make sure it came from the website or this repository before you continue.

### Good to know

- Settings from Bloxstrap or Corestrap are not imported. CarbonStrap uses its own folder.
- Anonymous usage statistics are on by default and go to corestrap.app. You can turn them off during setup or later in the settings.
- The help pages that the app links to are written for Corestrap, but most of them apply here too: [FAQ](https://corestrap.app/faq) and [Wiki](https://corestrap.app/wiki).

## Command line

| Option | Effect |
| --- | --- |
| `-settings` | Opens the settings |
| `-player` | Starts Roblox |
| `-studio` | Starts Roblox Studio |
| `-version <name>` | Installs and starts a certain version, like `version-0123456789abcdef` |
| `-channel <name>` | Uses the version of a channel |
| `-uninstall` | Removes CarbonStrap |
| `-quiet` | Shows no windows or questions. Installs the app if it is not installed yet. |

A quiet installation also accepts `-location "C:\Folder\CarbonStrap"`, `-nodesktopshortcut`, `-nostartmenushortcut` and `-noanalytics`.

The setup can run silently with `/S`.

## Building

You need Windows and a current version of [Rust](https://rustup.rs) with the MSVC toolchain.

```powershell
cargo run                          # build and start a debug version
cargo test                         # run the tests
cargo build --release              # create target\release\CarbonStrap.exe
cargo build --features qa          # a version that is installed separately from the normal one
```

To create the exe and the setup together, install [NSIS 3](https://nsis.sourceforge.io) and run:

```powershell
powershell -ExecutionPolicy Bypass -File Scripts\build-release.ps1
```

Both files are placed in `target\release`.

### Where things are

| Path | Contents |
| --- | --- |
| `src` | The code of the app |
| `src/ui` | The interface: controls, windows and launch styles |
| `assets` | Icons, fonts, colours and translations that are built into the app |
| `installer` | The script for the setup |
| `Scripts` | Helpers for building |

## Contributing

Open an [issue][issues] for bugs and ideas, or send a pull request. Please run `cargo test` before you do.

## Credits and license

CarbonStrap is a Rust port of [Corestrap](https://github.com/selvoxel/corestrap), which is based on [Bloxstrap](https://github.com/bloxstraplabs/bloxstrap). The design of the controls follows [WPF UI](https://github.com/lepoco/wpfui). The licenses of these projects and of all libraries are listed in the app under **About**.

CarbonStrap is available under the [GNU General Public License v3.0][license].

CarbonStrap is not affiliated with or endorsed by Roblox Corporation.

[shield-license]: https://img.shields.io/github/license/BudioustheIII/CarbonStrap?style=flat-square
[shield-build]: https://img.shields.io/github/actions/workflow/status/BudioustheIII/CarbonStrap/ci-release.yml?style=flat-square
[shield-downloads]: https://img.shields.io/github/downloads/BudioustheIII/CarbonStrap/latest/total?style=flat-square
[shield-version]: https://img.shields.io/github/v/release/BudioustheIII/CarbonStrap?style=flat-square
[shield-stars]: https://img.shields.io/github/stars/BudioustheIII/CarbonStrap?style=flat-square

[website]: https://itsbud.is-a.dev/CarbonStrap/
[download]: https://itsbud.is-a.dev/CarbonStrap/#download
[license]: https://github.com/BudioustheIII/CarbonStrap/blob/main/LICENSE
[actions]: https://github.com/BudioustheIII/CarbonStrap/actions
[releases]: https://github.com/BudioustheIII/CarbonStrap/releases
[latest]: https://github.com/BudioustheIII/CarbonStrap/releases/latest
[stars]: https://github.com/BudioustheIII/CarbonStrap/stargazers
[issues]: https://github.com/BudioustheIII/CarbonStrap/issues
