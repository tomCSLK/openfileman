# Sofortsuche (Strg+Umschalt+F)

## Kopfzeile

find-close = Suche schließen (Esc)
find-everywhere = Überall suchen
find-in-files = Text in Dateien suchen
find-term = Suchbegriff
find-hint-name = auch: *.jpg · größer:1M · geändert:2026
find-hint-content = auch: *.pdf · "zwei Wörter" · geändert:2026
find-mode-name = Name
find-mode-name-tip = Nach Datei- und Ordnernamen suchen (Strg+I wechselt)
find-mode-content = Inhalt
find-mode-content-tip = Text in Dateien suchen: Text, Code, PDF, Word, Excel, PowerPoint, LibreOffice, EPUB (Strg+I wechselt)
find-here = Dieser Ordner
find-here-off = Nur für Ordner auf diesem Rechner oder einem eingebundenen Netzlaufwerk
find-home = Persönlicher Ordner
find-computer = Ganzer Rechner
find-network = + Netzlaufwerke
find-network-tip = Eingebundene Netzlaufwerke mitdurchsuchen (werden dazu eingelesen)
find-only-names = Nur bei der Suche nach Namen

## Filter

find-filter = Filter
find-filter-tip = Filter hinzufügen
find-filter-remove = Filter entfernen
find-only-files = Nur Dateien
find-larger = Größer als { $size }
find-changed-today = Heute geändert
find-changed-week = Diese Woche geändert
find-changed-year = Dieses Jahr geändert
# Filter als Knopf unter dem Suchfeld; $when: find-when-… oder ein Datum
find-chip-larger = Größe: über { $size }
find-chip-smaller = Größe: unter { $size }
find-chip-modified = Geändert: { $when }
find-chip-type = Typ: { $types }
find-chip-content = Inhalt: { $text }
find-chip-extension = Endung: { $ext }
find-chip-name = Name: { $name }
find-chip-place = Ort: { $place }
find-bytes =
    { $n ->
        [one] { $n } Byte
       *[other] { $n } Bytes
    }
find-when-today = heute
find-when-yesterday = gestern
find-when-week = diese Woche
find-when-month = dieser Monat
find-when-year = dieses Jahr
find-when-older = älter
kind-code = Code
kind-other = Andere
kind-files = Dateien

## Spalte „Eingrenzen“ und Treffer

find-narrow = Ergebnisse eingrenzen
find-today = Heute
find-week = Diese Woche
find-year = Dieses Jahr
find-older = Älter
find-list = Treffer
find-folder = Ordner
find-line = Zeile { $n }: { $text }
# So oft kommt der gesuchte Text in der Datei vor
find-places =
    { $n ->
        [one] { $n } Stelle
       *[other] { $n } Stellen
    }
# Kennzeichen eines Netzorts unbekannter Art
find-tag-network = Netz

## Zählzeile

# „238 Treffer in 9 ms · Index aktuell (vor 2 Min.) · 1,2 Mio. Dateien“; <b> macht fett
find-count =
    { $n ->
        [one] <b>{ $n } Treffer</b> in { $time }
       *[other] <b>{ $n } Treffer</b> in { $time }
    }
find-count-content =
    { $n ->
        [one] <b>{ $n } Treffer</b> in { $time } · { $files } durchsucht
       *[other] <b>{ $n } Treffer</b> in { $time } · { $files } durchsucht
    }
find-count-running =
    { $n ->
        [one] <b>{ $n } Treffer</b> · { $part } von { $files } durchsucht …
       *[other] <b>{ $n } Treffer</b> · { $part } von { $files } durchsucht …
    }
find-millis = { $n } ms
find-seconds = { $n } s
find-enter-term = Suchbegriff eingeben
find-enter-text = Text eingeben, der in den Dateien stehen soll
find-enter-more = Mindestens 2 Zeichen eingeben
find-running = Durchsuche Dateien …
find-network-names = Auf Netzlaufwerken wird nur nach Namen gesucht
find-network-missing = Dieses Netzlaufwerk ist noch nicht im Index: „+ Netzlaufwerke“ einschalten
find-not-indexed = Dieser Ort ist nicht im Index
find-index-building = Index wird aufgebaut … { $files }
find-index-off = Der Suchindex ist abgeschaltet
find-index-turn-on = Einschalten
find-index-none = Kein Index
find-index-refreshing = Index wird aufgefrischt … { $files }
find-index-refreshing-start = Index wird aufgefrischt …
find-index-current = Index aktuell ({ $age })
find-index-network = Netzlaufwerke werden eingelesen …
find-index-tip = Änderungen in { $n } Ordnern (persönlicher Ordner, flache Ebenen zuerst) und in offenen Ordnern kommen nach wenigen Sekunden an, alles andere beim regelmäßigen Einlesen (alle 15 Minuten)
find-age-now = gerade eben
find-age-minutes = vor { $n } Min.
find-age-hours = vor { $n } Std.
find-age-days =
    { $n ->
        [one] vor { $n } Tag
       *[other] vor { $n } Tagen
    }
find-no-pdf = ohne PDF ({ $why })
find-pdf-package = Paket { $package } fehlt
find-pdf-sandbox = das System lässt die Sandbox nicht zu
find-content-tip = Durchsucht werden Text, Code, PDF, Word, Excel, PowerPoint, LibreOffice und EPUB, nicht aber gescannte PDF ohne Text, altes Office-Format (.doc, .xls, .ppt) und Bauordner wie target und node_modules.
find-content-skipped = Zu groß und ausgelassen: { $files } (Text über 10 MB, PDF und Office über 100 MB).
find-content-again = F5 sucht erneut.

## Fußzeile

find-footer =
    { $n ->
        [one] { $n } Treffer · { $sel } ausgewählt
       *[other] { $n } Treffer · { $sel } ausgewählt
    }
find-footer-first = { $n } Treffer (die ersten { $shown } gezeigt) · { $sel } ausgewählt
find-key-select = auswählen
find-key-mode = Name/Inhalt
find-key-open = öffnen
find-key-folder = Ordner öffnen
find-key-close = Suche schließen

# Kurzsyntax, die die Filter ins Suchfeld schreiben. Schlüssel und Wort müssen in query.rs stehen (der Test prüft es), ohne Leerzeichen.
find-token-folders = typ:ordner
find-token-images = typ:bilder
find-token-documents = typ:dokumente
find-token-videos = typ:videos
find-token-audio = typ:audio
find-token-archives = typ:archive
find-token-code = typ:code
find-token-other = typ:andere
find-token-files = typ:dateien
find-token-today = geändert:heute
find-token-yesterday = geändert:gestern
find-token-week = geändert:woche
find-token-month = geändert:monat
find-token-year = geändert:jahr
find-token-older = geändert:älter
# $size: 1M, 100M
find-token-larger = größer:{ $size }
