**English** · [العربية](README.ar.md)

<p align="center"><img src="docs/readme/en/cover.png" alt="The FlixRAR window with an open archive" width="860"></p>

<h1 align="center">FlixRAR</h1>
<p align="center"><b>Your archives, made simple.</b><br>Opens archives and ISO images and compresses your files, straight from the right-click menu.</p>

<div align="center">

| 21 formats | Windows 10 and 11 | AES-256 | No ads |
|:---:|:---:|:---:|:---:|
| ZIP, RAR, 7Z, ISO and more | right-click menus on both | ZIP and 7Z with a password | no account, nothing collected |

[![Version](https://img.shields.io/github/v/release/Sattout-Flix/FlixRAR?style=for-the-badge&label=Version&color=ff7a00&labelColor=11141c)](https://github.com/Sattout-Flix/FlixRAR/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Sattout-Flix/FlixRAR/total?style=for-the-badge&label=Downloads&color=ff7a00&labelColor=11141c)](https://github.com/Sattout-Flix/FlixRAR/releases)
![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-ff7a00?style=for-the-badge&labelColor=11141c)
[![License](https://img.shields.io/badge/License-GPL--3.0-ff7a00?style=for-the-badge&labelColor=11141c)](LICENSE)

### [⬇ Download FlixRAR-windows-x64-setup.exe](https://github.com/Sattout-Flix/FlixRAR/releases/latest/download/FlixRAR-windows-x64-setup.exe)

[🌐 FlixRAR website](https://sattout-flix.github.io/FlixRAR/en/)

[Right-click](#right-click) · [Formats](#formats) · [Features](#features) · [Install](#install) · [Privacy](#privacy) · [Build](#build-it-yourself)

</div>

> [!IMPORTANT]
> Download FlixRAR only from this repository's [Releases](https://github.com/Sattout-Flix/FlixRAR/releases). The setup is not signed with a paid certificate, so Windows SmartScreen may say it doesn't know it: *More info*, then *Run anyway*.

## Right-click

**On any file or folder:** *Add to archive…*, *Add to "name.zip"*, *Compress to "name.zip" and email*, *Compress and email…*

Archives also get the extract and test commands. **Drag** with the right button onto a folder and the FlixRAR commands are in that menu too.

On Windows 11 the setup adds FlixRAR to the main menu, which asks for administrator rights once. Without them it stays under *Show more options*.

## Formats

| Format | Open and extract | Create | Password |
|---|:---:|:---:|:---:|
| ZIP, ZIPX | Yes | Yes | Create and open |
| 7Z | Yes | Yes | Create and open |
| RAR | Yes | Only with WinRAR installed | Open |
| TAR, TAR.GZ, TAR.ZST | Yes | Yes | |
| TAR.XZ, TAR.BZ2, CAB | Yes | No | |
| GZ, ZST, XZ, BZ2 | Yes | No | |
| ARJ, LZH, UUE, LZ, TAR.LZ, Z, TAR.Z | Yes | No | |
| ISO (UDF, Joliet, ISO 9660) | Yes | No | |

RAR is a proprietary format and FlixRAR cannot create it by itself. If WinRAR is installed, FlixRAR finds its `Rar.exe` by itself, and can then also add a recovery record, make self-extracting files and repair damaged RAR archives.

## Features

- **Opens your archives** on a double press, and gives them its icon. Setup and *Settings* have a switch for it.
- **Your choice in *Settings***: every file type it opens, every line of the right-click menu, the shortcuts, and the usual format, compression and folders.
- **Browse your computer** in the same window: folders, drives and the archives in them.
- **Open a file from inside** an archive without extracting it, with a preview of text and pictures beside the list.
- **Change archives**: add, rename and delete files in them, or convert them to another format.
- **Details and comments**: read or write an archive's comment, and see its size, parts and protection.
- **Virus scan** of an archive with the Microsoft Defender on your computer, and file types you can keep from being extracted.
- **Smart extract** makes a folder only when it is needed.
- **Never replaces a file without asking**, and then only by a whole one: a cancel or a damaged archive leaves the old file as it was.
- **Image viewer** for pictures inside an archive, without extracting.
- **ISO images**: browse, extract, or mount as a Windows drive.
- **Drag and drop**: files out of an archive into any folder, and into it to add them.
- **Split archives** into parts, and open one from any of its parts: `.part1.rar`, `.r00`, `.001` and `.z01`.
- **Protection** against path traversal, with warnings for zip bombs and disguised names.

<p align="center"><img src="docs/readme/en/light.png" alt="The light theme" width="860"></p>
<p align="center"><img src="docs/readme/en/start.png" alt="Browsing a folder" width="860"></p>

## Install

1. Download the [setup](https://github.com/Sattout-Flix/FlixRAR/releases/latest/download/FlixRAR-windows-x64-setup.exe) and open it.
2. Choose the language and folder, then install.

FlixRAR looks for new versions in this repository; update from *Settings*.

## Privacy

No account, no ads, nothing collected. It connects only to github.com, to look for updates and download them.

## Build it yourself

You need Rust, [NSIS](https://nsis.sourceforge.io) and the Windows SDK.

```powershell
cargo build --release -p flixrar-cli -p flixrar-shell
cargo build --release --manifest-path crates/flixrar-ui/Cargo.toml
./scripts/build-shell-package.ps1
./scripts/build-setup.ps1
```

## Thanks

Some parts are under the MIT license ([LICENSE-MIT](LICENSE-MIT)). The Archivo font is by [Omnibus-Type](https://github.com/Omnibus-Type/Archivo) (OFL-1.1). RAR extraction uses the UnRAR library.

Something broken, or an idea? [Tell us](https://github.com/Sattout-Flix/FlixRAR/issues).

## License

[GPL-3.0](LICENSE), with the permission in [NOTICE](NOTICE.md) to link UnRAR. FlixRAR is not affiliated with WinRAR or Microsoft.
