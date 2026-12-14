# Quick Look (space bar)

## Header and stage

quick-full = Full screen (F11)
quick-close = Close (Space)
quick-play = Play (P)
quick-play-failed = Cannot be played here, maybe with “Open”
quick-before = Previous file (Left arrow)
quick-after = Next file (Right arrow)

## Tools at the bottom

quick-zoom-out = Zoom out (−)
quick-zoom-in = Zoom in (+)
quick-fit = Fit
quick-fit-tip = Fit to window (0)
quick-full-size = Original size (1)
quick-turn-left = Rotate left (Shift+R)
quick-turn-right = Rotate right (R)
quick-smaller = Smaller text (−)
quick-larger = Larger text (+)
quick-normal = Normal text size (0)
quick-wrap = Wrap
quick-wrap-tip = Wrap long lines (W)
quick-formatted = Formatted
quick-formatted-tip = Show Markdown formatted (M)
quick-source = Source
quick-source-tip = Show Markdown as text (M)
quick-width = Page width
quick-width-tip = Fit to width (0)
quick-whole = Whole page
quick-whole-tip = Show whole page (G)
quick-expand = Expand all
quick-expand-tip = Expand all folders (+)
quick-collapse = Collapse
quick-collapse-tip = Collapse all folders (−)
# Key hints at the bottom right
quick-hint-browse = browse
quick-hint-open = open
quick-hint-close = close

## Facts below the name

quick-blocked = no preview, the system does not allow the sandbox
quick-locked = password protected
quick-need-7z = contents can only be read with the program 7z
quick-lines =
    { $n ->
        [one] { $n } line
       *[other] { $n } lines
    }
quick-lines-over = more than { $n } lines
quick-only-text = text only
quick-pages =
    { $n ->
        [one] { $n } page
       *[other] { $n } pages
    }
quick-pages-first = { $pages }, showing the first { $n }
quick-unpacked = { $items } · unpacked { $size }
quick-over = more than { $items }
quick-empty = empty

## Text, Office, PDF, archives

quick-text-name = File contents
quick-note-document = Only the beginning. “Open” shows the whole document.
quick-note-start = Only the beginning: { $lines } lines ({ $part } of { $total }). “Open” shows the whole file.
quick-note-long = Very long lines are shortened (…).
quick-note-formatted = Only the first part is formatted, “Source” shows more.
# Heading for each slide of a presentation
quick-slide = Slide { $n }
quick-page = Page { $n }
quick-page-of = Page { $n } of { $total }
quick-archive-name = Archive contents
quick-archive-cut = Only part of the contents: the archive is very large or incomplete.
quick-archive-locked = A password is needed to extract it.
