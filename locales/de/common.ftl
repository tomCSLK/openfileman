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

# Zahl der Einträge eines Ordners
count-items =
    { $n ->
        [one] { $n } Element
       *[other] { $n } Elemente
    }

## Befehle, in Menüs, Leisten und Dialogen

action-open = Öffnen
action-open-with = Öffnen mit
action-open-with-more = Öffnen mit …
action-open-tab = In neuem Tab öffnen
action-open-terminal = Im Terminal öffnen
action-other-app = Andere Anwendung, Standard ändern …
action-run = Ausführen
action-run-terminal = Im Terminal ausführen
action-cut = Ausschneiden
action-copy = Kopieren
action-paste = Einfügen
action-rename = Umbenennen
action-rename-more = Umbenennen …
action-delete = Löschen
action-delete-forever = Endgültig löschen
action-delete-forever-more = Endgültig löschen …
action-restore = Wiederherstellen
action-empty-trash = Papierkorb leeren …
action-extract = Entpacken
action-extract-here = Hier entpacken
action-extract-to = Entpacken nach …
action-compress = Komprimieren …
action-duplicate = Duplizieren
action-link = Verknüpfung erstellen
action-copy-path = Pfad kopieren
action-copy-other = In anderen Bereich kopieren
action-quick-look = Schnellansicht
action-properties = Eigenschaften
action-new-tab = Neuer Tab
action-restore-tab = Geschlossenen Tab wiederherstellen
action-new-window = Neues Fenster
action-compare = Ordner vergleichen
action-connect-server = Mit Server verbinden …
action-connect = Verbinden
action-keep = In der Seitenleiste merken
action-shortcuts = Tastenkürzel
action-cancel = Abbrechen
action-dismiss = Schließen
action-retry = Erneut versuchen

## Orte

place-home = Persönlicher Ordner
place-computer = Rechner
place-recent = Zuletzt verwendet
place-trash = Papierkorb
# Freigabe auf einem Server, z. B. „fotos auf nas“
place-share = { $share } auf { $host }

## Spalten und Eigenschaften

field-name = Name
field-origin = Ursprungsort
field-deleted = Gelöscht
field-modified = Geändert
field-size = Größe
field-type = Typ
field-compare = Vergleich
field-content = Inhalt
field-dimensions = Abmessungen
field-created = Erstellt
field-place = Ort
field-target = Ziel
field-rights = Rechte

## Dateiarten (Filter)

kind-all = Alle Dateiarten
kind-folders = Ordner
kind-images = Bilder
kind-documents = Dokumente
kind-audio = Audio
kind-video = Videos
kind-archives = Archive

## Datum

date-today = Heute { $time }
date-yesterday = Gestern { $time }

## Tasten (in Menüs, Hinweisen und der Übersicht der Tastenkürzel); ein Name ohne Leerzeichen

key-ctrl = Strg
key-shift = Umschalt
key-space = Leertaste
key-backspace = Rücktaste
key-home = Pos1
key-page-up = Bild↑
key-page-down = Bild↓
key-delete = Entf
key-menu = Menü
key-comma = Komma
key-middle-click = Mittelklick
# Alt gedrückt halten, während man etwas fallen lässt
key-alt-drop = Alt beim Ablegen

## Programme und Terminal

# $name: Programm
launch-started = „{ $name }“ gestartet
# $why: launch-code oder das Signal
launch-ended = „{ $name }“ endete mit Fehler ({ $why }) – Ausgabe: „Im Terminal ausführen“
launch-code = Code { $code }
launch-no-terminal = Kein Terminal gefunden
launch-terminal-failed = Terminal ließ sich nicht starten: { $error }
# Steht im Terminal unter der Ausgabe des Programms; kein Prozentzeichen verwenden
launch-terminal-done = [Beendet mit Code { $code }. Enter schließt das Fenster.]

## Netz

# $why: einer der folgenden Texte
net-state = „{ $host }“ { $why }
net-unknown-host = nicht gefunden (Name unbekannt)
net-refused = erreichbar, aber der Dienst antwortet nicht (Verbindung abgelehnt)
net-timeout = nicht erreichbar – nach { $seconds } s abgebrochen
net-other = nicht erreichbar ({ $error })
net-unreachable = nicht erreichbar
net-stalled = „{ $host }“ antwortet nicht (seit { $seconds } s)
net-cancelled = Verbinden abgebrochen
net-failed = Verbinden mit „{ $host }“ ging nicht: { $error }
