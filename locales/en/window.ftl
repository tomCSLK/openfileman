# Main window: bars, menus, file list, preview, status bar. A shortcut in brackets at the end is only for the tooltip,
# screen readers do not announce it.

## Header bar

head-sidebar = Sidebar (F9)
head-back = Back (Alt+Left)
head-forward = Forward (Alt+Right)
head-up = Parent folder (Alt+Up, Backspace)
head-up-pane = Parent folder (Alt+Up)
head-reload = Reload (F5)
head-menu = Main menu
head-menu-tip = Main menu (F10)
head-search = Search in “{ $name }” (Ctrl+F)
head-search-trash = Search the trash (Ctrl+F)
head-search-split = Search the active pane (Ctrl+F)
path-hint = Click empty space: path as text (Ctrl+L)
path-more = Full path
path-placeholder = Path or address, e.g. ~/Documents, smb://…, sftp://…
tab-new = New tab (Ctrl+T)
tab-close = Close tab (Ctrl+W)

## Main menu

menu-hidden = Show hidden files
menu-search = Search everywhere…
menu-about = About openfileman
about-comments = File manager for Zorin OS, GTK4 and libadwaita.

## Command bar

bar-new = New
bar-new-tip = New (folder: Ctrl+Shift+N)
bar-cut = Cut (Ctrl+X)
bar-copy = Copy (Ctrl+C)
bar-paste = Paste (Ctrl+V)
bar-rename = Rename (F2)
bar-trash = Move to trash (Del)
bar-sort = Sort
bar-sort-desc = Descending
bar-filter = Filter
bar-filter-tip = Filter: hidden files (Ctrl+H), file type
bar-filter-kind = File type
bar-extract-tip = Extract here (other folder: right-click, “Extract to…”)
bar-details = Details (Ctrl+1)
bar-list = List (Ctrl+2)
bar-icons = Icons (Ctrl+3)
bar-preview = Preview (Alt+P)
bar-preview-split = Preview (Alt+P) – off in split view
bar-preview-narrow = Preview (Alt+P) – needs a wider window; press Space for quick look
bar-split = Split view (F3)
# In the trash
bar-restore-tip = Put the selection back to its original location
bar-delete-tip = Delete permanently (Del)
bar-empty-trash-tip = Permanently delete everything in the trash

## Menu "New" and context menu

new-folder = Folder
new-file = Empty file
new-templates = From template
# "Templates" is the user folder for them
new-templates-open = Open “Templates” folder
context-new-folder = New folder…
context-new-file = New empty file…
context-new-template-more = New from template…
context-new-template = New from template
context-hidden = Show hidden files
# $app: name of the application
context-open-app = Open with “{ $app }”
# Marks the default application
context-default-app = Default

## File list

list-name = Files
# Tooltip in the trash, $place: original folder
list-from = from { $place }
list-link = { $name } (link)
list-open-failed = Cannot open { $place }: { $error }
list-gone = “{ $place }” no longer exists
# Folder comparison: marks next to the files, as short as possible
mark-same = same
mark-only-right = only right
mark-only-left = only left
mark-newer = newer
mark-older = older
mark-differs = differs
mark-inside = { $n } inside
# $counts: list like "3 newer, 1 only left"
mark-inside-tip = Differences in this folder: { $counts }
mark-unclear = unclear
mark-unclear-tip = Not everything in this folder could be read; apart from that it is the same on both sides
# Split view: marks the active pane
split-active = ACTIVE

## Status bar, parts are joined with " · "

status-loading = loading…
status-filtered = { $shown } of { $total } items
status-selected = { $n } selected
status-selected-size = { $n } selected ({ $size })
status-hidden = hidden files shown
# Split view, $status: the parts above
status-left = Left: { $status }
status-right = Right: { $status }
status-trash = { $size } in trash
status-free = { $size } free
status-read = Read in { $ms } ms
hint-other-pane = other pane
hint-split = split on/off
hint-copy-over = copy across
hint-move-over = move across
# Button in the card "Transfers": brings back the progress window
transfers-show-window = Show window
transfers-show-window-tip = Show the progress in its own window again

## Quick look: which file out of how many

quick-position = { $at } of { $n }
# Follows quick-position
quick-of-selected = selected
quick-of-results = results
quick-of-folder = in “{ $name }”

## Messages

toast-no-terminal = This location cannot be opened in a terminal
toast-not-executable = This file is not executable
toast-path-copied =
    { $n ->
        [one] Path copied
       *[other] { $n } paths copied
    }

## Preview

# $size: rounded, $bytes: the same size in bytes
preview-size = { $size } ({ $bytes } bytes)
preview-folder = Folder · { $items }
preview-selected =
    { $n ->
        [one] { $n } item selected
       *[other] { $n } items selected
    }
preview-total = { $size } in total
preview-program = Program · { $size }
preview-program-kind = Program (executable)
preview-hidden-too = { $items } (plus { $n } hidden)
preview-pixels = { $width } × { $height } pixels
preview-no-app = No application for this type

## Dropping with Alt

drop-copy = Copy here
drop-move = Move here
drop-link = Link here
drop-link-local = Links only work on local drives

## Overview of keyboard shortcuts

keys-navigation = Navigation
keys-quick-look = Quick look on/off
keys-back-forward = Back / Forward
keys-up = Parent folder
keys-path = Enter a path
keys-reload = Reload
keys-view = View
keys-details = Details
keys-list = List
keys-icons = Icons
keys-hidden = Hidden files on/off
keys-filter = Search in folder (filter)
keys-search = Search everywhere (instant search)
keys-search-mode = In instant search: name / contents
keys-search-results = In instant search: results / quick look
keys-sidebar = Sidebar on/off
keys-preview = Preview on/off
keys-files = Files
keys-new-folder = New folder
keys-rename = Rename (several: all at once)
keys-copy-cut = Copy / Cut
keys-alt-drop = Copy, move or link
keys-context = Context menu
keys-trash = Move to trash
keys-delete = Delete permanently (in the trash: Del)
keys-undo = Undo / Redo
keys-tabs = Tabs
keys-close-tab = Close tab
keys-next-tab = Next tab
keys-previous-tab = Previous tab
keys-tab-number = Tab 1 to 9
keys-move-tab = Move tab left / right
keys-folder-tab = Folder in new tab
keys-split = Split view
keys-split-toggle = Split on/off
keys-other-pane = Other pane
keys-copy-over = Copy across
keys-move-over = Move across
keys-selection = Selection
keys-select-all = Select all
keys-extend = Extend selection
keys-window = Window
keys-close-window = Close window
keys-quit = Quit
keys-overview = This overview
