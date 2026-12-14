# Dialoge: Ordnervergleich, Mehrere umbenennen, Eigenschaften, Öffnen mit, Ordner wählen, Verbinden, Anmelden

## Ordnervergleich

compare-title = Ordner vergleichen
compare-more = Genauer
# $state: „12/80“ oder compare-unreadable
compare-more-state = Genauer · { $state }
compare-more-tip = Unterordner oder Inhalt mitvergleichen
compare-content = Nach Inhalt
compare-content-state = Nach Inhalt · { $state }
compare-content-tip = Gleich große Dateien Byte für Byte vergleichen: gleicher Inhalt gilt als gleich, auch wenn die Zeit abweicht
compare-deep = Unterordner
compare-deep-state = Unterordner · { $state }
compare-deep-tip = Ordner, die auf beiden Seiten liegen, durch alle Ebenen mitvergleichen. Ändert ein anderes Programm etwas darin, vergleicht F5 neu.
compare-unreadable = { $n } nicht lesbar
compare-only-different = Nur Unterschiede zeigen
compare-end = Vergleich beenden (Strg+F3)
# Zähler
compare-same = { $n } gleich
compare-only-left = { $n } nur links
compare-newer-left = { $n } neuer links
compare-only-right = { $n } nur rechts
compare-newer-right = { $n } neuer rechts
compare-differs = { $n } anders
# Knopf: kopiert die Unterschiede auf die andere Seite; mit „…“ kommt vorher eine Frage
compare-none-to-left = Nichts nach links zu kopieren
compare-none-to-right = Nichts nach rechts zu kopieren
compare-to-left =
    { $n ->
        [one] { $n } Unterschied nach links kopieren
       *[other] { $n } Unterschiede nach links kopieren
    }
compare-to-right =
    { $n ->
        [one] { $n } Unterschied nach rechts kopieren
       *[other] { $n } Unterschiede nach rechts kopieren
    }
compare-to-left-ask =
    { $n ->
        [one] { $n } Unterschied nach links kopieren …
       *[other] { $n } Unterschiede nach links kopieren …
    }
compare-to-right-ask =
    { $n ->
        [one] { $n } Unterschied nach rechts kopieren …
       *[other] { $n } Unterschiede nach rechts kopieren …
    }
compare-ask =
    { $n ->
        [one] { $n } Datei klären …
       *[other] { $n } Dateien klären …
    }
compare-to-left-tip = Was nur im aktiven Bereich liegt oder dort neuer ist, nach links kopieren; ältere Dateien drüben werden erst nach Rückfrage ersetzt
compare-to-right-tip = Was nur im aktiven Bereich liegt oder dort neuer ist, nach rechts kopieren; ältere Dateien drüben werden erst nach Rückfrage ersetzt
compare-tip-ask = { $tip }. Bei „anders“ wird vorher gefragt, welche Seite gilt
# Frage bei gleicher Zeit und verschiedenem Inhalt
compare-side = Welche Seite gilt?
compare-side-body =
    { $n ->
        [one] Diese Datei trägt auf beiden Seiten dieselbe Zeit, ist aber verschieden. Die Fassung der anderen Seite wird ersetzt und lässt sich nicht zurückholen.
       *[other] Diese Dateien tragen auf beiden Seiten dieselbe Zeit, sind aber verschieden. Die Fassung der anderen Seite wird ersetzt und lässt sich nicht zurückholen.
    }
compare-side-more-left =
    { $n ->
        [one] Dazu geht { $n } Unterschied nach links.
       *[other] Dazu gehen { $n } Unterschiede nach links.
    }
compare-side-more-right =
    { $n ->
        [one] Dazu geht { $n } Unterschied nach rechts.
       *[other] Dazu gehen { $n } Unterschiede nach rechts.
    }
compare-keep-none = Auslassen
compare-keep-left = Links gilt
compare-keep-right = Rechts gilt
compare-for-all = Für alle
compare-and-more = … und { $n } weitere, dafür gilt „Für alle“
compare-sizes = links { $left }, rechts { $right }
compare-size-both = beide { $size }, anderer Inhalt

## Mehrere umbenennen

many-title = { $n } Elemente umbenennen
many-tab-replace = Ersetzen
many-find = Suchen
many-with = Ersetzen durch
many-exact = Groß-/Kleinschreibung beachten
many-tab-number = Nummerieren
many-template = Name, # steht für die Nummer
many-start = Beginnen bei
many-number-note = „##“ gibt zwei Stellen (01, 02 …), ohne # kommt die Nummer ans Ende. Die Reihenfolge ist die der Ansicht, die Endung bleibt.
many-tab-case = Groß/klein
# So geschrieben, wie die Namen danach aussehen
many-lower = kleinbuchstaben
many-upper = GROSSBUCHSTABEN
many-words = Jedes Wort Groß
many-tab-date = Datum
many-date = Datum
many-date-taken = Aufnahme, sonst Änderung
many-date-modified = Änderungsdatum
many-date-form = Form
many-date-place = Stelle
many-date-instead = Statt des Namens
many-date-before = Vor dem Namen
many-date-after = Hinter dem Namen
many-date-note = Das Aufnahmedatum steht in Fotos (JPEG, HEIC, TIFF, RAW, PNG, WebP). Gleiche Namen bekommen „ (2)“, „ (3)“ …, die Endung bleibt.
many-date-fallback = kein Aufnahmedatum, Änderungsdatum genommen
many-date-reading = Aufnahmedaten werden gelesen …
many-unchanged = Noch keine Änderung
many-will =
    { $n ->
        [one] { $n } Element wird umbenannt
       *[other] { $n } Elemente werden umbenannt
    }
many-bad =
    { $n ->
        [one] { $n } Name geht so nicht
       *[other] { $n } Namen gehen so nicht
    }
many-done =
    { $n ->
        [one] { $n } Element umbenannt
       *[other] { $n } Elemente umbenannt
    }
many-failed = Umbenennen ging nicht ganz
# Problem unter einem neuen Namen
many-hidden = Ein Punkt am Anfang versteckt die Datei
many-twice = doppelt

## Eigenschaften

props-failed = Eigenschaften nicht lesbar: { $error }
props-files = Dateien
props-folders = Ordner
props-counting = wird gezählt …
props-unreadable = { $text } ({ $n } nicht lesbar)
props-link = Verknüpfung auf
props-accessed = Zuletzt geöffnet
props-free = Freier Platz
props-none = Kein Zugriff
props-file-read = Nur lesen
props-file-write = Lesen und schreiben
props-folder-read = Nur ansehen
props-folder-write = Ansehen und ändern
# Dateien und Ordner zusammen
props-mixed-read = Lesen
props-mixed-write = Lesen und ändern
props-different = unterschiedlich
props-different-items = unterschiedlich ({ $items })
# $user: Benutzername
props-only-user = Nur { $user } kann die Rechte ändern.
props-only-owner = Nur der Besitzer kann die Rechte ändern.
props-not-yours =
    { $foreign ->
        [one] { $foreign } der { $n } Elemente gehört nicht dir.
       *[other] { $foreign } der { $n } Elemente gehören nicht dir.
    }
props-owner = Besitzer
props-group = Gruppe
props-others = Andere
props-various = verschiedene
props-run = Als Programm ausführen
props-run-some = bei manchen an
props-summary = Zusammengefasst
props-rights-failed = Rechte nicht geändert: { $error }
props-rights-failed-some = Rechte bei { $n } von { $total } Elementen nicht geändert: { $error }

## Öffnen mit

apps-open-failed = Öffnen fehlgeschlagen: { $error }
apps-default = Standard
apps-fitting = Passende Anwendungen
apps-all = Alle Anwendungen
apps-search = Anwendung suchen
# $kind: Dateityp, z. B. „PDF-Dokument“
apps-always = Immer für diesen Typ verwenden ({ $kind })
apps-always-tip = Trägt die Anwendung im System als Standard für { $type } ein
apps-set = { $kind }: öffnet ab jetzt mit „{ $app }“
apps-set-failed = Standard ließ sich nicht eintragen: { $error }

## Ordner wählen

pick-up = Übergeordneter Ordner (Alt+Hoch)
pick-new = Neuer Ordner (Strg+Umschalt+N)
pick-list = Ordner
pick-empty = Keine Unterordner
pick-unreadable = Der Ordner lässt sich nicht lesen.
pick-target = Ziel: { $path }
pick-local-only = Nur Ordner auf diesem Rechner
pick-no-folder = Kein Ordner
pick-read-only = Keine Schreibrechte
pick-unreachable = Nicht erreichbar

## Mit Server verbinden

connect-title = Mit Server verbinden
connect-address = Adresse
connect-server = Server
connect-example = z. B. smb://rechner/freigabe oder sftp://benutzer@rechner/ordner
connect-smb = Windows-Freigabe, NAS
connect-sftp = SSH-Server
connect-webdav = WebDAV über HTTPS
connect-ftp = FTP-Server
connect-remember = In der Seitenleiste merken
connect-saved = Gespeichert
connect-found = Im Netzwerk gefunden
connect-found-sub = Server, die sich im Netz melden (WS-Discovery wie bei Windows, mDNS)
connect-again = Erneut suchen
connect-searching = Suche im Netzwerk …
connect-none-sub = Adresse oben selbst eingeben, z. B. smb://rechner/
connect-note = Benutzer und Passwort werden beim Verbinden abgefragt; gemerkte Passwörter liegen im Schlüsselbund.
connect-checking = prüfe …
connect-answers = „{ $host }“ antwortet ({ $ms } ms)
connect-not-saved = Lesezeichen konnten nicht geschrieben werden
address-missing = Adresse fehlt
address-scheme-missing = Adresse mit Art angeben, z. B. smb://rechner/freigabe oder sftp://rechner/
address-scheme-unknown = Diese Art wird nicht unterstützt (smb, sftp, ftp, dav, davs, afp, nfs)
address-host-missing = Rechner fehlt

## Anmelden

login-title = Anmelden
login-share = Freigabe „{ $name }“
login-account = Mit Benutzerkonto
login-guest = Als Gast
login-user = Benutzer
login-domain = Domäne (meist leer lassen)
login-password = Passwort
login-rejected = Benutzer oder Passwort falsch
login-rejected-body = Der Server hat die Anmeldung abgelehnt. Bitte Benutzer und Passwort prüfen.
login-remember = Passwort merken
login-remember-sub = im Schlüsselbund
login-remember-no = Nicht merken
login-remember-session = Bis zum Abmelden
login-remember-always = Dauerhaft
login-hint = Enter verbindet, Esc bricht ab.
login-busy = Verbinde …
