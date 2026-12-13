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
