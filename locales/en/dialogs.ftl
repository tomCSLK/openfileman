# Dialogs: folder comparison, rename several, properties, open with, choose folder, connect, sign in

## Folder comparison

compare-title = Compare folders
compare-more = Refine
# $state: "12/80" or compare-unreadable
compare-more-state = Refine · { $state }
compare-more-tip = Also compare subfolders or contents
compare-content = By content
compare-content-state = By content · { $state }
compare-content-tip = Compare files of the same size byte by byte: same content counts as same, even if the time differs
compare-deep = Subfolders
compare-deep-state = Subfolders · { $state }
compare-deep-tip = Also compare folders that exist on both sides, through all levels. If another program changes something inside, F5 compares again.
compare-unreadable = { $n } unreadable
compare-only-different = Show only differences
compare-end = End comparison (Ctrl+F3)
# Counters
compare-same = { $n } same
compare-only-left = { $n } only left
compare-newer-left = { $n } newer on left
compare-only-right = { $n } only right
compare-newer-right = { $n } newer on right
compare-differs = { $n } different
# Button: copies the differences to the other side; with "…" a question comes first
compare-none-to-left = Nothing to copy to the left
compare-none-to-right = Nothing to copy to the right
compare-to-left =
    { $n ->
        [one] Copy { $n } difference to the left
       *[other] Copy { $n } differences to the left
    }
compare-to-right =
    { $n ->
        [one] Copy { $n } difference to the right
       *[other] Copy { $n } differences to the right
    }
compare-to-left-ask =
    { $n ->
        [one] Copy { $n } difference to the left…
       *[other] Copy { $n } differences to the left…
    }
compare-to-right-ask =
    { $n ->
        [one] Copy { $n } difference to the right…
       *[other] Copy { $n } differences to the right…
    }
compare-ask =
    { $n ->
        [one] Decide on { $n } file…
       *[other] Decide on { $n } files…
    }
compare-to-left-tip = Copy to the left what exists only in the active pane or is newer there; older files on the other side are only replaced after asking
compare-to-right-tip = Copy to the right what exists only in the active pane or is newer there; older files on the other side are only replaced after asking
compare-tip-ask = { $tip }. For “different” you are asked first which side to keep
# Question for same time and different content
compare-side = Which side to keep?
compare-side-body =
    { $n ->
        [one] This file has the same time on both sides but is different. The version on the other side is replaced and cannot be recovered.
       *[other] These files have the same time on both sides but are different. The version on the other side is replaced and cannot be recovered.
    }
compare-side-more-left =
    { $n ->
        [one] In addition, { $n } difference goes to the left.
       *[other] In addition, { $n } differences go to the left.
    }
compare-side-more-right =
    { $n ->
        [one] In addition, { $n } difference goes to the right.
       *[other] In addition, { $n } differences go to the right.
    }
compare-keep-none = Leave out
compare-keep-left = Keep left
compare-keep-right = Keep right
compare-for-all = For all
compare-and-more = … and { $n } more, “For all” applies to them
compare-sizes = left { $left }, right { $right }
compare-size-both = both { $size }, different content

## Rename several

many-title = Rename { $n } items
many-tab-replace = Replace
many-find = Find
many-with = Replace with
many-exact = Match case
many-tab-number = Number
many-template = Name, # stands for the number
many-start = Start at
many-number-note = “##” gives two digits (01, 02…), without # the number goes at the end. The order is that of the view, the extension stays.
many-tab-case = Case
# Written the way the names will look
many-lower = lowercase
many-upper = UPPERCASE
many-words = Every Word Capitalized
many-tab-date = Date
many-date = Date
many-date-taken = Date taken or modified
many-date-modified = Date modified
many-date-form = Format
many-date-place = Position
many-date-instead = Instead of the name
many-date-before = Before the name
many-date-after = After the name
many-date-note = Photos contain the date they were taken (JPEG, HEIC, TIFF, RAW, PNG, WebP). Equal names get “ (2)”, “ (3)”…, the extension stays.
many-date-fallback = no date taken, date modified used
many-date-reading = Reading dates taken…
many-unchanged = No change yet
many-will =
    { $n ->
        [one] { $n } item will be renamed
       *[other] { $n } items will be renamed
    }
many-bad =
    { $n ->
        [one] { $n } name is not possible
       *[other] { $n } names are not possible
    }
many-done =
    { $n ->
        [one] { $n } item renamed
       *[other] { $n } items renamed
    }
many-failed = Not everything could be renamed
# Problem below a new name
many-hidden = A dot at the beginning hides the file
many-twice = duplicate

## Properties

props-failed = Properties cannot be read: { $error }
props-files = Files
props-folders = Folders
props-counting = counting…
props-unreadable = { $text } ({ $n } unreadable)
props-link = Link to
props-accessed = Last opened
props-free = Free space
props-none = No access
props-file-read = Read only
props-file-write = Read and write
props-folder-read = View only
props-folder-write = View and change
# Files and folders together
props-mixed-read = Read
props-mixed-write = Read and change
props-different = different
props-different-items = different ({ $items })
# $user: user name
props-only-user = Only { $user } can change the permissions.
props-only-owner = Only the owner can change the permissions.
props-not-yours =
    { $foreign ->
        [one] { $foreign } of the { $n } items does not belong to you.
       *[other] { $foreign } of the { $n } items do not belong to you.
    }
props-owner = Owner
props-group = Group
props-others = Others
props-various = various
props-run = Run as program
props-run-some = on for some
props-summary = Summary
props-rights-failed = Permissions not changed: { $error }
props-rights-failed-some = Permissions of { $n } of { $total } items not changed: { $error }

## Open with

apps-open-failed = Opening failed: { $error }
apps-default = Default
apps-fitting = Suitable applications
apps-all = All applications
apps-search = Search applications
# $kind: file type, e.g. "PDF document"
apps-always = Always use for this type ({ $kind })
apps-always-tip = Registers the application as the system default for { $type }
apps-set = { $kind }: now opens with “{ $app }”
apps-set-failed = The default could not be set: { $error }

## Choose folder

pick-up = Parent folder (Alt+Up)
pick-new = New folder (Ctrl+Shift+N)
pick-list = Folders
pick-empty = No subfolders
pick-unreadable = The folder cannot be read.
pick-target = Destination: { $path }
pick-local-only = Only folders on this computer
pick-no-folder = Not a folder
pick-read-only = No write permission
pick-unreachable = Not reachable

## Connect to server

connect-title = Connect to server
connect-address = Address
connect-server = Server
connect-example = e.g. smb://host/share or sftp://user@host/folder
connect-smb = Windows share, NAS
connect-sftp = SSH server
connect-webdav = WebDAV over HTTPS
connect-ftp = FTP server
connect-remember = Keep in sidebar
connect-saved = Saved
connect-found = Found on the network
connect-found-sub = Servers that announce themselves on the network (WS-Discovery as on Windows, mDNS)
connect-again = Search again
connect-searching = Searching the network…
connect-none-sub = Enter the address above yourself, e.g. smb://host/
connect-note = User and password are requested when connecting; remembered passwords are stored in the keyring.
connect-checking = checking…
connect-answers = “{ $host }” responds ({ $ms } ms)
connect-not-saved = Bookmarks could not be written
address-missing = Address missing
address-scheme-missing = Enter the address with its type, e.g. smb://host/share or sftp://host/
address-scheme-unknown = This type is not supported (smb, sftp, ftp, dav, davs, afp, nfs)
address-host-missing = Host missing

## Sign in

login-title = Sign in
login-share = Share “{ $name }”
login-account = With user account
login-guest = As guest
login-user = User
login-domain = Domain (usually left empty)
login-password = Password
login-rejected = Wrong user or password
login-rejected-body = The server rejected the sign-in. Please check user and password.
login-remember = Remember password
login-remember-sub = in the keyring
login-remember-no = Do not remember
login-remember-session = Until logging out
login-remember-always = Permanently
login-hint = Enter connects, Esc cancels.
login-busy = Connecting…
