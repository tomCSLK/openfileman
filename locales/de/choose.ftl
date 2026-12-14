# Auswahldialog für Browser und andere Programme

choose-title-open = Datei öffnen
choose-title-open-many = Dateien öffnen
choose-title-folder = Ordner wählen
choose-title-save = Speichern unter
# $app: Name des Programms, das fragt, z. B. „Firefox“
choose-for = für { $app }
choose-select = Auswählen
choose-save = Speichern
# $key: Tastenkürzel
choose-search = Suchen ({ $key })
choose-type = Dateityp

## Suche

choose-search-in = Suchen in
# $name: Name des geöffneten Ordners
choose-this-folder = „{ $name }“
choose-everywhere = Ganzer Rechner
choose-hits-name = Treffer
choose-no-hits = Nichts gefunden
choose-index-loading = Der Suchindex wird noch eingelesen …

## Zeile unten

choose-hits = { $n ->
    [one] { $n } Treffer
   *[other] { $n } Treffer
}
# $size: Größe zusammen, z. B. „5,8 MB“
choose-files = { $n ->
    [one] { $n } Datei ausgewählt · { $size }
   *[other] { $n } Dateien ausgewählt · { $size }
}
choose-none-fit = Keine passenden Dateien in diesem Ordner
choose-folder = Gewählt: { $path }
choose-folders = { $n ->
    [one] { $n } Ordner gewählt
   *[other] { $n } Ordner gewählt
}
choose-no-folder = Kein Ordner gewählt
choose-saves = Wird in „{ $folder }“ gespeichert
choose-saves-files = { $n ->
    [one] { $n } Datei wird in „{ $folder }“ gespeichert
   *[other] { $n } Dateien werden in „{ $folder }“ gespeichert
}
choose-taken = Gibt es hier schon.
choose-taken-folder = So heißt hier schon ein Ordner.
choose-free-name = Freien Namen nehmen
choose-replace = Ersetzen …
choose-read-only = Keine Schreibrechte in „{ $folder }“
choose-no-save-here = Hier lässt sich nichts speichern
choose-no-path = Diesen Ort können andere Programme nicht öffnen

## Rückfrage beim Ersetzen

choose-replace-title = „{ $name }“ ersetzen?
choose-replace-body = Die Datei gibt es in „{ $folder }“ schon. Ihr bisheriger Inhalt geht dabei verloren.
choose-replace-do = Ersetzen
