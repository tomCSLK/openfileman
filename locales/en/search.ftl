# Instant search (Ctrl+Shift+F)

## Header

find-close = Close search (Esc)
find-everywhere = Search everywhere
find-in-files = Search text in files
find-term = Search term
find-hint-name = also: *.jpg · larger:1M · modified:2026
find-hint-content = also: *.pdf · "two words" · modified:2026
find-mode-name = Name
find-mode-name-tip = Search for file and folder names (Ctrl+I switches)
find-mode-content = Content
find-mode-content-tip = Search text in files: text, code, PDF, Word, Excel, PowerPoint, LibreOffice, EPUB (Ctrl+I switches)
find-here = This folder
find-here-off = Only for folders on this computer or a mounted network drive
find-home = Home folder
find-computer = Entire computer
find-network = + Network drives
find-network-tip = Also search mounted network drives (they are scanned for this)
find-only-names = Only when searching for names

## Filters

find-filter = Filter
find-filter-tip = Add filter
find-filter-remove = Remove filter
find-only-files = Files only
find-larger = Larger than { $size }
find-changed-today = Modified today
find-changed-week = Modified this week
find-changed-year = Modified this year
# Filter as a button below the search field; $when: find-when-… or a date
find-chip-larger = Size: over { $size }
find-chip-smaller = Size: under { $size }
find-chip-modified = Modified: { $when }
find-chip-type = Type: { $types }
find-chip-content = Content: { $text }
find-chip-extension = Extension: { $ext }
find-chip-name = Name: { $name }
find-chip-place = Place: { $place }
find-bytes =
    { $n ->
        [one] { $n } byte
       *[other] { $n } bytes
    }
find-when-today = today
find-when-yesterday = yesterday
find-when-week = this week
find-when-month = this month
find-when-year = this year
find-when-older = older
kind-code = Code
kind-other = Other
kind-files = Files

## Column for narrowing down, and results

find-narrow = Narrow down results
find-today = Today
find-week = This week
find-year = This year
find-older = Older
find-list = Results
find-folder = Folder
find-line = Line { $n }: { $text }
# How often the searched text occurs in the file
find-places =
    { $n ->
        [one] { $n } match
       *[other] { $n } matches
    }
# Tag of a network location of unknown type
find-tag-network = Net

## Status line

# "238 results in 9 ms · Index up to date (2 min ago) · 1.2 million files"; <b> makes bold
find-count =
    { $n ->
        [one] <b>{ $n } result</b> in { $time }
       *[other] <b>{ $n } results</b> in { $time }
    }
find-count-content =
    { $n ->
        [one] <b>{ $n } result</b> in { $time } · { $files } searched
       *[other] <b>{ $n } results</b> in { $time } · { $files } searched
    }
find-count-running =
    { $n ->
        [one] <b>{ $n } result</b> · { $part } of { $files } searched…
       *[other] <b>{ $n } results</b> · { $part } of { $files } searched…
    }
find-millis = { $n } ms
find-seconds = { $n } s
find-enter-term = Enter a search term
find-enter-text = Enter text the files should contain
find-enter-more = Enter at least 2 characters
find-running = Searching files…
find-network-names = On network drives only names are searched
find-network-missing = This network drive is not in the index yet: turn on “+ Network drives”
find-not-indexed = This place is not in the index
find-index-building = Building index… { $files }
find-index-off = The search index is turned off
find-index-turn-on = Turn on
find-index-none = No index
find-index-refreshing = Refreshing index… { $files }
find-index-refreshing-start = Refreshing index…
find-index-current = Index up to date ({ $age })
find-index-network = Scanning network drives…
find-index-tip = Changes in { $n } folders (home folder, upper levels first) and in open folders arrive after a few seconds, everything else with the regular scan (every 15 minutes)
find-age-now = just now
find-age-minutes = { $n } min ago
find-age-hours = { $n } h ago
find-age-days =
    { $n ->
        [one] { $n } day ago
       *[other] { $n } days ago
    }
find-no-pdf = without PDF ({ $why })
find-pdf-package = package { $package } is missing
find-pdf-sandbox = the system does not allow the sandbox
find-content-tip = Text, code, PDF, Word, Excel, PowerPoint, LibreOffice and EPUB are searched, but not scanned PDFs without text, the old Office format (.doc, .xls, .ppt) and build folders such as target and node_modules.
find-content-skipped = Too large and left out: { $files } (text over 10 MB, PDF and Office over 100 MB).
find-content-again = F5 searches again.

## Footer

find-footer =
    { $n ->
        [one] { $n } result · { $sel } selected
       *[other] { $n } results · { $sel } selected
    }
find-footer-first = { $n } results (showing the first { $shown }) · { $sel } selected
find-key-select = select
find-key-mode = Name/content
find-key-open = open
find-key-folder = open folder
find-key-close = close search

# Short syntax that the filters write into the search field. Key and word must be known to query.rs (a test checks this), no spaces.
find-token-folders = type:folders
find-token-images = type:images
find-token-documents = type:documents
find-token-videos = type:videos
find-token-audio = type:audio
find-token-archives = type:archives
find-token-code = type:code
find-token-other = type:other
find-token-files = type:files
find-token-today = modified:today
find-token-yesterday = modified:yesterday
find-token-week = modified:week
find-token-month = modified:month
find-token-year = modified:year
find-token-older = modified:older
# $size: 1M, 100M
find-token-larger = larger:{ $size }
