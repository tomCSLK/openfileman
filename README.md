# openfileman

A fast file manager for Linux desktops, built with GTK 4 and libadwaita in Rust. It finds files instantly, shows two
folders side by side, works entirely from the keyboard and does not freeze when a server is offline.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/main-dark.png">
    <img src="docs/images/main-light.png" alt="openfileman: tabs at the top, sidebar with folder tree, file list and preview of a picture" width="900">
  </picture>
</p>

> **Status: early version.** Expect rough edges, keep backups, and please report what you find.
> The user interface is available in **English and German**. Further languages are welcome, see
> [Translating](CONTRIBUTING.md#translating).

## Features

- **Instant search** (`Ctrl+Shift+F`) across the whole disk while you type, by name or by content (text, PDF, Office),
  with filters for type, size, date and place and a short syntax such as `*.jpg larger:1M modified:2026`.
- **Tabs** at the top of the window, to reorder with the mouse; drop files on a tab to put them into its folder.
- **Split view and folder comparison:** two folders side by side, differences marked and copied with one click.
- **Quick look** with the space bar: pictures, PDF, text and source code, Markdown, Office files, archives, video, music.
- **File operations in the background** with a transfer queue, a progress window, conflict questions, undo and redo, batch renaming,
  templates, compressing and extracting.
- **Trash** with restore, original location and deletion date.
- **Removable drives:** mount, eject, rename and format (FAT32, exFAT, NTFS, ext4). Fixed disks are left alone.
- **Network folders** via SMB, SFTP, WebDAV and FTP. Servers are probed first, so an offline one fails within seconds
  instead of blocking the window. Servers in the local network are found automatically.
- **File dialog for other programs:** browsers and other applications can use openfileman for choosing and saving files, with
  search, thumbnails, preview and quick look (optional, via the desktop portal).
- **Search in the start menu:** the GNOME overview and the Zorin OS start menu find files through openfileman (optional).
- **Instead of "Files" or Nemo:** on GNOME and Zorin OS, openfileman can also take over the start button, the taskbar and the desktop icons,
  on Linux Mint (Cinnamon) the menu entry and the pinned panel icon of Nemo
  (optional, switched back with one click).
- **Three views** (details, list, icons) with thumbnails, a folder tree and a preview pane, light and dark.

| Instant search | Folder comparison |
|---|---|
| ![Search results for "hiking" with filters by type, place and date](docs/images/search.png) | ![Two folders side by side, each file marked as equal, newer or only on one side](docs/images/compare.png) |
| **Quick look** | **Icon view** |
| ![A PDF page in the quick look window](docs/images/quick-look.png) | ![Pictures as thumbnails with a preview pane](docs/images/icons.png) |

## Installation

openfileman is made for **Ubuntu 24.04 or newer, Debian 13 or newer** and systems based on them (developed on
Zorin OS 18, GNOME on Wayland), 64-bit Intel/AMD. It needs GTK 4.14 and libadwaita 1.5 or newer.

Download the `.deb` from the [latest release](https://github.com/tomCSLK/openfileman/releases/latest) and install it with `apt`,
which also fetches what it needs:

```sh
sha256sum -c SHA256SUMS
sudo apt install ./openfileman_0.6.3-1_amd64.deb
```

### Build it yourself

```sh
sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev libgtksourceview-5-dev
cargo install cargo-deb
cargo deb -p dm-app
sudo apt install ./target/debian/openfileman_*.deb
```

This needs a current stable [Rust toolchain](https://rustup.rs) (edition 2024). To run it without installing:
`cargo run --release -p dm-app -- ~/Documents`. Thumbnails, PDF pages and text from PDF files then need `bubblewrap` and
`poppler-utils`; renaming exFAT drives needs `exfatprogs`, network folders need `gvfs-backends`, video and music `libgtk-4-media-gstreamer`.

Ubuntu 24.04 lets only programs with an AppArmor profile create such a sandbox. The package brings that profile
(`/etc/apparmor.d/openfileman`), so thumbnails, PDF pages, 7z and RAR work there as well; the CI checks this on a stock
Ubuntu 24.04. A copy started from the build folder is not covered by the profile and says that the system does not allow the
sandbox. openfileman is also being tested on Linux Mint 27 (Cinnamon).
Other newer Ubuntu versions and Debian have not been tested yet.

openfileman becomes the default file manager only if you choose so in its settings (`Ctrl+,`), and can be switched back
there. The same page has switches for using openfileman as the file dialog of browsers and other programs, for the file
search in the GNOME overview and the Zorin OS start menu, and for replacing "Files" (or Nemo on Linux Mint) everywhere else. Before you uninstall openfileman, switch back there.

### Language

openfileman follows the language of the system and falls back to English. You can choose another one in the settings (`Ctrl+,`,
“General”); it takes effect after a restart, for which there is a button next to it. Dates, numbers and the order of names follow the
region of the system, not the language.

## Keyboard

| Keys | Action |
|---|---|
| `Space` | Quick look |
| `Ctrl+Shift+F` / `Ctrl+F` | Search everywhere / filter the folder |
| `Ctrl+L` | Type a path |
| `Ctrl+T` / `Ctrl+Shift+T` | New tab / reopen the closed tab |
| `F3` / `Ctrl+F3` | Split view / compare folders |
| `Shift+F5` / `Shift+F6` | Copy / move to the other side |
| `Ctrl+1`, `Ctrl+2`, `Ctrl+3` | Details, list, icons |
| `F2` | Rename, with several files selected all at once |
| `Ctrl+D` / `Ctrl+M` | Duplicate / create a link |
| `Ctrl+Z` / `Ctrl+Shift+Z` | Undo / redo |
| `Ctrl+?` | All shortcuts |

## Privacy and security

- openfileman has no telemetry and no update check. It connects to network folders you open or have bookmarked. At the
  start it also looks for file servers in the local network (WS-Discovery and mDNS multicast).
- The search index holds names, sizes and dates, not contents. It stays on your computer in `~/.cache/openfileman/` and
  can be turned off in the settings.
- When you sign in to a server, you choose whether the password is forgotten, kept until you log out or kept permanently
  (the default). openfileman leaves it to the desktop's keyring and never writes it to its own files.
- Programs that read files for thumbnails, PDF pages and text from PDF files run in a sandbox (`bubblewrap`) without network and without
  access to your home folder.

Please report vulnerabilities as described in [`SECURITY.md`](SECURITY.md).

## Development

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

`crates/dm-core` holds everything without a user interface (reading folders, file operations, search, network),
`crates/dm-app` the GTK application, `crates/dm-i18n` and `locales/` the texts. See [`CONTRIBUTING.md`](CONTRIBUTING.md) and the [changelog](CHANGELOG.md). The
planning files `PLAN.md` and `CLAUDE.md` are in German. Large parts of openfileman are written with the help of an AI
assistant (Claude).

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. The licenses of the Rust crates built into the
program are listed in [`THIRD-PARTY-LICENSES.txt`](THIRD-PARTY-LICENSES.txt).
