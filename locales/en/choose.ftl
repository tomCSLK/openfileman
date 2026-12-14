# File chooser for browsers and other programs

choose-title-open = Open File
choose-title-open-many = Open Files
choose-title-folder = Choose Folder
choose-title-save = Save As
# $app: name of the program that asks, e.g. “Firefox”
choose-for = for { $app }
choose-select = Choose
choose-save = Save
# $key: shortcut
choose-search = Search ({ $key })
choose-type = File type

## Search

choose-search-in = Search in
# $name: name of the open folder
choose-this-folder = “{ $name }”
choose-everywhere = Entire computer
choose-hits-name = Results
choose-no-hits = Nothing found
choose-index-loading = The search index is still being read …

## Line at the bottom

choose-hits = { $n ->
    [one] { $n } result
   *[other] { $n } results
}
# $size: total size, e.g. “5.8 MB”
choose-files = { $n ->
    [one] { $n } file selected · { $size }
   *[other] { $n } files selected · { $size }
}
choose-none-fit = No matching files in this folder
choose-folder = Chosen: { $path }
choose-folders = { $n ->
    [one] { $n } folder chosen
   *[other] { $n } folders chosen
}
choose-no-folder = No folder chosen
choose-saves = Saves to “{ $folder }”
choose-saves-files = { $n ->
    [one] Saves { $n } file to “{ $folder }”
   *[other] Saves { $n } files to “{ $folder }”
}
choose-taken = Already exists here.
choose-taken-folder = A folder here already has this name.
choose-free-name = Use a free name
choose-replace = Replace …
choose-read-only = No write permission in “{ $folder }”
choose-no-save-here = Nothing can be saved here
choose-no-path = Other programs cannot open this place

## Question before replacing

choose-replace-title = Replace “{ $name }”?
choose-replace-body = The file already exists in “{ $folder }”. Its current content will be lost.
choose-replace-do = Replace
