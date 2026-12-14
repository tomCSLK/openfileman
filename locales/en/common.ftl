# Texts used in several places. German (locales/de) is the source language.
# Syntax (Fluent): https://projectfluent.org/fluent/guide/
# The program fills in { $n } and other values in curly brackets. Every text is on one line, only plurals need more.

count-files =
    { $n ->
        [one] { $n } file
       *[other] { $n } files
    }
# One million and more, $millions is e.g. "1.3"
count-files-millions = { $millions } million files
action-close = Close (Esc)
# Shown below a setting and where thumbnails are missing
sandbox-blocked = The system does not allow the sandbox (bubblewrap).
# $name: application, $error: message from the system
launch-failed = “{ $name }” could not be started: { $error }

# Notes next to the state of the index
index-note-no-network = no network drives connected
index-note-network-timeout = network drives: reading stopped after 2 min

# Number of entries in a folder
count-items =
    { $n ->
        [one] { $n } item
       *[other] { $n } items
    }

## Commands, in menus, bars and dialogs

action-open = Open
action-open-with = Open with
action-open-with-more = Open with…
action-open-tab = Open in new tab
action-open-terminal = Open in terminal
action-other-app = Other application, change default…
action-run = Run
action-run-terminal = Run in terminal
action-cut = Cut
action-copy = Copy
action-paste = Paste
action-rename = Rename
action-rename-more = Rename…
action-delete = Delete
action-delete-forever = Delete permanently
action-delete-forever-more = Delete permanently…
action-restore = Restore
action-empty-trash = Empty trash…
action-extract = Extract
action-extract-here = Extract here
action-extract-to = Extract to…
action-compress = Compress…
action-duplicate = Duplicate
action-link = Create link
action-copy-path = Copy path
action-copy-other = Copy to other pane
action-quick-look = Quick look
action-properties = Properties
action-new-tab = New tab
action-restore-tab = Reopen closed tab
action-new-window = New window
action-compare = Compare folders
action-connect-server = Connect to server…
action-connect = Connect
action-keep = Keep in sidebar
action-shortcuts = Keyboard shortcuts
action-cancel = Cancel
action-dismiss = Close
action-retry = Try again

## Places

place-home = Home folder
place-computer = Computer
place-recent = Recently used
place-trash = Trash
# Share on a server, e.g. "photos on nas"
place-share = { $share } on { $host }

## Columns and properties

field-name = Name
field-origin = Original location
field-deleted = Deleted
field-modified = Modified
field-size = Size
field-type = Type
field-compare = Comparison
field-content = Contents
field-dimensions = Dimensions
field-created = Created
field-place = Location
field-target = Target
field-rights = Permissions

## File types (filter)

kind-all = All file types
kind-folders = Folders
kind-images = Images
kind-documents = Documents
kind-audio = Audio
kind-video = Videos
kind-archives = Archives

## Dates

date-today = Today { $time }
date-yesterday = Yesterday { $time }

## Keys (in menus, hints and the overview of keyboard shortcuts); names without spaces

key-ctrl = Ctrl
key-shift = Shift
key-space = Space
key-backspace = Backspace
key-home = Home
key-page-up = PgUp
key-page-down = PgDn
key-delete = Del
key-menu = Menu
key-comma = Comma
key-middle-click = Middle-click
# Holding Alt while dropping something
key-alt-drop = Alt while dropping

## Programs and terminal

# $name: program
launch-started = “{ $name }” started
# $why: launch-code or the signal
launch-ended = “{ $name }” ended with an error ({ $why }) – for its output use “Run in terminal”
launch-code = code { $code }
launch-no-terminal = No terminal found
launch-terminal-failed = The terminal could not be started: { $error }
# Shown in the terminal below the output of the program; do not use percent signs
launch-terminal-done = [Ended with code { $code }. Press Enter to close this window.]

## Network

# $why: one of the following texts
net-state = “{ $host }”: { $why }
net-unknown-host = not found (unknown name)
net-refused = reachable, but the service does not respond (connection refused)
net-timeout = not reachable – gave up after { $seconds } s
net-other = not reachable ({ $error })
net-unreachable = not reachable
net-stalled = “{ $host }” has not responded for { $seconds } s
net-cancelled = Connecting cancelled
net-failed = Could not connect to “{ $host }”: { $error }
