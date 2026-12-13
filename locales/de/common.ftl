# Texte, die an mehreren Stellen vorkommen. Deutsch ist die Ausgangssprache.
# Aufbau (Fluent): https://projectfluent.org/fluent/guide/
# { $n } und andere Werte in geschweiften Klammern setzt das Programm ein. Jeder Text steht in einer Zeile, nur die Mehrzahl
# braucht mehrere.

count-files =
    { $n ->
        [one] { $n } Datei
       *[other] { $n } Dateien
    }
# Ab einer Million, $millions z. B. „1,3“
count-files-millions = { $millions } Mio. Dateien
action-close = Schließen (Esc)
# Hinweis unter einer Einstellung und bei fehlenden Vorschaubildern
sandbox-blocked = Das System lässt die Sandbox (bubblewrap) nicht zu.
# $name: Anwendung, $error: Meldung des Systems
launch-failed = „{ $name }“ ließ sich nicht starten: { $error }

# Hinweise neben dem Stand des Index
index-note-no-network = keine Netzlaufwerke eingebunden
index-note-network-timeout = Netzlaufwerke: Einlesen nach 2 Min. abgebrochen
