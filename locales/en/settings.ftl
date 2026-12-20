# The "Settings" dialog
settings-title = Settings
settings-tab-general = General
settings-tab-view = View
settings-tab-search = Search

## General

settings-language = Language
settings-language-sub = Menus and messages
settings-language-restart-sub = Takes effect after a restart
settings-language-restart = Restart
# $name: the language of the system
settings-language-system = Same as system ({ $name })
settings-language-german = German
settings-language-english = English
# $error: message from the system
settings-language-restart-failed = openfileman could not be restarted: { $error }
settings-group-start = Start
settings-start = Open new windows and tabs with
settings-start-sub = Also: the last opened folder or one of your own
settings-start-home = Home folder
settings-start-last = Last opened folder
settings-start-own = Own folder…
settings-start-other = Other folder…
# Button in the "Choose folder" dialog
settings-start-choose = Select
settings-group-open = Opening
settings-click = Open files and folders with
settings-click-sub = With single click, select using Ctrl, Shift or by dragging
settings-click-double = Double click
settings-click-single = Single click
settings-group-transfers = Transfers
settings-progress = Show progress window
settings-progress-sub = Opens when copying, moving, extracting or compressing takes longer than a second. The “Transfers” button at the bottom of the window stays in any case.
settings-group-manager = Default file manager
settings-manager-own = openfileman is the default
settings-manager-own-sub = Folders, USB drives, the trash and Super+E open openfileman
# $name: the other file manager, e.g. "Files" or "Nemo"
settings-manager-back = Back to “{ $name }”
settings-manager-other = “{ $name }” is the default
settings-manager-other-sub = With openfileman, folders, USB drives, the trash and Super+E open here. “{ $name }” stays installed.
settings-manager-no-package = Switching is only possible when openfileman is installed as a package
settings-manager-use = Use openfileman
# Stands in for the name if the system does not give another file manager
settings-manager-files = File manager
# $name in the next texts: the file manager of the desktop, "Files" (GNOME, Zorin) or "Nemo" (Cinnamon)
settings-replace = Replace “{ $name }” completely
settings-replace-sub = The start button, the taskbar, the USB icon and the desktop use openfileman as well. “{ $name }” stays installed, but it is gone from the menu and cannot be opened in the meantime.
settings-replace-sub-nemo = The pinned icon in the panel opens openfileman as well. “{ $name }” is gone from the menu, but it stays installed and still shows the desktop icons.
settings-replace-first = Only possible when openfileman is the default
settings-background = Ready in the background
settings-background-sub = “Show in folder” in browsers and other programs opens openfileman. Starts when you log in and needs about 50 MB of memory without a window, 170 MB with the search index.
settings-choose = File chooser for the whole system
settings-choose-sub = Browsers and other programs show the openfileman window when you pick or save files, otherwise the one of the system
settings-shell = Search in the start menu
settings-shell-sub = openfileman finds and opens files in the start menu and the overview, otherwise the file manager of the system does. Needs the search index.

## Messages when switching fails ($error: message from the system)

settings-manager-failed = The default could not be set: { $error }
settings-manager-not-installed = openfileman is not installed as a package
settings-manager-none = No other file manager found
settings-choose-failed = The file chooser could not be switched: { $error }
settings-shell-none = This desktop has no GNOME-style search
settings-shell-failed = The search in the start menu could not be switched: { $error }
settings-replace-failed = The other file manager could not be replaced: { $error }
# $file: path
settings-replace-foreign = There already is a custom file { $file }
settings-autostart-failed = Autostart ({ $file }): { $error }
settings-autostart-no-path = Program path unknown

## View

settings-group-new = New windows and tabs
settings-view = View
settings-view-sub = Or always the same: details, list or icons
settings-view-last = As last used
settings-view-details = Details
settings-view-list = List
settings-view-icons = Icons
settings-hidden = Show hidden files
settings-hidden-sub = Can be switched at any time with Ctrl+H
settings-group-thumbnails = Thumbnails
settings-thumbnails = Create thumbnails
settings-thumbnails-sub = Also: everywhere or never. On network drives, every file has to be transferred for this.
settings-thumbnails-local = On this computer
settings-thumbnails-everywhere = Everywhere
settings-thumbnails-never = Never
# $reason: sentence with full stop, sandbox-blocked
settings-thumbnails-blocked = { $reason } No new thumbnails are created because of this.

## Search

settings-group-search = Instant search
settings-index = Keep all files in the index
settings-index-sub = Finds files on the whole disk instantly. Without the index, only the open folder can be searched.
settings-network = Include network drives
settings-network-sub = Connected ones only; reading them for the first time can take a while
settings-group-index = Index
settings-index-rebuild = Rebuild
settings-index-off = No index
settings-index-off-sub = Switched off, takes up no space
settings-index-none = No index yet
settings-index-entries =
    { $n ->
        [one] { $n } entry
       *[other] { $n } entries
    }
# $files: count-files
settings-index-scanning = Reading… { $files }
settings-index-loading = Loading…
# The following parts are shown in one line with " · " in between
settings-index-current = Up to date
settings-index-read-today = last read completely today { $time }
settings-index-read-yesterday = last read completely yesterday { $time }
settings-index-read-date = last read completely { $date } { $time }
settings-index-size = { $size } on disk
settings-index-network = Reading network drives…
