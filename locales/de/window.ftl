# Hauptfenster: Leisten, Menüs, Dateiliste, Vorschau, Statusleiste. Ein Kürzel in Klammern am Ende steht nur im Hinweis,
# Vorleseprogramme nennen es nicht.

## Kopfleiste

head-sidebar = Seitenleiste (F9)
head-back = Zurück (Alt+Links)
head-forward = Vor (Alt+Rechts)
head-up = Übergeordneter Ordner (Alt+Hoch, Rücktaste)
head-up-pane = Übergeordneter Ordner (Alt+Hoch)
head-reload = Neu laden (F5)
head-menu = Hauptmenü
head-menu-tip = Hauptmenü (F10)
head-search = In „{ $name }“ suchen (Strg+F)
head-search-trash = Im Papierkorb suchen (Strg+F)
head-search-split = Im aktiven Bereich suchen (Strg+F)
path-hint = Klick ins Leere: Pfad als Text (Strg+L)
path-more = Ganzer Pfad
path-placeholder = Pfad oder Adresse, z. B. ~/Dokumente, smb://…, sftp://…
tab-new = Neuer Tab (Strg+T)
tab-close = Tab schließen (Strg+W)

## Hauptmenü

menu-hidden = Versteckte Dateien anzeigen
menu-search = Überall suchen …
menu-about = Über openfileman
about-comments = Dateimanager für Zorin OS, GTK4 und libadwaita.

## Befehlsleiste

bar-new = Neu
bar-new-tip = Neu (Ordner: Strg+Umschalt+N)
bar-cut = Ausschneiden (Strg+X)
bar-copy = Kopieren (Strg+C)
bar-paste = Einfügen (Strg+V)
bar-rename = Umbenennen (F2)
bar-trash = In den Papierkorb (Entf)
bar-sort = Sortieren
bar-sort-desc = Absteigend
bar-filter = Filter
bar-filter-tip = Filter: versteckte Dateien (Strg+H), Dateiart
bar-filter-kind = Dateiart
bar-extract-tip = Hier entpacken (anderer Ordner: Rechtsklick, „Entpacken nach …“)
bar-details = Details (Strg+1)
bar-list = Liste (Strg+2)
bar-icons = Symbole (Strg+3)
bar-preview = Vorschau (Alt+P)
bar-preview-split = Vorschau (Alt+P) – in der geteilten Ansicht aus
bar-preview-narrow = Vorschau (Alt+P) – braucht ein breiteres Fenster; Leertaste zeigt die Schnellansicht
bar-split = Geteilte Ansicht (F3)
# Im Papierkorb
bar-restore-tip = Markiertes an den ursprünglichen Ort zurück
bar-delete-tip = Endgültig löschen (Entf)
bar-empty-trash-tip = Alles im Papierkorb endgültig löschen

## Menü „Neu“ und Kontextmenü

new-folder = Ordner
new-file = Leere Datei
new-templates = Aus Vorlage
# „Vorlagen“ ist der Benutzerordner dafür
new-templates-open = Ordner „Vorlagen“ öffnen
context-new-folder = Neuer Ordner …
context-new-file = Neue leere Datei …
context-new-template-more = Neu aus Vorlage …
context-new-template = Neu aus Vorlage
context-hidden = Versteckte Dateien zeigen
# $app: Name der Anwendung
context-open-app = Öffnen mit „{ $app }“
# Kennzeichen der Standardanwendung
context-default-app = Standard

## Dateiliste

list-name = Dateien
# Hinweis im Papierkorb, $place: früherer Ordner
list-from = aus { $place }
list-link = { $name } (Verknüpfung)
list-open-failed = Kann { $place } nicht öffnen: { $error }
list-gone = „{ $place }“ gibt es nicht mehr
# Ordnervergleich: Zeichen neben den Dateien, möglichst kurz
mark-same = gleich
mark-only-right = nur rechts
mark-only-left = nur links
mark-newer = neuer
mark-older = älter
mark-differs = anders
mark-inside = { $n } darin
# $counts: Aufzählung wie „3 neuer, 1 nur links“
mark-inside-tip = Unterschiede in diesem Ordner: { $counts }
mark-unclear = unklar
mark-unclear-tip = In diesem Ordner ließ sich nicht alles lesen, sonst ist er auf beiden Seiten gleich
# Geteilte Ansicht: Kennzeichen des aktiven Bereichs
split-active = AKTIV

## Statusleiste, Teile mit „ · “ dazwischen

status-loading = lädt …
status-filtered = { $shown } von { $total } Elementen
status-selected = { $n } ausgewählt
status-selected-size = { $n } ausgewählt ({ $size })
status-hidden = versteckte sichtbar
# Geteilte Ansicht, $status: die Angaben oben
status-left = Links: { $status }
status-right = Rechts: { $status }
status-trash = { $size } im Papierkorb
status-free = { $size } frei
status-read = Gelesen in { $ms } ms
hint-other-pane = anderer Bereich
hint-split = geteilt an/aus
hint-copy-over = nach drüben kopieren
hint-move-over = nach drüben verschieben
# Knopf in der Karte „Übertragungen“: holt das Fortschrittsfenster zurück
transfers-show-window = Fenster zeigen
transfers-show-window-tip = Fortschritt wieder in einem eigenen Fenster zeigen

## Schnellansicht: welche Datei von wie vielen

quick-position = { $at } von { $n }
# Steht hinter quick-position
quick-of-selected = markierten
quick-of-results = Treffern
quick-of-folder = in „{ $name }“

## Meldungen

toast-no-terminal = Dieser Ort lässt sich nicht im Terminal öffnen
toast-not-executable = Diese Datei ist nicht ausführbar
toast-path-copied =
    { $n ->
        [one] Pfad kopiert
       *[other] { $n } Pfade kopiert
    }

## Vorschau

# $size: gerundet, $bytes: dieselbe Größe in Bytes
preview-size = { $size } ({ $bytes } Bytes)
preview-folder = Ordner · { $items }
preview-selected =
    { $n ->
        [one] { $n } Element ausgewählt
       *[other] { $n } Elemente ausgewählt
    }
preview-total = zusammen { $size }
preview-program = Programm · { $size }
preview-program-kind = Programm (ausführbar)
preview-hidden-too = { $items } (dazu { $n } versteckte)
preview-pixels = { $width } × { $height } Pixel
preview-no-app = Keine Anwendung für diesen Typ

## Ablegen mit Alt

drop-copy = Hierher kopieren
drop-move = Hierher verschieben
drop-link = Hierher verknüpfen
drop-link-local = Verknüpfungen gehen nur auf lokalen Laufwerken

## Übersicht der Tastenkürzel

keys-navigation = Navigation
keys-quick-look = Schnellansicht ein/aus
keys-back-forward = Zurück / Vor
keys-up = Übergeordneter Ordner
keys-path = Pfad eingeben
keys-reload = Neu laden
keys-view = Ansicht
keys-details = Details
keys-list = Liste
keys-icons = Symbole
keys-hidden = Versteckte Dateien ein/aus
keys-filter = Im Ordner suchen (filtern)
keys-search = Überall suchen (Sofortsuche)
keys-search-mode = In der Sofortsuche: Name / Inhalt
keys-search-results = In der Sofortsuche: Treffer / Schnellansicht
keys-sidebar = Seitenleiste ein/aus
keys-preview = Vorschau ein/aus
keys-files = Dateien
keys-new-folder = Neuer Ordner
keys-rename = Umbenennen (mehrere: alle auf einmal)
keys-copy-cut = Kopieren / Ausschneiden
keys-alt-drop = Kopieren, verschieben oder verknüpfen
keys-context = Kontextmenü
keys-trash = In den Papierkorb
keys-delete = Endgültig löschen (im Papierkorb: Entf)
keys-undo = Rückgängig / Wiederholen
keys-tabs = Tabs
keys-close-tab = Tab schließen
keys-next-tab = Nächster Tab
keys-previous-tab = Vorheriger Tab
keys-tab-number = Tab 1 bis 9
keys-move-tab = Tab nach links / rechts
keys-folder-tab = Ordner in neuem Tab
keys-split = Geteilte Ansicht
keys-split-toggle = Geteilt an/aus
keys-other-pane = Anderer Bereich
keys-copy-over = Nach drüben kopieren
keys-move-over = Nach drüben verschieben
keys-selection = Auswahl
keys-select-all = Alles auswählen
keys-extend = Auswahl erweitern
keys-window = Fenster
keys-close-window = Fenster schließen
keys-quit = Beenden
keys-overview = Diese Übersicht
