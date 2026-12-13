# Security policy

## Supported versions

Security fixes go into the next release; only the latest release is supported.

Dependencies are checked against the RustSec advisory database (`cargo deny`, rules in `deny.toml`) on every change and every
week.

## Reporting a vulnerability

Please report vulnerabilities **privately** and not as a public issue:

1. Open the [Security tab](https://github.com/tomCSLK/openfileman/security) of the repository.
2. Choose **Report a vulnerability** and describe the problem.

Helpful details: the affected version, the distribution, how to reproduce it, what an attacker can achieve and under which
conditions (for example: a crafted file or archive, a server that answers wrongly, another local user). Please do not attach
private files; build a small example that shows the problem.

openfileman is maintained in spare time. You will get an answer as soon as possible; once a fix is released, the advisory is
published and you are credited if you want.

## Scope

In scope: reading files for preview, quick look and search (archives, Office files, Markdown, EXIF data, text), extracting
archives (paths outside the target folder, links), the sandbox for external programs, file operations, the handling of
answers from servers found in the network, the D-Bus interface `org.freedesktop.FileManager1` and the Debian package.

Known and documented, not vulnerabilities in themselves:

- PDF pages, thumbnails and the contents of some archives are read by programs of the system (`poppler-utils`, the installed
  thumbnailers, `7z`) in a `bubblewrap` sandbox without network and without access to the home folder. Pictures shown in full
  size, video and music are decoded inside openfileman by the libraries of the system (gdk-pixbuf, GStreamer).
- The search by content reads the text of PDF files with `pdftotext` (`poppler-utils`), which does not run in the sandbox yet.
- The search index in `~/.cache/openfileman/` contains the names of files on the disk that the user can read.
- At the start openfileman looks for file servers in the local network by multicast. The names shown come from the devices
  themselves and are not verified; nothing is sent to a server before the user opens it.
