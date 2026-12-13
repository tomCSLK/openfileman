# Changelog

All notable changes to this project will be documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). There is no public release yet; the versions below were
test packages.

## [Unreleased]

### Added

- README with screenshots, security policy, contribution guide, list of third-party licenses and CI.
- AppArmor profile in the package, so thumbnails, PDF pages, 7z and RAR work on Ubuntu 24.04 without changing the system.

### Changed

- New application icon: a folder with an "o".
- The search by content reads PDF files in the sandbox as well.

### Fixed

- If the system does not allow the sandbox, openfileman says so instead of "The archive is empty", and thumbnails appear as
  soon as the sandbox works again.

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
