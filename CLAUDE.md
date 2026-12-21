# CLAUDE.md – openfileman (bis 2026-12-11 Arbeitstitel „Dateimanager“)

Sprache: Deutsch. Stand: 2026-12-21 (**Entwurf**, noch nicht abgenommen; Toolkit GTK4 festgelegt; UI-Entwurf abgenommen und verbindlich (`PLAN.md` Abschnitt 5); Phase 1 umgesetzt, Test durch den Nutzer offen; **Phase 2 umgesetzt** (Dateioperationen, Schritte in `PLAN.md`), 2.1 (Neu, Umbenennen, Papierkorb, Löschen, Rückgängig), 2.2 (Zwischenablage, Kopieren, Verschieben, Übertragungen mit Konfliktfrage), 2.3 (Ziehen und Ablegen), 2.4 (Kontextmenü, Öffnen mit, Terminal, Komprimieren), 2.5 (Mehrere umbenennen, Eigenschaften und Rechte) und 2.6 (Ordnervergleich) umgesetzt, damit Phase 2 vollständig; Test durch den Nutzer offen; **Phase 3** (Netz und Server) umgesetzt: 3.1 (Verbinden, schnelles Scheitern, Statuspunkte, „Mit Server verbinden …“), 3.2 (Einbinden, Auswerfen, Trennen, Kontextmenü der Seitenleiste) und 3.3 (Server im Netz finden) umgesetzt, damit Phase 3 vollständig; Test durch den Nutzer offen; **Phase 4** (Sofortsuche) begonnen: 4.1 (Index im Kern), 4.2 (Oberfläche der Sofortsuche, Strg+Umschalt+F) und 4.3 (Index aktuell halten, „+ Netzlaufwerke“) umgesetzt, damit Phase 4 vollständig; Test durch den Nutzer offen; **Zwischenphase 4b** (offene Punkte vor Phase 5): 4b.1 (Tabs ziehen, Strg+Umschalt+T, Ablegen auf Tabs, Verweilen beim Ziehen), 4b.2 (Rechte für mehrere, Umbenennen nach Datum/EXIF, Vergleich nach Inhalt) und 4b.3 (eigener Anmelde-Dialog, „Im Netz gefunden“ in der Seitenleiste, „Netz absuchen“) und 4b.4 (Inhaltssuche, ohne Textindex) umgesetzt, damit Zwischenphase 4b vollständig, Test durch den Nutzer offen; **Phase 5** (Vorschau): 5.1 (Vorschaubilder), 5.2 (Schnellansicht, Leertaste), 5.3 (Text, Code, Markdown in der Schnellansicht), 5.4 (PDF und Archive) und 5.5 (Office, Video, Musik) umgesetzt, damit Phase 5 vollständig; Test durch den Nutzer offen; **Phase 6** (Einbindung und Paket) begonnen: 6.1 („Im Ordner anzeigen“, Hintergrundbetrieb), 6.2 (Entpacken), 6.3 (Einstellungen), 6.4 (Standard-Dateimanager) und 6.5 (Paket: Symbol, Beschreibung, Aktualisieren im Betrieb) umgesetzt, damit Phase 6 vollständig, Test durch den Nutzer offen; **Phase 7** (Feinschliff) begonnen: 7.2 (Sofortsuche: Orte, Schnellansicht) umgesetzt, 7.1 (Papierkorb) und 7.3 (Duplizieren, Verknüpfung, Vorlagen, Wiederholen, Alt beim Ablegen) umgesetzt, Test durch den Nutzer offen; 7.3a (Symbol E „Ordner mit o“, AppArmor-Profil im Paket, Meldung bei gesperrter Sandbox) umgesetzt und bei GitHub auf Ubuntu 24.04 geprüft, 7.4 (Ordnervergleich mit Unterordnern, Frage „Welche Seite gilt?“) umgesetzt, am NAS vom Nutzer getestet (Tempo in Ordnung), Strg+F3 unter Wayland danach korrigiert; 7.5 (Bedienbarkeit: Vorlesenamen, hoher Kontrast, große Schrift, schmale Fenster ab 680 px) umgesetzt, Test durch den Nutzer offen; **7.6** (Prüfrunde) begonnen: Prüfliste liegt in `~/Dokumente/openfileman-Pruefliste-0.3.3.docx`, Rückmeldung des Nutzers fast vollständig (`PLAN.md`); **7.7** (Wünsche daraus): 7.7a (eigener Dialog „Ordner wählen“) und 7.7b (Laufwerksbezeichnung ändern) sowie die Speicher-Korrektur umgesetzt, Test durch den Nutzer offen, 7.7c (Formatieren) umgesetzt und angenommen 2026-12-14; Repo seit 2026-12-13 öffentlich, erstes Release **v0.4.0**, aktuell **v0.6.3**; **7.8** (Fortschrittsfenster beim Kopieren) umgesetzt, Test durch den Nutzer offen; **Phase 8** (mehrsprachige Oberfläche): 8.1 (Grundlage, Einstellungen als Muster), 8.2 (Hauptfenster), 8.3 (Dialoge und Kern), 8.4 (Region, Sortierung, Suchkürzel, Sprachwahl in den Einstellungen) und 8.5 (Prüfung, Paket, README) umgesetzt, damit Phase 8 vollständig, Durchsicht der englischen Texte und Test durch den Nutzer offen; **Phase 9** (Bedienbarkeit, je Wunsch ein Schritt): 9.1 (Tabs ganz oben mit den Fensterknöpfen, Adresse darunter) und 9.2 (Feinschliff der Gestaltung: Ausrichtung, Abstände, Pfeile) umgesetzt und angenommen, 9.3 (Tab aus dem Fenster ziehen öffnet ein neues Fenster, auf ein anderes Fenster ziehen) und 9.4 (neuer Tab öffnet den Startordner) umgesetzt, erschienen als v0.6.2; weitere Wünsche möglich; **Phase 10** (openfileman im ganzen System): 10.1 (Auswahldialog für Browser und andere Programme, mit Ordnerbaum), 10.2 (Suche im Startmenü und in der Übersicht) und 10.3 („Dateien“ ganz ersetzen: Startknopf, Leiste, USB-Symbol, Schreibtisch) umgesetzt, damit Phase 10 vollständig, als Testpaket angenommen und als v0.6.0 erschienen; **Phase 11** (gemeldete Fehler): 11.1 (geänderte Einträge bleiben veraltet stehen) und 11.2 (Klick ins Leere hebt die Auswahl auf) umgesetzt, als Testpaket angenommen und als v0.6.1 erschienen; **Phase 12** (andere Derivate, zuerst Linux Mint 27 mit Cinnamon) begonnen: 12.1 (Absturz beim Ende des Sitzungsbusses), 12.2 (Terminal unter Mint), 12.3 (Nemo ersetzen, „Im Ordner anzeigen“) 12.4 (wirkungslose Schalter, README) und 12.5 (Laufwerke aus `fstab` ohne Aushängen) umgesetzt, vom Nutzer getestet und als v0.6.3 erschienen).

## Ziel

Eigener Dateimanager für Linux, auf die Bedürfnisse des Nutzers zugeschnitten, als Baustein einer späteren eigenen
Linux-Distribution (nur eine Überlegung). Anlass: Nautilus (Zorin) und Nemo genügen nicht. Vorbild für Tempo und Ideen ist Arke
(Windows-Dateimanager in Rust/GPUI, siehe unten), übernommen werden nur Ideen, kein Code.

Muss-Liste (Nutzer, 2026-12-09):
1. **Schnelle Suche:** Sofortsuche über die ganze Platte, Filter nach Typ, Größe, Datum.
2. **Zwei Fenster und Tabs:** geteilte Ansicht, Tabs, Ordner vergleichen.
3. **Netz und Server:** SMB-Freigaben (NAS), SFTP zum Server, schnelles Scheitern, wenn etwas offline ist.
4. **Tastatur und Tempo:** alles per Tastatur, die Oberfläche friert nie ein, große Ordner flüssig,
   Kopier-Warteschlange.

Zielsystem: **Zorin OS 18** (GNOME, Wayland), dort bleibt der Nutzer. Ziel ist, einzelne GNOME-Programme, die ihm
nicht gefallen, durch eigene zu ersetzen; Pakete als `.deb`, Debian-Basis bleibt. Eine eigene Distro (Debian 13+
mit COSMIC) ist nur eine Überlegung, keine Festlegung und kein Vorhaben (Nutzer, 2026-12-09).

## Bauen und starten

```
cargo build --release -p dm-app          # Programm: target/release/openfileman [ORDNER|URI …] (je Angabe ein Tab)
cargo test --workspace                   # Tests (Kern)
cargo clippy --workspace --all-targets   # ohne Warnungen halten
cargo deny --workspace check             # Lizenzen, Herkunft, bekannte Lücken der Abhängigkeiten (deny.toml)
dev/sandbox-pruefen.sh target/release/openfileman frei   # Vorschaubild, PDF, 7z, Text im PDF mit dem fertigen Programm;
                                         # „gesperrt“ erwartet stattdessen die Meldungen (dafür ein bwrap in PATH, das mit 1 endet)
python3 -I dev/third-party-licenses.py   # nach jeder Änderung an Cargo.lock: THIRD-PARTY-LICENSES.txt neu schreiben
dev/release.sh                           # Release-Paket bauen und prüfen (target/dist/); veröffentlichen nur auf Ansage
cargo deb -p dm-app                      # (leert vorher target/debian/, auch mit -o; ältere Pakete sichern)
                                         # Testpaket target/debian/openfileman_<version>-1_amd64.deb (Programm, dazu
                                         # aus packaging/linux/ Menüeintrag, Symbole, Beschreibung …metainfo.xml; Standard wird es erst in den Einstellungen)
DM_ZEIT=1 target/release/openfileman …  # Lade- und Live-Zeiten zusätzlich im Terminal
DM_SCHNAPPSCHUSS=/pfad/bild.png [DM_SCHNAPPSCHUSS_MS=3000] [DM_MARKIEREN=name] \
  [ADW_DEBUG_COLOR_SCHEME=prefer-dark] target/release/openfileman ORDNER   # Fenster als PNG, zum Abgleich mit dem Entwurf
  # dazu optional DM_AKTIONEN="new-tab,next-tab,select-tab(0)": Fensteraktionen vor dem Schnappschuss
  # DM_SCHNAPPSCHUSS_DIALOG=1: eigenes Fenster statt Hauptfenster; DM_EINSTELLUNGEN=datei.ini: Einstellungen
  # aus/in diese Datei (sonst im Prüfmodus weder gelesen noch geschrieben; echte: ~/.config/openfileman/)
  # DM_EINGABE="Name": Text ins nächste Namensfeld und bestätigen; DM_ANTWORT=delete: nächste Rückfrage
  # beantworten; ein offenes Popover kommt zusätzlich als bild-popover.png
  # DM_KONFLIKT=ersetzen|beide|ueberspringen[,alle]: Konfliktfragen beim Kopieren beantworten
  # DM_ABLEGEN_AN="x,y": Ablegeziel an der Stelle zeigen; DM_ABLEGEN="QUELLE|…>ZIEL[,verschieben|,verknuepfen|,fragen]": ablegen
  # Aktion context-menu öffnet das Kontextmenü, DM_MENUSEITE=apps gleich „Öffnen mit“ bzw. vorlagen; DM_TERMINAL=PROGRAMM
  # DM_MARKIEREN="a|b|c" markiert mehrere; DM_UMBENENNEN="ersetzen|SUCHEN|DURCH" bzw. "nummer|VORLAGE|START"
  # bzw. "gross|klein|GROSS|wort" bzw. "datum|QUELLE|FORM|STELLE" (je ab 0) füllt „Mehrere umbenennen“
  # (DM_ANTWORT=rename bestätigt);
  # Aktionen extract und extract-to (Ziel DM_ENTPACKEN_NACH=ORDNER); DM_KENNWORT=… mit DM_ANTWORT=extract für Verschlüsseltes
  # DM_RECHTE="g0,o1,x1" stellt im Eigenschaften-Dialog Rechte um (u/g/o Stufe 0–2, x Ausführbar)
  # DM_RECHTS=ORDNER: Ort des rechten Bereichs beim Teilen; Aktion compare (Strg+F3) vergleicht,
  # DM_NUR_UNTERSCHIEDE=1 hakt „Nur Unterschiede zeigen“ an, DM_NACH_INHALT=1 „Nach Inhalt“, DM_UNTERORDNER=1 „Unterordner“ (offen: Menü aufgeklappt);
  # compare-copy kopiert die Unterschiede, DM_SEITE=links|rechts mit DM_ANTWORT=copy beantwortet „Welche Seite gilt?“
  # Dialoge fehlen im Bild, solange Animationen an sind: gtk-enable-animations=0 in ~/.config/gtk-4.0/settings.ini des eigenen HOME
  # DM_SEITENMENUE="Name" bzw. "Name>Eintrag": Kontextmenü einer Zeile der Seitenleiste öffnen bzw. wählen
  # DM_LESEZEICHEN=DATEI: Netz-Lesezeichen aus/in diese Datei; Aktion connect-server, DM_ADRESSE=URI füllt die
  # Adresse, DM_ANTWORT=connect verbindet
  # Aktion search-everywhere (Strg+Umschalt+F) öffnet die Sofortsuche; DM_SUCHE="Text" füllt sie,
  # DM_SUCHBEREICH=ordner|persoenlich, DM_SUCHORT=N wählt den N-ten Ort, DM_ANTWORT=open|folder öffnet den
  # ersten Treffer; DM_INDEX_WURZEL=ORDNER[:…] und DM_INDEX_HOME=ORDNER: Index nur über diese Ordner
  # (im Prüfmodus wird der Zwischenspeicher ~/.cache/openfileman/index.bin weder gelesen noch geschrieben)
  # DM_SUCHMODUS=inhalt stellt auf Inhaltssuche, DM_SUCHFOLGE="text|@inhalt|@name|@ab|…" mit DM_SUCHFOLGE_MS=300
  # (@schnell: Schnellansicht) tippt bzw. schaltet nacheinander und schreibt je Schritt die Zählzeile ins Terminal
  # DM_SUCHNETZ=1 schaltet „+ Netzlaufwerke“ ein, DM_INDEX_NETZ=ORDNER[:…] ersetzt die Netzorte
  # DM_TAB_ZIEHEN="VON>NACH" zieht einen Tab (ab 0) über die Mitte eines anderen; DM_ABLEGEN mit ZIEL tab:N
  # legt in den Ordner des N-ten Tabs; DM_ABLEGEN_AN mit DM_VERWEILEN=1 verweilt dort (Ordner öffnet sich)
  # Tab herausziehen bzw. auf ein anderes Fenster (9.3) nur mit echter Maus prüfbar; DM_ZEIT=1 nennt dabei Abbruch und „außerhalb“.
  # Mit Zorins Schreibtisch-Symbolen prüfen: enabled-extensions ['zorin-desktop-icons@zorinos.com'] im Test-dconf (sonst fehlt deren Fenster)
  # DM_ANMELDEN="benutzer|passwort[|domäne]" beantwortet den Anmelde-Dialog (Versuche mit „;“, gast, abbrechen;
  # merkt nie), DM_NETZFUND="name|art|rechner[|port];…" ersetzt die Netzsuche, DM_AUFKLAPPEN="Name" klappt
  # einen gefundenen Server auf
  # DM_ANWENDUNG="Name[|immer]" wählt im Dialog „Öffnen mit“ (|immer trägt den Standard wirklich ein, dafür
  # XDG_CONFIG_HOME auf einen Testordner setzen)
  # Vorschaubilder: XDG_CACHE_HOME=ORDNER nimmt eine eigene Ablage (sonst wird auch im Prüfmodus die echte
  # ~/.cache/thumbnails benutzt); DM_ZEIT=1 nennt jedes neu erzeugte Bild mit Dauer
  # Aktion quick-look öffnet die Schnellansicht, DM_SCHNELLTASTEN="Right,plus,r,R,Escape" drückt dort Tasten;
  # DM_MARKIEREN wirkt erst gut 1 s nach dem Start, davor ist die Aktion gesperrt: DM_AKTIONEN="x,x,x,x,x,x,quick-look"
  # (x = unbekannte Aktion, wartet 0,25 s) und DM_SCHNAPPSCHUSS_MS=6000
  # Echte Tasten ohne Bildschirm: gtk4-broadwayd und GDK_BACKEND=broadway, beide mit eigenem XDG_RUNTIME_DIR und
  # DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent (sonst greifen gvfs und Portal in die laufende Sitzung)
  # DM_MASSE=1: was die Mindestbreite bestimmt, „ZU BREIT“ bzw. „DIALOG ZU BREIT“, wenn etwas nicht passt (Breite über `breite=` in DM_EINSTELLUNGEN)
  # DM_MASSE=2: Reihen, deren Teile nicht auf einer Höhe stehen („SCHIEF“) oder leicht verschieden hoch sind („HOEHE“; gewollt: Tabs, Schließen-Knöpfe)
  # Broadway zeigt nicht alle Tastenfehler (Strg+F3 gegen F3). Echte Wayland-Tasten: in dbus-run-session mit eigenem HOME und
  # XDG_RUNTIME_DIR `gnome-shell --headless --wayland --no-x11 --virtual-monitor 1500x950 --wayland-display NAME` starten und Tasten
  # über org.gnome.Mutter.RemoteDesktop (CreateSession, Start, NotifyKeyboardKeycode) schicken. Maus ebenso (NotifyPointerMotionRelative, vorher
  # accel-profile flat; NotifyPointerButton 0x110 links, 0x112 Mitte), damit auch Ziehen und Ablegen; Bildschirmfotos mit --unsafe-mode über
  # org.gnome.Shell.Screenshot. Gesten immer so prüfen: die Prüfhilfen (DM_TAB_ZIEHEN …) umgehen sie. Die Zorin-Leiste liegt unten
  # Hintergrunddienst prüfen: `hintergrund=true` in der einstellungen.ini eines eigenen HOME, dann in dbus-run-session mit
  # Broadway `openfileman --gapplication-service` starten und org.freedesktop.FileManager1 per gdbus aufrufen
  # Aktion settings öffnet die Einstellungen, DM_EINSTELLUNGSSEITE=ansicht|suche gleich diese Seite. „openfileman verwenden“
  # ändert die echte ~/.config/mimeapps.list, zum Prüfen deshalb eigenes HOME (Menüeintrag nach .local/share/applications)
  # Papierkorb NIE außerhalb einer Abriegelung prüfen (bwrap, echter Papierkorb ausgeblendet): empty-trash leert den echten
  # DM_ABBILD=1 lässt „Umbenennen …“ (DM_SEITENMENUE="NAME>Umbenennen …", DM_EINGABE, DM_ANTWORT=rename) auch für eingehängte
  # Abbilder zu (`udisksctl loop-setup -f bild.img`, nach jedem Einhängen Loop.SetAutoclear false, sonst löst sich das Gerät beim
  # Aushängen). Umbenennen und Formatieren NIE an echten Laufwerken prüfen
  # Abbilder gelten UDisks2 als Systemgerät: Formatieren (nicht Umbenennen) fragt dort nach dem Passwort des Nutzers. Auch `busctl` fragt von sich
  # aus, immer `--allow-interactive-authorization=no`. Formatieren deshalb am nachgebildeten Dienst prüfen: eigener `dbus-daemon` als Systembus
  # (DBUS_SYSTEM_BUS_ADDRESS), Python-Dienst `org.freedesktop.UDisks2` mit `mkfs` auf Abbilddateien, alles in `unshare -Ump --map-current-user --keep-caps`
  # mit eigenem tmpfs auf /media; Einhängen = tmpfs mit Quelle /dev/ttyN (gvfs ordnet über die Gerätenummer zu). Auch gnome-shell --headless läuft darin.
  # DM_FORMATIEREN="dateisystem|bezeichnung[|ganz]" füllt den Dialog (DM_SEITENMENUE="NAME>Formatieren …"), DM_ANTWORT=format bestätigt beides; im Prüfmodus
  # weigert sich das Programm ohne eigenen Systembus, echte Laufwerke zu formatieren. Startordner HOME, sonst liegen die Laufwerkszeilen außer Sicht
  # DM_FORTSCHRITT=laeuft|kompakt|pause|frage|mehrere|fehler|zaehlt|umbenennen: Fortschrittsfenster mit erfundenen Angaben (mit
  # DM_SCHNAPPSCHUSS_DIALOG=1). Unter Broadway schrumpft ein Fenster im Bild nicht (leerer Rest unten bei „fehler“), unter Wayland schon
  # Echte Übertragungen sind auf der SSD zu schnell zum Ansehen: per LD_PRELOAD copy_file_range bremsen
  # Auswahldialog (10.1) prüfen: eigene Sitzung mit echtem Portal, nie die laufende. `unshare -Umnpf --mount-proc --kill-child --map-current-user --keep-caps`, darin per `mount --bind`
  # einen Ordner mit gnome.portal, gtk.portal und packaging/linux/openfileman.portal über /usr/share/xdg-desktop-portal/portals, target/release/openfileman über
  # /usr/bin/openfileman und einen Testordner über ~, dann `setpriv --inh-caps=-all --ambient-caps=-all dbus-run-session`, gnome-shell --headless,
  # `dbus-update-activation-environment`, /usr/libexec/xdg-desktop-portal -v. D-Bus-Datei nach .local/share/dbus-1/services, in .config/xdg-desktop-portal/
  # gnome-portals.conf FileChooser=openfileman. Aufruf mit Gio: org.freedesktop.portal.FileChooser (OpenFile, SaveFile, SaveFiles), oder Chrome mit eigenem
  # --user-data-dir, --no-sandbox --ozone-platform=wayland. Kein bwrap: darin sperrt sich die Sandbox für Vorschaubilder. index.bin im Testordner vorher löschen
  # `-pf --mount-proc` ist Pflicht, sobald gnome-shell mit Zorins Erweiterungen läuft: die Schreibtisch-Symbole beenden beim Start alle `ding.js`, die sie in
  # /proc finden, also auch die der echten Sitzung (am 2026-12-14 mehrfach passiert, sie starten von selbst neu)
  # Suche im Startmenü (10.2) prüfen: dieselbe Sitzung, dazu einen Ordner mit allen *.ini und unserer über /usr/share/gnome-shell/search-providers binden, D-Bus-Datei
  # nach .local/share/dbus-1/services. Super öffnet dort die Übersicht, Klick auf den Startknopf das Zorin-Menü. Fenster samt Fokus nennt org.gnome.Shell.Eval
  # „Dateien“ ersetzen (10.3) prüfen: dieselbe Sitzung, GIO_USE_VFS=gvfs (Papierkorb, Rückgängig, Symbolpositionen; mit `local` fehlen sie), Papierkorb und HOME sind
  # die des Testordners. Belegung dort US: Strg+Z ist die Taste Y. Symbolplätze nennt `gio info -a metadata::nautilus-icon-position`; `busctl --user status org.gnome.Nautilus` den Besitzer
  # DM_SPRACHE=en|de: Sprache der Oberfläche, geht vor der Einstellung; die Region (Datum, Zahlen, Sortierung) stellt LC_ALL=en_US.UTF-8
  # DM_LANGE_TEXTE=1: alle Texte etwa 40 % länger (Platz für weitere Sprachen). DM_SEITENMENUE erwartet die Texte der eingestellten Sprache
  # Aktionen u. a.: copy, cut, paste, copy-to-other, move-to-other, transfers (Karte öffnen), split, undo, redo, duplicate, link,
  # restore-tab, move-tab-left, move-tab-right
```
Schriftgrößen in `style.css` immer in pt, nie px (11 px im Entwurf = 8.25pt), Hinweise über `access::toast`.
Aufklapp-Pfeile immer als Winkel: eigene Symbole in `crates/dm-app/icons/` (`build.rs` packt sie ein); neue `adw::ComboRow` über `access::combo_arrow`.
Texte der Oberfläche (auch Meldungen aus `dm-core`) nie im Programm, sondern `tr!("name", wert = …)` und der Text in `locales/de/` **und** `locales/en/`
(`cargo test -p dm-i18n` prüft beides gegeneinander). Keine Sätze aus Teilen zusammensetzen, Mehrzahl im Katalog.
Datum, Uhrzeit und Reihenfolge von Namen nur über `region::date`/`time` und `sort::order` (Region des Systems, nicht Sprache).
Tastenkürzel im Programm sprachneutral („Ctrl+Shift+C“) und über `shortcuts::spell` anzeigen. Neue `.ftl`-Dateien in `CATALOGS` (`dm-i18n`) eintragen.
Aufbau: `crates/dm-i18n` (Kataloge, Sprachwahl, Zahlen), `crates/dm-core` (Einträge, Ordner lesen im Hintergrund, Sortieren, Region des Systems in `region.rs`, Dateitypen und Namen für den Auswahldialog in `choose.rs`, `portals.conf` des Nutzers in `portals.rs`, Unterordner für den Baum in `tree.rs`, Dateiaufträge in `ops.rs`, Kopieren/Verschieben in `transfer.rs`, Tempo-Verlauf in `tempo.rs`, Komprimieren in `archive.rs`, Entpacken in `unpack.rs`, Mehrfach-Umbenennen in `rename.rs`, Ordnergröße in `usage.rs`, Ordnervergleich in `compare.rs`, Netzorte (Probe, Lesezeichen) in `net.rs`, Server im Netz finden in `discover.rs`, Suchindex in `index.rs`, Inhaltssuche in `content.rs`, Text aus PDF/Office/Text in `extract.rs`, Papierkorb (Wiederherstellen, Leeren) in `trash.rs`, Vorlagen in `templates.rs`, Regeln für Laufwerksbezeichnungen in `label.rs`, was sich formatieren lässt in `disks.rs`, Anfang von Textdateien in `plain.rs`, Markdown in `markdown.rs`, Suchtext und Kurzsyntax in `query.rs`, Vorschaubilder (Ablage, Programme) in `thumbs.rs`, fremde Programme in der Sandbox in `sandbox.rs`, PDF-Seiten in `pdf.rs`, Inhalt von Archiven in `contents.rs`, Office-Text für die Schnellansicht in `office.rs`; kein GTK), `crates/dm-app`
(GTK4/libadwaita; `window.rs` Fenster mit Adress-, Befehls- und Statusleiste, `pathbar.rs` Brotkrumen-Pfadleiste,
`pane.rs` Ansichtsbereich (Details, Liste, Symbole), `sidebar.rs` Seitenleiste mit Ordnerbaum, `tabs.rs` Tableiste (oberste Zeile, mit Fensterknöpfen), `preview.rs` Vorschaubereich, `quicklook.rs` Schnellansicht (auch Video und Musik), darin `textpage.rs` Text, Code, Markdown und Office, `pdfpage.rs` PDF, `archivepage.rs` Archive, `thumbs.rs` Vorschaubilder und Kachel der Symbolansicht, `split.rs` geteilte Ansicht (Bereiche je Tab), `settings.rs` gemerkte Einstellungen, `prefs.rs` Dialog „Einstellungen“, `access.rs` Vorlesenamen, Ansagen, Textgröße, Stilregeln laden (`kontrast.css` bei hohem Kontrast), `bus.rs` Namen auf dem D-Bus halten und beobachten (nie `gio::bus_own_name_on_connection` oder `gio::bus_watch_name…`: Absturz beim Ende des Busses), `service.rs` „Im Ordner anzeigen“ (D-Bus), Hintergrundbetrieb (auch Neustart nach einer Aktualisierung) und Standard-Dateimanager, `fileops.rs` Dateioperationen und Zwischenablage, `transfers.rs` Übertragungen (Knopf und Karte), `progress.rs` Fortschrittsfenster mit Diagramm, `dnd.rs` Ziehen und Ablegen, `contextmenu.rs` Kontextmenü, `masse.rs` Prüfhilfe DM_MASSE, `language.rs` Sprache beim Start (Neustart in `service.rs`), `launch.rs` Terminal, „Öffnen mit“, Öffnen und Programme ausführen, `folderpick.rs` Dialog „Ordner wählen“, `chooser.rs` Auswahldialog für andere Programme, `portal.rs` dessen D-Bus-Dienst (eigener Faden, vor GTK), `shellsearch.rs` Suche im Startmenü und in der Übersicht (Suchanbieter der GNOME Shell), `desktop.rs` ersetzt „Dateien“ (`org.gnome.Nautilus`, Dateiaufträge vom Schreibtisch) bzw. Nemo (Menüeintrag), `quickwindow.rs` Schnellansicht als eigenes Fenster, `drives.rs` Laufwerksbezeichnung, Formatieren und fest eingehängte Laufwerke (`fstab`) über UDisks2, `formatdrive.rs` Dialog und Ablauf „Laufwerk formatieren“, `openwith.rs` Standardanwendung und Dialog „Öffnen mit“, `renamemany.rs` Mehrere umbenennen, `properties.rs` Eigenschaften, `compare.rs` Ordnervergleich (Leiste), `search.rs` Sofortsuche (Name und Inhalt) und Index-Dienst, `connect.rs` „Mit Server verbinden …“, `shortcuts.rs` Kürzel-Übersicht, `icons.rs` farbige Dateisymbole, `style.css`). Gebraucht: `libgtk-4-dev`,
`libadwaita-1-dev`, `libgtksourceview-5-dev` (Zorin 18: GTK 4.14, libadwaita 1.5, GtkSourceView 5.12); zur Laufzeit `poppler-utils` für PDF (Inhaltssuche, Schnellansicht) und `bubblewrap` für Vorschaubilder und PDF-Seiten, `exfatprogs` zum Umbenennen von exFAT-Laufwerken, empfohlen `libgtk-4-media-gstreamer` mit GStreamer-Plugins (Video, Musik) und `7zip` (RAR entpacken: `7zip-rar`).

## Arbeitsregeln

1. **Schritt für Schritt:** Umsetzung erst nach „go“, nur den freigegebenen Schritt, danach abstimmen.
2. Nach Änderungen hier und in `PLAN.md` dokumentieren und die Zeile in `~/Claude/Projekte/CLAUDE.md` nachziehen.
3. **Kein Code aus Arke** (AGPL-3.0) und keinem anderen Programm mit unverträglicher Lizenz übernehmen; Ideen und
   Verhalten ja. Ausnahme nur nach ausdrücklicher Entscheidung (z. B. Fork von COSMIC Files, dann GPL-3.0).
4. Heimnetz-Details (NAS, Server, Adressen, Benutzer) nur in einer gitignorierten `CLAUDE.local.md`, nie im Repo,
   in Tests oder Beispielen.
5. Releases nur auf Ansage (`dev/release.sh`, Ablauf in `PLAN.md`, Ende von Abschnitt „Phasen“). Das Repo ist öffentlich: sichtbare Änderungen auch in `CHANGELOG.md`
   (englisch) eintragen, neue Bilder nur mit erfundenen Dateien.
6. **Oberfläche nach dem abgenommenen Entwurf** (Design-Leinwand, Kopie in `docs/entwurf/ui/`, `PLAN.md` Abschnitt 5).
   Nach jedem Schritt mit der Leinwand abgleichen und Abweichungen melden. Bessere Lösungen vorschlagen, nicht
   eigenmächtig vom Entwurf abweichen (Nutzer, 2026-12-09).

## Entscheidungen

Entschieden (Nutzer, 2026-12-09): **MIT OR Apache-2.0**; Repo **öffentlich** seit 2026-12-13 (vorher privat); seit 2026-12-11
`tomCSLK/openfileman` (vorher `tomCSLK/dateimanager`, GitHub leitet weiter).
Entschieden (Nutzer, 2026-12-09): **GTK4 + libadwaita + GIO in Rust** (nach beiden Prüfsteinen, `PLAN.md`
Abschnitt 2). Entschieden (Nutzer, 2026-12-11): **Name „openfileman“** (bisher Arbeitstitel „Dateimanager“),
umbenannt am selben Tag: Programm und Paket `openfileman`, App-ID und Menüeintrag `io.github.tomcslk.openfileman`,
Einstellungen `~/.config/openfileman/` (die unter `~/.config/dateimanager/` übernimmt das Programm beim ersten
Start), Zwischenspeicher `~/.cache/openfileman/` (der alte wird gelöscht), Ordner `~/Claude/Projekte/openfileman`.
Das Paket ersetzt das frühere Testpaket `dateimanager` (Conflicts/Replaces). Intern unverändert: die Crates
`dm-core`/`dm-app`, die Prüfhilfen `DM_*`, die CSS-Klassen `dm-*`, die Entwurfskopien in `docs/entwurf/`.

## Arbeitsrechner (Umzug am 2026-12-13)

Der Nutzer arbeitet jetzt an einem anderen Laptop mit demselben Zorin OS. Er ist eingerichtet und geprüft (Bau, Tests, Lizenzen, Sandbox).
Die Umzugsbeilage `umzug/` und das Archiv `~/Claude/Projekte/openfileman.tar.gz` hat der Nutzer am 2026-12-16 löschen lassen (der Eintrag
in `.gitignore` bleibt). `CLAUDE.local.md` gibt es hier nicht.
- Die Prüfhelfer für die unsichtbare GNOME-Sitzung (Tasten schicken, Vorlesenamen auslesen, Abbilder einhängen) lagen im Scratchpad und sind weg; Rezepte oben
  bei „Bauen und starten“. Erste Taste je Verbindung geht verloren, vor dem Prüfen Umschalt und Esc schicken (schließt die GNOME-Übersicht). Für die Maus
  die heiße Ecke abschalten (`enable-hot-corners false`), sonst öffnet das Ausrichten oben links die Übersicht.
- `python3 -I dev/entwurf-rendern.py docs/entwurf/ui NAME BREITE HÖHE /pfad/bild.png` macht aus einem Entwurf der Leinwand ein Bild (Chrome; für `Fortschritt*` und Entwürfe ohne Einbindungen).

## Nebenbei: Arke-Probe

Probe-Build von Arke (`github.com/Koimsurai/Arke`), nicht mehr vorhanden (lag im Scratchpad). Rezept: `ARKE_UNPORTED=1 cargo build --profile release-fast -p arke-app --bin arke`
mit Rust 1.100.0; ohne das GPUI-Feature `wayland` (lokal in `crates/app/Cargo.toml` zugeschaltet) läuft GPUI
headless und zeigt kein Fenster. Nur die Oberfläche funktioniert, die Systemfunktionen sind Platzhalter.
Arke plant selbst eine Linux-Fassung (Issue #65, Discussion #640).

## Agent skills

### Issue tracker

Aufgaben, Fehler und Vorhaben stehen als Phasen und Schritte in `PLAN.md`, nicht in GitHub Issues. Siehe `docs/agents/issue-tracker.md`.

### Triage labels

Deutsche Vermerke am Schritt: gemeldet, Rückfrage offen, bereit nach „go“, macht der Nutzer, nicht gewählt. Siehe `docs/agents/triage-labels.md`.

### Domain docs

Ein Fachbereich: `GLOSSARY.md` und `docs/adr/` im Wurzelordner (entstehen erst bei Bedarf). Siehe `docs/agents/domain.md`.
