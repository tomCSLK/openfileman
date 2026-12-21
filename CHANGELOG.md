# Changelog

All notable changes to this project will be documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). 0.4.0 is the first public release; the versions
before it were test packages.

## [Unreleased]

## [0.6.3] - 2026-12-21

### Added

- On Linux Mint (Cinnamon), openfileman can replace Nemo in the menu and at the pinned panel icon, see Settings > General. Nemo stays
  installed and still shows the desktop icons.

### Changed

- The settings name the file manager that is really meant ("Files" or "Nemo") instead of always "Files".
- The switch for the search in the start menu is only shown on desktops that have such a search.
- Built-in drives listed in `/etc/fstab` look like the system drive in the sidebar, without a way to unmount them. Internal drives
  mounted by hand can still be unmounted.

### Fixed

- "Show in folder" on Linux Mint no longer extracts an archive instead of showing it.
- `openfileman FILE` ended without a window if openfileman was not running yet.
- openfileman no longer crashes when the session bus goes away, for example at the end of a session.
- "Open in terminal" finds the terminal on Linux Mint: the one chosen in the Cinnamon settings, otherwise the system's default terminal
  (`x-terminal-emulator`). Mint's own terminal `velocitty` is supported.

## [0.6.2] - 2026-12-18

### Added

- Drag a tab out of the window to open it in a new window, like in a browser. History, view, sorting and a split view come along.
  Dropping it on the tab bar of another openfileman window moves it there. The only tab of a window stays put.

### Changed

- A new tab (+ or Ctrl+T) opens the start folder from the settings, like a new window, instead of the folder of the current tab.
  The setting is now called "Open new windows and tabs with".
- A tab restored with Ctrl+Shift+T keeps the view of each of its panes.

## [0.6.1] - 2026-12-15

### Fixed

- After renaming a file, or when another program changed it, the list sometimes kept showing the old name, size or date until it was
  reloaded.
- A click on an empty part of the file list now clears the selection, as in other file managers.

## [0.6.0] - 2026-12-15

### Added

- openfileman can be the file dialog of the whole system: browsers and other programs then use it for choosing, uploading and saving files
  and for choosing folders. It has the folder tree, a search across the folder or the whole computer, thumbnails, a preview and the quick
  look (space bar), and it lists the folders that are open in openfileman. When saving, it says at once if the file already exists and offers
  a free name. Turn it on in Settings > General ("File chooser for the whole system"); making openfileman the default file manager turns it
  on as well. Programs that bring their own dialog are not affected.
- openfileman can find the files in the GNOME overview and in the start menu of Zorin OS, in place of "Files". Results come from the search
  index: your own files first, then other drives, no system folders. Folders open in openfileman, files with their application, programs are
  only shown in their folder, and "more results" opens the search with the same text. Turn it on in Settings > General ("Search in the start
  menu"); making openfileman the default file manager turns it on as well.
- openfileman can replace "Files" completely: the start button, the taskbar, the USB icon and the desktop icons of Zorin OS then use it as
  well. Renaming, dragging, pasting, deleting and undo on the desktop run through openfileman, with its questions and its progress window;
  the space bar opens the quick look in a window of its own. Opening an archive from another program extracts it. The switch is in
  Settings > General and takes effect at once, in both directions.

### Changed

- The buttons of the "choose folder" dialog are now at the bottom right.

### Fixed

- Messages that contain "&", for example in a file name, were shown empty.
- Long error messages in the progress window were cut off at the bottom.

## [0.5.2] - 2026-12-14

### Added

- Format removable drives: right-click a drive in the sidebar and choose "Format…". FAT32, exFAT, NTFS and ext4 are available; a drive with
  several partitions can be set up again as a whole. openfileman asks before anything is deleted and checks that the drive has not been
  swapped in the meantime. Fixed disks are never offered.
- Removable drives that are empty or not readable now appear in the sidebar, so they can be formatted.

## [0.5.1] - 2026-12-14

### Changed

- A path that is too long for the address bar now starts with "…" instead of being cut off in the middle of a letter. Clicking "…" shows
  the full path as text.
- Column headers are easier to read and stand exactly above their values; "Size" is aligned to the right like its numbers.
- The selected result in the instant search looks like a selected file in the file list.
- All drop-down arrows look the same.

### Fixed

- Tabs, "+" and window buttons are now on one line, and tab, address and command bar start at the same distance from the edge.
- Light stripes above the tabs and below the command bar, and a dark stripe next to the folder comparison, are gone.
- Long file types and dates no longer run over the frame of the selected row.
- The counters of the folder comparison are flat pills again, and "+ Filter" in the search has its dashed outline and stays in place.
- Various heights and distances: sidebar button, buttons in the preview, drives and found servers in the sidebar, server dialog, status bar.
- No more blue spot in the orange progress bar while a question is waiting.

## [0.5.0] - 2026-12-14

### Added

- The user interface is now available in English as well as German. It follows the language of the system; the settings offer a choice,
  which takes effect after a restart (there is a button for it). Menu entry and package description are in English and German.
- The search filters write their shortcuts in the language of the interface (`type:images`, `larger:1M`, `modified:today`). English and
  German ones work in either language, as before.
- "Show window" in the transfers card brings the progress window back after "In background".

### Changed

- The tabs are now at the very top of the window, next to the window buttons, and the address bar is below them. The active tab blends
  into the address bar, and "+" sits right next to the last tab. The free space beside it moves the window.
- With more tabs than fit, the tab bar always shows the active one.
- Dates, times and numbers follow the region of the system, for example `12/28/2026 10:58 PM` or `28.12.2026 22:58`.
- Names are sorted by the rules of the region: "Äpfel" now stands next to "Apfel" instead of after "Zebra". Names starting with a symbol
  such as `_` come first, then numbers, then letters.
- The quick access tiles in the sidebar use its full width.

### Fixed

- Tabs can be dragged with the mouse to reorder them, and a middle click on a tab closes it. Both were announced before but did nothing.
- In narrow windows, the dialog for renaming several files no longer sticks out of the window, and the list of keyboard shortcuts uses
  one column instead of breaking descriptions letter by letter.
- With a large font, the key hints in the quick look no longer push it out of the window.

## [0.4.1] - 2026-12-13

### Added

- Progress window for copying, moving, compressing and extracting that take longer than a second: a graph of the speed,
  source, target, current file, time left and what remains, or just a bar with "Weniger Details". It answers conflict
  questions, lists waiting transfers, and stays open only to name what went wrong. "Im Hintergrund" or `Esc` closes
  it without stopping the transfer; it can be turned off in the settings.

### Changed

- Progress, pause and cancel react faster on slow drives and network folders.
- Errors name the folder of the file as well, not just its name.

### Fixed

- A waiting transfer disappears from the list as soon as it is cancelled.
- An unreadable folder no longer makes the total size of a transfer wrong.

## [0.4.0] - 2026-12-13

First public release.

### Added

- Own folder dialog for "Entpacken nach …" and the start folder in the settings, instead of the one from GNOME; fully usable by
  keyboard, with "Neuer Ordner".
- Removable drives can be renamed from the context menu of the sidebar (FAT, NTFS, ext4, exFAT). The package now
  installs `exfatprogs` for this.
- The package recommends what RAR archives, HEIC, AVIF, WebP and SVG images and renaming FAT and NTFS drives need.
- `openfileman --version`, a manual page and screenshots in the software description.

### Fixed

- Memory no longer grows with use: space freed after updating the search index goes back to the system right away.

## 0.3.3 - 2026-12-13

### Added

- Screen readers: names for the rows of the sidebar, the file list and the search field, and notices are announced.
- High contrast: full text color, clear lines and selections when the system asks for it.

### Changed

- The window can be made as narrow as 680 px, so it fits on half a screen. Preview, key hints and some columns give way, the
  commands become icons, and the compare bar uses two rows.
- All text follows the text size of the system, and columns grow with it.

### Fixed

- Ctrl+F3 only split the window under Wayland instead of comparing the folders.

## 0.3.2 - 2026-12-13

### Added

- README with screenshots, security policy, contribution guide, list of third-party licenses and CI.
- AppArmor profile in the package, so thumbnails, PDF pages, 7z and RAR work on Ubuntu 24.04 without changing the system.
- Compare folders: subfolders can be included (menu "Genauer"); folders show how many differences they contain, and copying
  puts every file in its place. For files with the same time but different contents openfileman asks which side counts.

### Changed

- New application icon: a folder with an "o".
- The search by content reads PDF files in the sandbox as well.

### Fixed

- If the system does not allow the sandbox, openfileman says so instead of "The archive is empty", and thumbnails appear as
  soon as the sandbox works again.
- Compare folders by content: a file stayed marked as different after it had been copied over.

## 0.3.1 - 2026-12-13

### Added

- Trash: restore, empty, original location and deletion date.
- Duplicate, create link, "New" from the templates folder, redo, and a menu to copy, move or link when dropping with Alt.
- Search everywhere: quick look for results; the places in the filter column open.

### Fixed

- Arrow keys and Tab left the context menu.
- Several "Undo" notices piled up and could undo the wrong step.

## 0.3.0 - 2026-12-12

### Added

- Extracting archives, settings, choice as default file manager, "Show in folder" for other programs, running in the
  background, application icon and software description.

## 0.2.0 to 0.2.4 - 2026-12-12

### Added

- Thumbnails and quick look for pictures, text, source code, Markdown, PDF, archives, Office files, video and music.

## 0.1.0 - 2026-12-11

### Added

- Views, tabs, split view, folder tree, preview, file operations with queue and undo, batch renaming, folder comparison,
  network folders and instant search.

[Unreleased]: https://github.com/tomCSLK/openfileman/compare/v0.6.3...HEAD
[0.6.3]: https://github.com/tomCSLK/openfileman/compare/v0.6.2...v0.6.3
[0.6.2]: https://github.com/tomCSLK/openfileman/compare/v0.6.1...v0.6.2
[0.6.1]: https://github.com/tomCSLK/openfileman/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/tomCSLK/openfileman/compare/v0.5.2...v0.6.0
[0.5.2]: https://github.com/tomCSLK/openfileman/compare/v0.5.1...v0.5.2
[0.5.1]: https://github.com/tomCSLK/openfileman/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/tomCSLK/openfileman/compare/v0.4.1...v0.5.0
[0.4.1]: https://github.com/tomCSLK/openfileman/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/tomCSLK/openfileman/releases/tag/v0.4.0
