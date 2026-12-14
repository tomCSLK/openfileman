# Sidebar: places, drives, network, context menus; renaming and formatting drives

side-name = Places
side-quick = Quick access
side-desktop = Desktop
side-downloads = Downloads
side-documents = Documents
side-pictures = Pictures
side-music = Music
side-videos = Videos
side-settings = Settings (Ctrl+Comma)

## Drives

side-drives = Drives
# In the file chooser: folders of the open tabs, below them drives and network drives
side-open-here = Open in openfileman
side-drives-network = Drives and network
# The drive that holds the system
side-system = System
side-usage = Usage
side-used = { $used } of { $total } used
side-not-mounted = not mounted
side-click-mounts = Click to mount
side-mount = Mount
side-eject = Eject
side-unmount = Unmount
side-disconnect = Disconnect
side-mount-failed = “{ $name }” could not be mounted: { $error }
side-disconnected = Disconnected from “{ $name }”
side-ejected = “{ $name }” can now be removed
side-unmounted = “{ $name }” unmounted
side-busy = “{ $name }” is still in use (a program has files open there)
side-unmount-failed = “{ $name }” could not be unmounted: { $error }

## Network

side-network = Network
side-network-none = No network drives
side-connect-tip = Open an SMB share or an SFTP, WebDAV or FTP server
side-offline = offline
side-connected = connected
side-connected-ms = connected · { $ms } ms
side-reachable-ms = reachable ({ $ms } ms), click to connect
side-not-connected = not connected, click to connect
side-forget = Remove from sidebar
side-found = Found on the network
side-found-none = Nothing found
# $address: e.g. smb://nas/
side-found-tip = { $address } · click to open, ▸ shows the shares
side-scan = Scan network
side-scanning = Scanning network…
side-scan-tip = Find servers that announce themselves on the network (WS-Discovery as on Windows, mDNS)
# Only for screen readers, follows the name
side-spoken-reachable = reachable
side-spoken-running = running
# $name: server, $error: message
side-found-failed = “{ $name }”: { $error }

## Renaming bookmarks and drives

bookmark-rename = Rename bookmark
drive-rename = Rename drive
drive-rename-body = The drive is briefly unmounted for this and mounted again right away.
drive-no-label = no label
drive-new-label = New label
drive-package = A package is missing
# $fs: file system, $package: Debian package
drive-package-body = To rename drives with { $fs }, the system needs the package “{ $package }”. Install it in a terminal with:
drive-label-removed = Label removed
drive-label-set = The drive is now called “{ $label }”
drive-label-failed = “{ $name }” could not be renamed: { $error }
# $done: one of the three texts above
drive-not-back = { $done }, but it could not be mounted again: { $error }
drive-not-here = Renaming does not work here: { $error }
drive-not-found = drive not found
drive-not-permitted = permission denied
drive-in-use = it is still in use
drive-only-removable = Only removable drives can be renamed.
drive-read-only = The drive is write-protected.
drive-no-filesystem = This drive has no file system that can be renamed.
drive-fs-unsupported = The label of drives with { $fs } cannot be changed.

## Rules for labels, below the entry

label-fs-unknown = unknown
label-rule-fat = FAT: at most 11 characters, no accented letters, always upper case
label-rule = { $fs }: at most { $n } characters
label-rule-bytes = { $fs }: at most { $n } characters, accented letters count twice
label-control = Control characters are not allowed.
label-forbidden = The character “{ $c }” is not allowed.
label-fat-char = The character “{ $c }” does not work on FAT.
label-too-long = At most { $n } characters.
label-too-long-bytes = At most { $n } characters, accented letters count twice.

## Formatting drives

action-format-more = Format…
# Row in the sidebar: a drive without a readable file system
side-blank = not readable
side-blank-tip = There is nothing on it that can be opened. Click to format it.
format-title = Format drive
format-go = Format
# $size: size of the drive
format-size = { $size }
# $label: current label
format-size-label = { $size } · “{ $label }”
format-used = { $used } used
format-drive = Removable drive
format-whole = Set up the whole device again
# $size: size of the whole device
format-whole-sub = Not just this part: erase everything and turn it into a single drive with { $size }
format-system-kind = File system
format-about-vfat = For almost any device, including cars, TVs and cameras. Single files up to 4 GB.
format-about-exfat = For Windows, Mac and Linux, large files included.
format-about-ntfs = Mainly for Windows.
format-about-ext4 = Linux only. Keeps permissions and owners.
format-label = Label
# $fs: file system, $package: Debian package
format-package = { $fs } needs the package “{ $package }”. Install it in a terminal with: sudo apt install { $package }
format-note = Formatting deletes all files on the drive. It is quick but does not overwrite the old data: special programs may still be able to read some of it.
format-ask = Format “{ $name }”?
# $name: vendor and model, $size: size
format-ask-drive = { $name }, { $size }
format-ask-body = All files on it will be lost for good. This cannot be undone.
format-ask-body-used = All files on it ({ $used }) will be lost for good. This cannot be undone.
# $parts: list, e.g. “EFI” (4 MB), unnamed (3 GB)
format-ask-parts = The whole device is set up again, these parts are deleted as well: { $parts }
format-part = “{ $label }” ({ $size })
format-part-unnamed = unnamed ({ $size })
format-running = Formatting “{ $name }”…
format-running-sub = This takes a while on large drives. Please do not unplug the drive.
format-already = This drive is being formatted right now.
format-done = “{ $name }” has been formatted
format-done-unnamed = The drive has been formatted
# $error: reason
format-done-not-mounted = { $done }, but it could not be mounted: { $error }
format-failed = Formatting did not work
# $error: technical reason
format-reason = Reason: { $error }
format-failed-kept = The drive is unchanged.
format-failed-lost = The drive is probably not readable now. You can format it again from the sidebar.
format-not-here = Formatting does not work here: { $error }
format-only-removable = it is not a removable drive
format-read-only = the drive is write-protected
format-system = the running system uses this drive
format-changed = The drive has been swapped or changed in the meantime. Nothing was formatted.
quit-format-title = A drive is still being formatted
quit-format-body = If openfileman quits now, the drive may not be readable afterwards and has to be formatted again.
quit-format-now = Quit anyway
