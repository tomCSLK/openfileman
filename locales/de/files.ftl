# Dateioperationen, Übertragungen, Fortschrittsfenster und die Meldungen dazu (auch aus dm-core). $what ist, worum es geht:
# „Bericht.pdf“ in Anführungszeichen, „3 Dateien“ oder „5 Elemente“.
quoted-name = „{ $name }“
count-folders =
    { $n ->
        [one] { $n } Ordner
       *[other] { $n } Ordner
    }
undo = Rückgängig
redo = Wiederholen
undo-keys = Rückgängig (Strg+Z)
password = Kennwort
# Steht hinter einer gekürzten Liste
and-more = … und { $n } weitere
percent = { $n } %
# „6,0 von 14,3 GB“
part-of = { $part } von { $total }
items-of =
    { $total ->
        [one] { $part } von { $total } Element
       *[other] { $part } von { $total } Elementen
    }

## Papierkorb und Löschen

trashed =
    { $n ->
        [one] { $what } wurde in den Papierkorb verschoben
       *[other] { $what } wurden in den Papierkorb verschoben
    }
trash-failed = Nicht alles kam in den Papierkorb
trash-not-here = { $what } lässt sich hier nicht in den Papierkorb verschieben (Entf bzw. Umschalt+Entf im Ordner)
delete-title = { $what } endgültig löschen?
delete-body = Endgültig Gelöschtes lässt sich nicht zurückholen.
delete-body-no-trash = Hier gibt es keinen Papierkorb. Endgültig Gelöschtes lässt sich nicht zurückholen.
deleted =
    { $n ->
        [one] { $what } wurde endgültig gelöscht
       *[other] { $what } wurden endgültig gelöscht
    }
delete-failed = Nicht alles wurde gelöscht
empty-title = Papierkorb leeren?
empty-do = Papierkorb leeren
empty-body =
    { $n ->
        [one] { $n } Element wird endgültig gelöscht. Das lässt sich nicht rückgängig machen.
       *[other] { $n } Elemente werden endgültig gelöscht. Das lässt sich nicht rückgängig machen.
    }
empty-body-size =
    { $n ->
        [one] { $n } Element ({ $size }) wird endgültig gelöscht. Das lässt sich nicht rückgängig machen.
       *[other] { $n } Elemente ({ $size }) werden endgültig gelöscht. Das lässt sich nicht rückgängig machen.
    }
empty-already = Der Papierkorb ist schon leer
empty-cancelled = Leeren abgebrochen
empty-done = Papierkorb geleert
restore-cancelled = Wiederherstellen abgebrochen
restore-nothing = Nichts wiederhergestellt
# $place: der frühere Ordner
restored-to = { $what } liegt wieder in „{ $place }“
restored = { $what } wiederhergestellt
restore-failed = Nicht alles ließ sich wiederherstellen

## Rückgängig und Wiederholen

undo-nothing = Nichts zum Rückgängigmachen
redo-nothing = Nichts zum Wiederholen
undo-failed = Rückgängig ging nicht ganz
redo-failed = Wiederholen ging nicht ganz
undo-trash =
    { $n ->
        [one] Aus dem Papierkorb zurückgeholt
       *[other] { $n } Elemente aus dem Papierkorb zurückgeholt
    }
undo-rename =
    { $n ->
        [one] Umbenennen rückgängig gemacht
       *[other] Umbenennen von { $n } Elementen rückgängig gemacht
    }
undo-create = Angelegtes in den Papierkorb verschoben
undo-copy = Kopien in den Papierkorb verschoben
undo-restore = Wiederhergestelltes liegt wieder im Papierkorb
undo-move = Verschobenes ist wieder am alten Ort
undo-link =
    { $n ->
        [one] Verknüpfung entfernt
       *[other] Verknüpfungen entfernt
    }
undo-relink = Verknüpfungen neu angelegt
redo-delete = Löschen wiederholt
redo-rename = Umbenennen wiederholt
redo-create = Anlegen wiederholt
redo-link = Verknüpfen wiederholt
redo-copy = Kopieren wiederholt
redo-move = Verschieben wiederholt
redo-compress = Komprimieren wiederholt
redo-extract = Entpacken wiederholt
redo-restore = Wiederherstellen wiederholt

## Zwischenablage, Kopieren, Verschieben, Verknüpfen

clip-copy = { $what } zum Kopieren gemerkt – Einfügen mit Strg+V
clip-cut = { $what } zum Verschieben gemerkt – Einfügen mit Strg+V
clip-unavailable = Zwischenablage nicht verfügbar
clip-empty = In der Zwischenablage sind keine Dateien
copied = { $what } kopiert
moved = { $what } verschoben
copy-cancelled = Kopieren abgebrochen
move-cancelled = Verschieben abgebrochen
copy-failed = Beim Kopieren ging nicht alles
move-failed = Beim Verschieben ging nicht alles
transfer-all-skipped = Nichts übertragen, alles übersprungen
# $text: eine der Meldungen oben
with-skipped = { $text }, { $n } übersprungen
linked = „{ $name }“ angelegt
linked-many =
    { $n ->
        [one] { $n } Verknüpfung angelegt
       *[other] { $n } Verknüpfungen angelegt
    }
link-failed = Nicht alles ließ sich verknüpfen

## Komprimieren und Entpacken

compress-title = Komprimieren
compress-body = { $what } in ein Archiv packen
compress-create = Erstellen
compress-cancelled = Komprimieren abgebrochen
compress-done = „{ $name }“ erstellt
compress-failed = Komprimieren ging nicht
format-zip = .zip – läuft überall, auch unter Windows
format-tar-gz = .tar.gz – üblich unter Linux
format-tar-xz = .tar.xz – kleiner, dauert länger
extract-title = Entpacken nach
extract-cancelled = Entpacken abgebrochen
extract-nothing = Nichts entpackt
extract-locked =
    { $n ->
        [one] { $what } braucht ein Kennwort
       *[other] { $what } brauchen ein Kennwort
    }
extracted = { $what } entpackt
extracted-to = { $what } nach „{ $place }“ entpackt
extract-failed = Nicht alles wurde entpackt
unlock-title = Kennwort zum Entpacken
unlock-body = „{ $name }“ ist verschlüsselt.
unlock-body-many = { $n } Archive sind verschlüsselt. Das Kennwort wird bei allen versucht.
unlock-wrong = Das Kennwort passt nicht.

## Anlegen und Umbenennen

create-folder = Neuer Ordner
create-file = Neue leere Datei
create-template = Neu aus „{ $name }“
create-do = Anlegen
create-failed = Anlegen fehlgeschlagen
rename-failed = Umbenennen fehlgeschlagen
name-taken = „{ $name }“ gibt es hier schon.
name-empty = Der Name darf nicht leer sein.
name-slash = Der Name darf keinen Schrägstrich „/“ enthalten.
name-dots = „.“ und „..“ sind als Name nicht erlaubt.
name-long = Der Name ist zu lang.

## Vorgänge, stehen fett vor dem, worum es geht, und im Titel des Fortschrittsfensters

verb-copy = Kopieren
verb-move = Verschieben
verb-compress = Komprimieren
verb-extract = Entpacken
verb-restore = Wiederherstellen
verb-empty = Leeren
verb-undo = Rückgängig
verb-redo = Wiederholen

## Karte „Übertragungen“ und ihr Knopf in der Statusleiste

transfers-title = Übertragungen
transfers-active = Übertragungen: { $n } aktiv
transfers-done = Übertragungen: fertig
transfers-questions =
    { $n ->
        [one] { $n } Frage
       *[other] { $n } Fragen
    }
transfers-none = Keine Übertragungen
transfers-pause-all = Alle pausieren
transfers-resume-all = Alle fortsetzen
transfer-pause = Pausieren
transfer-resume = Fortsetzen
transfer-counting = wird gezählt …
transfer-paused = angehalten
transfer-waiting = wartet
transfer-waiting-next = wartet, startet nach der Übertragung darüber
transfer-left-seconds =
    { $n ->
        [one] noch etwa { $n } Sek.
       *[other] noch etwa { $n } Sek.
    }
transfer-left-minutes =
    { $n ->
        [one] noch etwa { $n } Min.
       *[other] noch etwa { $n } Min.
    }
transfer-left-hours =
    { $n ->
        [one] noch etwa { $n } Std.
       *[other] noch etwa { $n } Std.
    }
several-places = mehrere Orte
quit-title = Übertragungen laufen noch
quit-body = Beim Beenden werden sie abgebrochen. Was schon fertig übertragen ist, bleibt erhalten; eine halb kopierte Datei wird entfernt.
quit-keep = Weiterlaufen lassen
quit-now = Abbrechen und beenden

## Gleicher Name im Ziel

conflict-title = „{ $name }“ gibt es im Ziel schon
conflict-title-folder = Im Ziel gibt es schon einen Ordner „{ $name }“
conflict-title-file = Im Ziel gibt es schon eine Datei „{ $name }“
conflict-new = Neu:
conflict-there = Im Ziel:
# Statt der Größe
conflict-folder = Ordner
conflict-all = Für alle { $n } Konflikte dieser Übertragung
conflict-replace = Ersetzen
conflict-both = Beide behalten
conflict-skip = Überspringen
# Wird vorgelesen
conflict-say = „{ $name }“ gibt es im Ziel schon. Ersetzen, beide behalten oder überspringen?

## Fortschrittsfenster

# Titel, $percent z. B. „42 %“, $verb ein Vorgang von oben
progress-title = { $percent } – { $verb }
progress-title-question = Eine Frage – { $verb }
progress-title-paused = Angehalten bei { $percent } – { $verb }
# $title: einer der Titel oben
progress-title-waiting =
    { $n ->
        [one] { $title }, { $n } wartet
       *[other] { $title }, { $n } warten
    }
progress-title-notes = Mit Hinweisen fertig
progress-title-notes-verb = Mit Hinweisen fertig – { $verb }
progress-done = { $percent } fertig
progress-question = wartet auf Antwort
progress-transfers = { $n } Übertragungen
# Wort zwischen Was und Wohin, beide stehen daneben
progress-to = nach
progress-from = Von
progress-file = Datei
progress-left = Restzeit
progress-remaining = Verbleibend
progress-left-seconds =
    { $n ->
        [one] etwa { $n } Sekunde
       *[other] etwa { $n } Sekunden
    }
progress-left-minutes =
    { $n ->
        [one] etwa { $n } Minute
       *[other] etwa { $n } Minuten
    }
progress-left-hours =
    { $n ->
        [one] etwa { $n } Stunde
       *[other] etwa { $n } Stunden
    }
progress-hide = Im Hintergrund
progress-less = Weniger Details
progress-more = Mehr Details
progress-rate = Geschwindigkeit: { $rate }
progress-failed-copy =
    { $n ->
        [one] { $n } Element nicht kopiert
       *[other] { $n } Elemente nicht kopiert
    }
progress-failed-move =
    { $n ->
        [one] { $n } Element nicht verschoben
       *[other] { $n } Elemente nicht verschoben
    }
progress-failed-extract =
    { $n ->
        [one] { $n } Element nicht entpackt
       *[other] { $n } Elemente nicht entpackt
    }
progress-failed-restore =
    { $n ->
        [one] { $n } Element nicht wiederhergestellt
       *[other] { $n } Elemente nicht wiederhergestellt
    }
progress-failed-empty =
    { $n ->
        [one] { $n } Element nicht gelöscht
       *[other] { $n } Elemente nicht gelöscht
    }
progress-failed-other =
    { $n ->
        [one] { $n } Element nicht erledigt
       *[other] { $n } Elemente nicht erledigt
    }
progress-failed-several =
    { $n ->
        [one] { $n } Element nicht übertragen
       *[other] { $n } Elemente nicht übertragen
    }
progress-failed-compress = Archiv nicht erstellt
# Für Vorleseprogramme
progress-name = Fortschritt
progress-say-state = { $what } nach { $to }, { $state }
progress-say-cancel = { $verb } abbrechen: { $what }
progress-say-chart = Verlauf der Geschwindigkeit, { $state }
progress-say-failed =
    { $n ->
        [one] Ein Element ging nicht
       *[other] { $n } Elemente gingen nicht
    }
progress-say-finished = Fertig. { $text }

## Gründe. Sie stehen hinter einem Dateinamen („Film.mkv: nicht mehr vorhanden“)

error-exists = gibt es schon
error-gone = nicht mehr vorhanden
error-gone-or-remote = nicht (mehr) vorhanden oder nicht lokal
error-not-local = nicht lokal
error-not-a-link = ist keine Verknüpfung mehr
error-template = die Vorlage „{ $name }“ oder der Ordner ist nicht mehr da
error-no-links = dieses Laufwerk kennt keine Verknüpfungen
error-restore-local = nur lokale Dateien lassen sich zurückholen
error-compress-local = nur lokale Dateien lassen sich komprimieren
error-not-in-trash = nicht mehr im Papierkorb
error-no-origin = nicht mehr im Papierkorb oder ohne Ursprungsort
error-place-taken = am alten Ort gibt es schon etwas mit diesem Namen
error-parent = der Ordner „{ $place }“ lässt sich nicht anlegen ({ $error })
error-renamed-to = liegt jetzt unter „{ $name }“
error-path-outside = ausgelassen, der Pfad führt aus dem Ordner heraus
error-link-outside = ausgelassen, der Verweis führt aus dem Ordner heraus
error-hard-link = der Verweis ließ sich nicht anlegen
error-symlink = die Verknüpfung ließ sich nicht anlegen
error-device = Gerätedatei ausgelassen
# Gründe beim Entpacken, ganze Sätze
archive-broken = Das Archiv ist beschädigt oder unvollständig.
archive-unsupported = Das Archiv ist beschädigt oder wird nicht unterstützt.
archive-method = Das Archiv ist auf eine Art gepackt, die 7z nicht kennt.
archive-volumes = Mehrteilige Archive werden noch nicht unterstützt.
archive-rar = Für dieses RAR-Archiv wird zusätzlich das Paket „7zip-rar“ gebraucht.
archive-7zip = Für dieses Archiv werden die Pakete „7zip“ und „bubblewrap“ gebraucht.
archive-empty = Das Archiv ist leer.

## Ganze Meldungen

error-copy-into-self = „{ $name }“ kann nicht in sich selbst kopiert werden.
error-move-into-self = „{ $name }“ kann nicht in sich selbst verschoben werden.
error-trash-unreadable = Papierkorb nicht lesbar: { $error }
error-compress-target = Komprimieren geht nur mit lokalen Ordnern als Ziel
error-extract-target = Entpacken geht nur in lokale Ordner.
error-read-folder = Thread nicht gestartet: { $error }

# Vorgeschlagene Namen für Neues, hier wird daraus ein Name im Dateisystem (kein „/“)
name-folder = Neuer Ordner
name-file = Neue Datei
name-archive = Archiv
# Mehrere umbenennen: „Datei 01“, „Datei 02“, …
name-numbered = Datei
# Verknüpfung neben dem Ziel
name-link = Verknüpfung mit { $name }
