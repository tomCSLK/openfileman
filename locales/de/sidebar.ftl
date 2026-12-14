# Seitenleiste: Orte, Laufwerke, Netz, Kontextmenüs; Laufwerke umbenennen und formatieren

side-name = Orte
side-quick = Schnellzugriff
side-desktop = Schreibtisch
side-downloads = Downloads
side-documents = Dokumente
side-pictures = Bilder
side-music = Musik
side-videos = Videos
side-settings = Einstellungen (Strg+Komma)

## Laufwerke

side-drives = Laufwerke
# Im Auswahldialog: Ordner der offenen Tabs, darunter Laufwerke und Netzlaufwerke
side-open-here = In openfileman geöffnet
side-drives-network = Laufwerke und Netz
# Das Laufwerk, auf dem das System liegt
side-system = System
side-usage = Belegung
side-used = { $used } von { $total } belegt
side-not-mounted = nicht eingebunden
side-click-mounts = Klick bindet ein
side-mount = Einbinden
side-eject = Auswerfen
side-unmount = Aushängen
side-disconnect = Trennen
side-mount-failed = „{ $name }“ ließ sich nicht einbinden: { $error }
side-disconnected = Verbindung zu „{ $name }“ getrennt
side-ejected = „{ $name }“ kann jetzt entfernt werden
side-unmounted = „{ $name }“ ausgehängt
side-busy = „{ $name }“ wird noch benutzt (ein Programm hat dort Dateien offen)
side-unmount-failed = „{ $name }“ ließ sich nicht aushängen: { $error }

## Netz

side-network = Netzwerk
side-network-none = Keine Netzlaufwerke
side-connect-tip = SMB-Freigabe, SFTP-, WebDAV- oder FTP-Server öffnen
side-offline = offline
side-connected = verbunden
side-connected-ms = verbunden · { $ms } ms
side-reachable-ms = erreichbar ({ $ms } ms), Klick verbindet
side-not-connected = nicht verbunden, Klick verbindet
side-forget = Aus der Seitenleiste entfernen
side-found = Im Netz gefunden
side-found-none = Nichts gefunden
# $address: z. B. smb://nas/
side-found-tip = { $address } · Klick öffnet, ▸ zeigt die Freigaben
side-scan = Netz absuchen
side-scanning = Netz wird abgesucht …
side-scan-tip = Server suchen, die sich im Netz melden (WS-Discovery wie bei Windows, mDNS)
# Nur für Vorleseprogramme, hinter dem Namen
side-spoken-reachable = erreichbar
side-spoken-running = läuft
# $name: Server, $error: Meldung
side-found-failed = „{ $name }“: { $error }

## Lesezeichen und Laufwerke umbenennen

bookmark-rename = Lesezeichen umbenennen
drive-rename = Laufwerk umbenennen
drive-rename-body = Das Laufwerk wird dafür kurz ausgehängt und gleich wieder eingehängt.
drive-no-label = ohne Bezeichnung
drive-new-label = Neue Bezeichnung
drive-package = Ein Paket fehlt
# $fs: Dateisystem, $package: Debian-Paket
drive-package-body = Zum Umbenennen von Laufwerken mit { $fs } braucht das System das Paket „{ $package }“. Im Terminal installieren mit:
drive-label-removed = Bezeichnung entfernt
drive-label-set = Das Laufwerk heißt jetzt „{ $label }“
drive-label-failed = „{ $name }“ ließ sich nicht umbenennen: { $error }
# $done: einer der drei Texte darüber
drive-not-back = { $done }, ließ sich aber nicht wieder einhängen: { $error }
drive-not-here = Umbenennen geht hier nicht: { $error }
drive-not-found = Laufwerk nicht gefunden
drive-not-permitted = keine Berechtigung
drive-in-use = es wird noch benutzt
drive-only-removable = Umbenennen geht nur bei Wechseldatenträgern.
drive-read-only = Das Laufwerk ist schreibgeschützt.
drive-no-filesystem = Auf diesem Laufwerk ist kein Dateisystem, das sich umbenennen lässt.
drive-fs-unsupported = Bei Laufwerken mit { $fs } lässt sich die Bezeichnung nicht ändern.

## Regeln für Bezeichnungen, unter dem Eingabefeld

label-fs-unknown = unbekannt
label-rule-fat = FAT: höchstens 11 Zeichen, ohne Umlaute, immer in Großbuchstaben
label-rule = { $fs }: höchstens { $n } Zeichen
label-rule-bytes = { $fs }: höchstens { $n } Zeichen, Umlaute zählen doppelt
label-control = Steuerzeichen sind nicht erlaubt.
label-forbidden = Das Zeichen „{ $c }“ ist nicht erlaubt.
label-fat-char = Das Zeichen „{ $c }“ geht bei FAT nicht.
label-too-long = Höchstens { $n } Zeichen.
label-too-long-bytes = Höchstens { $n } Zeichen, Umlaute zählen doppelt.

## Laufwerke formatieren

action-format-more = Formatieren …
# Zeile in der Seitenleiste: eingestecktes Laufwerk ohne lesbares Dateisystem
side-blank = nicht lesbar
side-blank-tip = Darauf ist nichts, was sich öffnen lässt. Klicken zum Formatieren.
format-title = Laufwerk formatieren
format-go = Formatieren
# $size: Größe des Laufwerks
format-size = { $size }
# $label: bisherige Bezeichnung
format-size-label = { $size } · „{ $label }“
format-used = { $used } belegt
format-drive = Wechseldatenträger
format-whole = Ganzen Datenträger neu einrichten
# $size: Größe des ganzen Datenträgers
format-whole-sub = Nicht nur diesen Teil: alles löschen und ein einziges Laufwerk mit { $size } daraus machen
format-system-kind = Dateisystem
format-about-vfat = Für fast alle Geräte, auch Auto, Fernseher und Kamera. Einzelne Dateien höchstens 4 GB.
format-about-exfat = Für Windows, Mac und Linux, auch mit großen Dateien.
format-about-ntfs = Vor allem für Windows.
format-about-ext4 = Nur für Linux. Merkt sich Rechte und Besitzer.
format-label = Bezeichnung
# $fs: Dateisystem, $package: Debian-Paket
format-package = Für { $fs } fehlt das Paket „{ $package }“. Im Terminal installieren mit: sudo apt install { $package }
format-note = Formatieren löscht alle Dateien darauf. Es geht schnell, überschreibt die alten Daten aber nicht: Mit Spezialprogrammen lassen sie sich teils noch lesen.
format-ask = „{ $name }“ formatieren?
# $name: Hersteller und Modell, $size: Größe
format-ask-drive = { $name }, { $size }
format-ask-body = Alle Dateien darauf gehen endgültig verloren. Das lässt sich nicht rückgängig machen.
format-ask-body-used = Alle Dateien darauf ({ $used }) gehen endgültig verloren. Das lässt sich nicht rückgängig machen.
# $parts: Aufzählung, z. B. „EFI“ (4 MB), ohne Namen (3 GB)
format-ask-parts = Der ganze Datenträger wird neu eingerichtet, auch diese Teile werden gelöscht: { $parts }
format-part = „{ $label }“ ({ $size })
format-part-unnamed = ohne Namen ({ $size })
format-running = „{ $name }“ wird formatiert …
format-running-sub = Bei großen Laufwerken dauert das eine Weile. Das Laufwerk bitte nicht abziehen.
format-already = Dieses Laufwerk wird gerade formatiert.
format-done = „{ $name }“ ist formatiert
format-done-unnamed = Das Laufwerk ist formatiert
# $error: Grund
format-done-not-mounted = { $done }, ließ sich aber nicht einhängen: { $error }
format-failed = Formatieren hat nicht geklappt
# $error: technischer Grund, teils englisch
format-reason = Grund: { $error }
format-failed-kept = Das Laufwerk ist unverändert.
format-failed-lost = Das Laufwerk ist jetzt vermutlich nicht lesbar. In der Seitenleiste lässt es sich noch einmal formatieren.
format-not-here = Formatieren geht hier nicht: { $error }
format-only-removable = es ist kein Wechseldatenträger
format-read-only = das Laufwerk ist schreibgeschützt
format-system = das laufende System benutzt dieses Laufwerk
format-changed = Das Laufwerk wurde inzwischen gewechselt oder verändert. Es wurde nichts formatiert.
quit-format-title = Ein Laufwerk wird noch formatiert
quit-format-body = Wird openfileman jetzt beendet, ist das Laufwerk danach vielleicht nicht lesbar und muss noch einmal formatiert werden.
quit-format-now = Trotzdem beenden
