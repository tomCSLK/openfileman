# Dialog „Einstellungen“
settings-title = Einstellungen
settings-tab-general = Allgemein
settings-tab-view = Ansicht
settings-tab-search = Suche

## Allgemein

settings-language = Sprache
# „Language“ bleibt stehen, damit auch jemand die Auswahl findet, der kein Deutsch liest
settings-language-sub = Language · Menüs und Meldungen
settings-language-restart-sub = Gilt nach einem Neustart · Takes effect after a restart
settings-language-restart = Neu starten
# $name: die Sprache des Systems
settings-language-system = Wie das System ({ $name })
settings-language-german = Deutsch
settings-language-english = Englisch
# $error: Meldung des Systems
settings-language-restart-failed = openfileman ließ sich nicht neu starten: { $error }
settings-group-start = Start
settings-start = Neue Fenster und Tabs öffnen mit
settings-start-sub = Auch: zuletzt geöffneter Ordner oder ein eigener
settings-start-home = Persönlicher Ordner
settings-start-last = Zuletzt geöffneter Ordner
settings-start-own = Eigener Ordner …
settings-start-other = Anderer Ordner …
# Knopf im Dialog „Ordner wählen“
settings-start-choose = Auswählen
settings-group-open = Öffnen
settings-click = Dateien und Ordner öffnen mit
settings-click-sub = Bei Einfachklick markieren Strg, Umschalt oder Aufziehen
settings-click-double = Doppelklick
settings-click-single = Einfachklick
settings-group-transfers = Übertragungen
settings-progress = Fortschrittsfenster zeigen
settings-progress-sub = Geht auf, wenn Kopieren, Verschieben, Entpacken oder Komprimieren länger als eine Sekunde dauert. Der Knopf „Übertragungen“ unten im Fenster bleibt in jedem Fall.
settings-group-manager = Standard-Dateimanager
settings-manager-own = openfileman ist der Standard
settings-manager-own-sub = Ordner, USB-Sticks, Papierkorb und Super+E öffnen openfileman
# $name: der andere Dateimanager, z. B. „Dateien“ oder „Nemo“
settings-manager-back = Zurück zu „{ $name }“
settings-manager-other = „{ $name }“ ist der Standard
settings-manager-other-sub = Mit openfileman öffnen Ordner, USB-Sticks, Papierkorb und Super+E hier. „{ $name }“ bleibt installiert.
settings-manager-no-package = Umstellen geht erst, wenn openfileman als Paket installiert ist
settings-manager-use = openfileman verwenden
# Steht anstelle des Namens, wenn das System keinen anderen Dateimanager nennt
settings-manager-files = Dateimanager
# $name in den nächsten Texten: der Dateimanager der Oberfläche, „Dateien“ (GNOME, Zorin) oder „Nemo“ (Cinnamon)
settings-replace = „{ $name }“ ganz ersetzen
settings-replace-sub = Auch Startknopf, Leiste, USB-Symbol und Schreibtisch benutzen openfileman. „{ $name }“ bleibt installiert, steht aber nicht mehr im Menü und lässt sich solange nicht öffnen.
settings-replace-sub-nemo = Auch das angeheftete Symbol in der Leiste öffnet openfileman. „{ $name }“ steht nicht mehr im Menü, bleibt aber installiert und zeigt weiter die Symbole auf dem Schreibtisch.
settings-replace-first = Geht erst, wenn openfileman der Standard ist
settings-background = Im Hintergrund bereit
settings-background-sub = „Im Ordner anzeigen“ aus Browser und anderen Programmen öffnet openfileman. Startet mit der Anmeldung, braucht ohne Fenster etwa 50 MB, mit Suchindex 170 MB Speicher.
settings-choose = Auswahldialog im ganzen System
settings-choose-sub = Browser und andere Programme zeigen zum Auswählen und Speichern von Dateien das Fenster von openfileman, sonst das des Systems
settings-shell = Suche im Startmenü
settings-shell-sub = Dateien im Startmenü und in der Übersicht findet und öffnet openfileman, sonst der Dateimanager des Systems. Braucht den Suchindex.

## Meldungen, wenn das Umstellen scheitert ($error: Meldung des Systems)

settings-manager-failed = Standard ließ sich nicht eintragen: { $error }
settings-manager-not-installed = openfileman ist nicht als Paket installiert
settings-manager-none = Kein anderer Dateimanager gefunden
settings-choose-failed = Auswahldialog ließ sich nicht umstellen: { $error }
settings-shell-none = Diese Oberfläche hat keine Suche nach Art von GNOME
settings-shell-failed = Suche im Startmenü ließ sich nicht umstellen: { $error }
settings-replace-failed = Der andere Dateimanager ließ sich nicht ersetzen: { $error }
# $file: Pfad
settings-replace-foreign = Es gibt schon eine eigene Datei { $file }
settings-autostart-failed = Autostart ({ $file }): { $error }
settings-autostart-no-path = Programmpfad unbekannt

## Ansicht

settings-group-new = Neue Fenster und Tabs
settings-view = Ansicht
settings-view-sub = Auch fest: Details, Liste oder Symbole
settings-view-last = Wie zuletzt
settings-view-details = Details
settings-view-list = Liste
settings-view-icons = Symbole
settings-hidden = Versteckte Dateien zeigen
settings-hidden-sub = Jederzeit umschaltbar mit Strg+H
settings-group-thumbnails = Vorschaubilder
settings-thumbnails = Vorschaubilder erzeugen
settings-thumbnails-sub = Auch: überall oder nie. Auf Netzlaufwerken muss dafür jede Datei übertragen werden.
settings-thumbnails-local = Auf diesem Rechner
settings-thumbnails-everywhere = Überall
settings-thumbnails-never = Nie
# $reason: Satz mit Punkt, sandbox-blocked
settings-thumbnails-blocked = { $reason } Neue Bilder entstehen deshalb nicht.

## Suche

settings-group-search = Sofortsuche
settings-index = Alle Dateien im Index halten
settings-index-sub = Findet Dateien auf der ganzen Platte sofort. Ohne Index geht nur die Suche im geöffneten Ordner.
settings-network = Netzlaufwerke mit aufnehmen
settings-network-sub = Nur verbundene; das erste Einlesen kann dauern
settings-group-index = Index
settings-index-rebuild = Neu aufbauen
settings-index-off = Kein Index
settings-index-off-sub = Abgeschaltet, belegt keinen Platz
settings-index-none = Noch kein Index
settings-index-entries =
    { $n ->
        [one] { $n } Eintrag
       *[other] { $n } Einträge
    }
# $files: count-files
settings-index-scanning = Wird eingelesen … { $files }
settings-index-loading = Wird geladen …
# Die folgenden Teile stehen mit „ · “ dazwischen in einer Zeile
settings-index-current = Aktuell
settings-index-read-today = zuletzt ganz gelesen heute { $time }
settings-index-read-yesterday = zuletzt ganz gelesen gestern { $time }
settings-index-read-date = zuletzt ganz gelesen { $date } { $time }
settings-index-size = { $size } auf der Platte
settings-index-network = Netzlaufwerke werden eingelesen …
