# File operations, transfers, progress window and their messages (also from dm-core). $what is the subject:
# “report.pdf” in quotes, “3 files” or “5 items”.
quoted-name = “{ $name }”
count-folders =
    { $n ->
        [one] { $n } folder
       *[other] { $n } folders
    }
undo = Undo
redo = Redo
undo-keys = Undo (Ctrl+Z)
password = Password
# Below a shortened list
and-more = … and { $n } more
percent = { $n }%
# “6.0 of 14.3 GB”
part-of = { $part } of { $total }
items-of =
    { $total ->
        [one] { $part } of { $total } item
       *[other] { $part } of { $total } items
    }

## Trash and deleting

trashed =
    { $n ->
        [one] { $what } was moved to trash
       *[other] { $what } were moved to trash
    }
trash-failed = Not everything was moved to trash
trash-not-here = { $what } cannot be moved to trash here (Del or Shift+Del in the folder)
delete-title = Permanently delete { $what }?
delete-body = Permanently deleted files cannot be recovered.
delete-body-no-trash = There is no trash here. Permanently deleted files cannot be recovered.
deleted =
    { $n ->
        [one] { $what } was permanently deleted
       *[other] { $what } were permanently deleted
    }
delete-failed = Not everything was deleted
empty-title = Empty trash?
empty-do = Empty trash
empty-body =
    { $n ->
        [one] { $n } item will be permanently deleted. This cannot be undone.
       *[other] { $n } items will be permanently deleted. This cannot be undone.
    }
empty-body-size =
    { $n ->
        [one] { $n } item ({ $size }) will be permanently deleted. This cannot be undone.
       *[other] { $n } items ({ $size }) will be permanently deleted. This cannot be undone.
    }
empty-already = The trash is already empty
empty-cancelled = Emptying cancelled
empty-done = Trash emptied
restore-cancelled = Restoring cancelled
restore-nothing = Nothing restored
# $place: the original folder
restored-to = { $what } is back in “{ $place }”
restored = { $what } restored
restore-failed = Not everything could be restored

## Undo and redo

undo-nothing = Nothing to undo
redo-nothing = Nothing to redo
undo-failed = Undo was not fully possible
redo-failed = Redo was not fully possible
undo-trash =
    { $n ->
        [one] Brought back from trash
       *[other] { $n } items brought back from trash
    }
undo-rename =
    { $n ->
        [one] Renaming undone
       *[other] Renaming of { $n } items undone
    }
undo-create = Created item moved to trash
undo-copy = Copies moved to trash
undo-restore = Restored items are back in the trash
undo-move = Moved items are back in their old location
undo-link =
    { $n ->
        [one] Link removed
       *[other] Links removed
    }
undo-relink = Links created again
redo-delete = Deleting redone
redo-rename = Renaming redone
redo-create = Creating redone
redo-link = Linking redone
redo-copy = Copying redone
redo-move = Moving redone
redo-compress = Compressing redone
redo-extract = Extracting redone
redo-restore = Restoring redone

## Clipboard, copying, moving, linking

clip-copy = { $what } ready to copy – paste with Ctrl+V
clip-cut = { $what } ready to move – paste with Ctrl+V
clip-unavailable = Clipboard not available
clip-empty = There are no files in the clipboard
copied = { $what } copied
moved = { $what } moved
copy-cancelled = Copying cancelled
move-cancelled = Moving cancelled
copy-failed = Not everything could be copied
move-failed = Not everything could be moved
transfer-all-skipped = Nothing transferred, everything skipped
# $text: one of the messages above
with-skipped = { $text }, { $n } skipped
linked = “{ $name }” created
linked-many =
    { $n ->
        [one] { $n } link created
       *[other] { $n } links created
    }
link-failed = Not everything could be linked

## Compressing and extracting

compress-title = Compress
compress-body = Pack { $what } into an archive
compress-create = Create
compress-cancelled = Compressing cancelled
compress-done = “{ $name }” created
compress-failed = Compressing failed
format-zip = .zip – works everywhere, also on Windows
format-tar-gz = .tar.gz – common on Linux
format-tar-xz = .tar.xz – smaller, takes longer
extract-title = Extract to
extract-cancelled = Extracting cancelled
extract-nothing = Nothing extracted
extract-locked =
    { $n ->
        [one] { $what } needs a password
       *[other] { $what } need a password
    }
extracted = { $what } extracted
extracted-to = { $what } extracted to “{ $place }”
extract-failed = Not everything was extracted
unlock-title = Password for extracting
unlock-body = “{ $name }” is encrypted.
unlock-body-many = { $n } archives are encrypted. The password will be tried on all of them.
unlock-wrong = The password is not correct.

## Creating and renaming

create-folder = New folder
create-file = New empty file
create-template = New from “{ $name }”
create-do = Create
create-failed = Creating failed
rename-failed = Renaming failed
name-taken = “{ $name }” already exists here.
name-empty = The name must not be empty.
name-slash = The name must not contain a slash “/”.
name-dots = “.” and “..” are not allowed as names.
name-long = The name is too long.

## Operations, shown in bold before the subject and in the title of the progress window

verb-copy = Copying
verb-move = Moving
verb-compress = Compressing
verb-extract = Extracting
verb-restore = Restoring
verb-empty = Emptying
verb-undo = Undoing
verb-redo = Redoing

## Card "Transfers" and its button in the status bar

transfers-title = Transfers
transfers-active = Transfers: { $n } active
transfers-done = Transfers: done
transfers-questions =
    { $n ->
        [one] { $n } question
       *[other] { $n } questions
    }
transfers-none = No transfers
transfers-pause-all = Pause all
transfers-resume-all = Resume all
transfer-pause = Pause
transfer-resume = Resume
transfer-counting = counting…
transfer-paused = paused
transfer-waiting = waiting
transfer-waiting-next = waiting, starts after the transfer above
transfer-left-seconds =
    { $n ->
        [one] about { $n } sec left
       *[other] about { $n } sec left
    }
transfer-left-minutes =
    { $n ->
        [one] about { $n } min left
       *[other] about { $n } min left
    }
transfer-left-hours =
    { $n ->
        [one] about { $n } hr left
       *[other] about { $n } hrs left
    }
several-places = several locations
quit-title = Transfers are still running
quit-body = Quitting cancels them. Whatever has been fully transferred is kept; a half-copied file is removed.
quit-keep = Keep running
quit-now = Cancel and quit

## Same name in the destination

conflict-title = “{ $name }” already exists in the destination
conflict-title-folder = The destination already has a folder “{ $name }”
conflict-title-file = The destination already has a file “{ $name }”
conflict-new = New:
conflict-there = Existing:
# Instead of the size
conflict-folder = Folder
conflict-all = For all { $n } conflicts of this transfer
conflict-replace = Replace
conflict-both = Keep both
conflict-skip = Skip
# Read out by screen readers
conflict-say = “{ $name }” already exists in the destination. Replace, keep both or skip?

## Progress window

# Title, $percent e.g. "42%", $verb an operation from above
progress-title = { $percent } – { $verb }
progress-title-question = A question – { $verb }
progress-title-paused = Paused at { $percent } – { $verb }
# $title: one of the titles above
progress-title-waiting =
    { $n ->
        [one] { $title }, { $n } waiting
       *[other] { $title }, { $n } waiting
    }
progress-title-notes = Finished with problems
progress-title-notes-verb = Finished with problems – { $verb }
progress-done = { $percent } done
progress-question = waiting for an answer
progress-transfers = { $n } transfers
# Word between what and where to, both are shown next to it
progress-to = to
progress-from = From
progress-file = File
progress-left = Time left
progress-remaining = Remaining
progress-left-seconds =
    { $n ->
        [one] about { $n } second
       *[other] about { $n } seconds
    }
progress-left-minutes =
    { $n ->
        [one] about { $n } minute
       *[other] about { $n } minutes
    }
progress-left-hours =
    { $n ->
        [one] about { $n } hour
       *[other] about { $n } hours
    }
progress-hide = In background
progress-less = Fewer details
progress-more = More details
progress-rate = Speed: { $rate }
progress-failed-copy =
    { $n ->
        [one] { $n } item not copied
       *[other] { $n } items not copied
    }
progress-failed-move =
    { $n ->
        [one] { $n } item not moved
       *[other] { $n } items not moved
    }
progress-failed-extract =
    { $n ->
        [one] { $n } item not extracted
       *[other] { $n } items not extracted
    }
progress-failed-restore =
    { $n ->
        [one] { $n } item not restored
       *[other] { $n } items not restored
    }
progress-failed-empty =
    { $n ->
        [one] { $n } item not deleted
       *[other] { $n } items not deleted
    }
progress-failed-other =
    { $n ->
        [one] { $n } item not done
       *[other] { $n } items not done
    }
progress-failed-several =
    { $n ->
        [one] { $n } item not transferred
       *[other] { $n } items not transferred
    }
progress-failed-compress = Archive not created
# For screen readers
progress-name = Progress
progress-say-state = { $what } to { $to }, { $state }
progress-say-cancel = Cancel: { $verb } { $what }
progress-say-chart = Speed over time, { $state }
progress-say-failed =
    { $n ->
        [one] One item failed
       *[other] { $n } items failed
    }
progress-say-finished = Finished. { $text }

## Reasons. They follow a file name ("film.mkv: no longer there")

error-exists = already exists
error-gone = no longer there
error-gone-or-remote = not there (any more) or not local
error-not-local = not local
error-not-a-link = is no longer a link
error-template = the template “{ $name }” or the folder is no longer there
error-no-links = this drive does not support links
error-restore-local = only local files can be brought back
error-compress-local = only local files can be compressed
error-not-in-trash = no longer in the trash
error-no-origin = no longer in the trash or without original location
error-place-taken = something with this name already exists in the old location
error-parent = the folder “{ $place }” cannot be created ({ $error })
error-renamed-to = is now called “{ $name }”
error-path-outside = left out, the path leads out of the folder
error-link-outside = left out, the reference leads out of the folder
error-hard-link = the reference could not be created
error-symlink = the link could not be created
error-device = device file left out
# Reasons when extracting, full sentences
archive-broken = The archive is damaged or incomplete.
archive-unsupported = The archive is damaged or not supported.
archive-method = The archive uses a method that 7z does not know.
archive-volumes = Multi-part archives are not supported yet.
archive-rar = This RAR archive also needs the package “7zip-rar”.
archive-7zip = This archive needs the packages “7zip” and “bubblewrap”.
archive-empty = The archive is empty.

## Complete messages

error-copy-into-self = “{ $name }” cannot be copied into itself.
error-move-into-self = “{ $name }” cannot be moved into itself.
error-trash-unreadable = Trash cannot be read: { $error }
error-compress-target = Compressing only works with local folders as destination
error-extract-target = Extracting only works into local folders.
error-read-folder = Thread not started: { $error }

# Suggested names for new items; these end up as file names (no “/”)
name-folder = New folder
name-file = New file
name-archive = Archive
# Rename several: “File 01”, “File 02”, …
name-numbered = File
# Link next to its target
name-link = Link to { $name }
