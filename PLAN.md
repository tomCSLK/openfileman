# PLAN.md – openfileman (bis 2026-12-11 Arbeitstitel „Dateimanager“)

Stand: 2026-12-09. Entwurf zur Abstimmung, nichts davon ist entschieden oder freigegeben.

## 1. Ziel und Grenzen

Ein schneller, tastaturfreundlicher Dateimanager für Linux (Wayland zuerst, GNOME/Zorin als erstes Zielsystem),
der später Teil einer eigenen Distribution werden kann. Schwerpunkte laut Muss-Liste (`CLAUDE.md`): Sofortsuche,
geteilte Ansicht und Tabs, SMB/SFTP mit schnellem Scheitern, nie einfrieren, Kopier-Warteschlange.

Bewusst **nicht** im ersten Wurf: Windows- und macOS-Fassung, Desktop-Symbole, Ersatz für den Dateiauswahldialog
(Portal), Plugins, Cloud-Dienste, eingebauter Browser.

## 2. Oberflächen-Technik: Vergleich

Was ein Dateimanager vom Toolkit braucht, und wo die Kandidaten stehen (geprüft 2026-12-09):

| Kriterium | egui/eframe 0.38 | GPUI (Zed, Arke) | iced 0.14 / libcosmic | GTK4 (gtk4-rs 0.11) + libadwaita |
|---|---|---|---|---|
| Dateien **aus** dem Programm in andere ziehen (Browser-Upload, Mail) | **nein** (winit kann keinen Ziehvorgang starten, Issue #720 offen) | unter Linux nicht gesichert; das Arke-Umfeld musste X11 selbst nachrüsten | iced: nein; libcosmic: ja unter Wayland (COSMIC Files kann es) | **ja**, Wayland und X11 |
| Dateien in die Zwischenablage (mit Nautilus & Co. austauschbar) | nur Text/Bild, Dateilisten selbst bauen | selbst bauen | libcosmic: ja | **ja** (GdkClipboard mit Dateiliste) |
| Große Ordner (100 000 Einträge) | gut (Zeilen nur sichtbar zeichnen) | sehr gut | mittel | gut mit `GtkColumnView` und Listenmodell |
| Aussehen | eigener Stil | eigener Stil, sehr schön | COSMIC-Stil | GNOME/libadwaita, wirkt nativ |
| Barrierefreiheit | AccessKit | AccessKit | teilweise | am vollständigsten (AT-SPI) |
| Stabilität der Schnittstelle | Brüche je Version, gut handhabbar | wöchentliche Snapshots, ständig Brüche | libcosmic nur über Git, eigener iced-Fork | stabil |
| Erfahrung in deinen Projekten | groß (NetzCampus, Player, openpacketmon) | keine | keine | keine |
| Windows später | ja | ja | eingeschränkt | schwach (für die Distro egal) |

Unabhängig vom Toolkit nutzbar: **GIO** (Rust-Crate `gio`) für Papierkorb, Laufwerke, „Öffnen mit“, MIME-Typen und
über gvfs auch `smb://` und `sftp://`; dazu `notify`/inotify für Änderungen und die freedesktop-Standards für
Vorschaubilder und Symbolthemen. Das deckt Muss-Punkt 3 bei jedem Toolkit größtenteils ab.

Dritte Möglichkeit statt Neubau: **COSMIC Files forken** (System76, Rust/libcosmic, GPL-3.0, aktiv, Stand
`epoch-1.12.0`). Vorteil: ein fertiger, funktionierender Dateimanager als Start. Nachteil: GPL-3.0, COSMIC-Stil,
der Fork muss mit einem schnell wechselnden Upstream mithalten, und es bleibt „deren“ Programm.

**Empfehlung: GTK4 + libadwaita mit GIO in Rust.** Für einen reinen Linux-Dateimanager zählen Ziehen und Ablegen
in andere Programme sowie die Zwischenablage mit Dateien mehr als die Vertrautheit mit egui; GTK liefert beides,
dazu Netzlaufwerke, Barrierefreiheit und eine stabile Schnittstelle. Passt die Distro später zu COSMIC, wäre
libcosmic die zweite Wahl. egui nur, wenn Windows wichtig wird und das fehlende Herausziehen akzeptabel ist.

Prüfstein vor der endgültigen Wahl (Phase 0, Schritt 2): ein Wegwerf-Prototyp mit dem gewählten Toolkit, der einen
Ordner mit 100 000 Dateien flüssig anzeigt, eine Datei per Ziehen in Firefox hochlädt und Dateien mit Nautilus
über die Zwischenablage austauscht.

### Prüfstein-Prototyp (Stand 2026-12-09)

Die beiden Prototypen sind seit 2026-12-13 nicht mehr im Repo (Wunsch des Nutzers), nur noch in der Historie (bis Commit
`431f44f`).

`prototyp/` (Crate `dm-pruefstein`, Wegwerfcode): GTK 4.14 + libadwaita 1.5 über gtk4-rs 0.11, Ordner lesen über
GIO (`enumerate_children` in Stapeln, asynchron), `GtkColumnView` mit Filter- und Sortiermodell, Ziehen als
`GdkFileList`, Zwischenablage mit `x-special/gnome-copied-files` + Dateiliste + Text. Testordner
`prototyp/testdaten/100k` (100 000 leere Dateien, gitignoriert).

Gemessen (100 000 Dateien, lokal): erste Zeilen nach ca. 160 ms, vollständig nach ca. 1,1 s, davon ca. 0,9 s
Einlesen über GIO. Lehre: Jedes Einfügen in `gio::ListStore` lässt `GtkSortListModel` alles neu sortieren
(20 Stapel = 2,1 s). Abhilfe: ersten Stapel sofort, Rest gesammelt und vorsortiert höchstens alle 500 ms,
Sortiermodell inkrementell. Für Phase 1: lokale Ordner evtl. schneller direkt lesen (GIO nur für Netz), damit
die Marke von Arke (0,7 s) erreichbar wird.

**Bestanden (Nutzer, 2026-12-09):** Scrollen flüssig, Ziehen in andere Programme und Kopieren/Einfügen mit
Nautilus funktionieren. GTK4 + GIO hat den Prüfstein erfüllt.

### Vergleich: derselbe Prüfstein mit libcosmic (Stand 2026-12-09)

`prototyp-cosmic/` (Crate `dm-pruefstein-cosmic`, Wegwerfcode, eigene Umsetzung ohne Code aus COSMIC Files):
libcosmic in der Revision von COSMIC Files `epoch-1.12` (`ce87e28`), Ordner lesen mit `std::fs` im
Hintergrund-Thread, Liste mit nur sichtbaren Zeilen selbst gebaut (iced hat keine), Ziehen über `DndSource`,
Zwischenablage über eigene MIME-Typen (`x-special/gnome-copied-files`, `text/uri-list`).

Gemessen (99 999 Dateien): vollständig nach ca. 0,6 s (GTK + GIO: 1,1 s; der Unterschied kommt vom Lesen mit
`std::fs` statt GIO und wäre mit GTK genauso erreichbar), erste Zeilen nach ca. 0,5 s inkl. Fensterstart.

Befund des Nutzers: Bedienung und Gefühl wie bei GTK, aber unter Zorin ist das Fenster schwarz und Knöpfe und
Symbole sind nicht erkennbar (schwarz auf schwarz). Vermutete Ursache: libcosmic liest Thema und Symbole aus
der Konfiguration des COSMIC-Desktops, die hier fehlt. Dazu: Liste muss selbst gebaut werden, Barrierefreiheit
in COSMIC Files abgeschaltet (stürzt ab), libcosmic nur über Git. Ergebnis: GTK4 passt für Zorin/GNOME besser.

## 3. Weitere Entscheidungen

- **Name:** entschieden **openfileman** (Nutzer, 2026-12-11; vorher Arbeitstitel „Dateimanager“).
- **Lizenz:** entschieden MIT OR Apache-2.0 (Nutzer, 2026-12-09).
- **Repo:** `tomCSLK/openfileman` (bis 2026-12-11 `tomCSLK/dateimanager`), öffentlich seit 2026-12-13.
- **Toolkit:** entschieden **GTK4 + libadwaita + GIO in Rust** (Nutzer, 2026-12-09), nach beiden Prüfsteinen;
  Zielsystem Zorin OS 18 (GNOME, Wayland). Lokale Ordner mit `std::fs` lesen (schneller), GIO für alles andere.
- **Paket:** `.deb` für Zorin/Debian; Flatpak eher nicht (die Abschottung behindert einen Dateimanager).

## 4. Aufbau (Entwurf)

- `core`: Verzeichnis lesen im Hintergrund, Sortieren, Filtern, Dateisystem-Ereignisse, Warteschlange für
  Dateioperationen (Kopieren, Verschieben, Löschen, Papierkorb, Pause, Konflikte, Rückgängig). Ohne Oberfläche,
  mit Tests.
- `index`: Dateinamen-Index für die Suche über die ganze Platte (eigener Hintergrunddienst, siehe Phase 4).
- `platform`: GIO/gvfs, UDisks2 über GIO, Symbolthema, Vorschaubilder, „Öffnen mit“, D-Bus.
- `app`: Oberfläche. Grundsatz wie bei Arke: Der Oberflächen-Thread wartet nie auf das Dateisystem.

## 5. Oberflächen-Entwurf (abgenommen 2026-12-09)

Der Nutzer hat den Entwurf am 2026-12-09 angenommen („das ist das, was mir bei den anderen Dateimanagern gefehlt
hat“). **Er ist für die Umsetzung verbindlich.** Design-Leinwand (privat): https://claude.ai/artifact/95dA2kYsuKGqRUJCTLnNk8,
Kopie der Quelldateien in `docs/entwurf/ui/` (`*.dc.html`, nur als Nachschlagewerk; zum Ansehen die Leinwand).
Look: Zorin/Adwaita (libadwaita-Farben, Schrift Inter vom System, Adwaita-Blau als Akzent), hell und dunkel nach
Systemeinstellung. Ideen aus Arke und dem Windows-11-Explorer, kein Code.

| Ansicht (Leinwand) | Inhalt |
|---|---|
| Hauptfenster hell/dunkel | (Seit 9.1: Tableiste mit den Fensterknöpfen ganz oben, darunter die Kopfleiste als Adresszeile; Entwurf `TabsOben`.) Kopfleiste: Seitenleiste ein/aus, Zurück, Vor, Hoch, Neu laden, Pfad als Brotkrumen (Klick ins Leere oder Strg+L = Textfeld), Suchfeld „In ‚Ordner‘ suchen (Strg+F)“, Hauptmenü, Fensterknöpfe. Tableiste. Befehlsleiste: Neu ▾, Ausschneiden, Kopieren, Einfügen, Umbenennen, Papierkorb, Sortieren ▾, Filter ▾, Ansicht Details/Liste/Symbole, Vorschau ein/aus, Geteilt ein/aus. Seitenleiste: Schnellzugriff als 3×2-Kacheln mit farbigen Symbolen, Persönlicher Ordner, Zuletzt verwendet, Papierkorb mit Anzahl, Laufwerke mit Belegungsbalken, Netzwerk mit Statuspunkt (verbunden/offline), „Mit Server verbinden …“, Einstellungen unten. Liste: Spalten Name, Geändert, Größe, Typ; farbige Symbole je Dateiart; Zeilen abgerundet, Auswahl hellblau mit Akzentrand. Vorschau rechts: Bild, Name, Typ/Größe, „Öffnen“, „Öffnen mit ▾“, Eigenschaften. Statuszeile: Anzahl und Auswahl mit Größe, freier Speicher, Übertragungs-Knopf mit Fortschritt, Ladezeit. |
| Geteilte Ansicht und Ordnervergleich | Zwei Bereiche mit eigener Pfadleiste, aktiver Bereich mit Akzentlinie und „AKTIV“; Vergleichsleiste mit Zählern (gleich, nur links, neuer, nur rechts), „Nur Unterschiede zeigen“, „Unterschiede nach rechts kopieren“; Abzeichen je Datei; Tasten Tab, F3, Umschalt+F5/F6. |
| Sofortsuche | Großes Suchfeld mit Kurzsyntax (`*.jpg`, `größer:1M`, `geändert:2026`), Bereich Dieser Ordner / Persönlicher Ordner / Ganzer Rechner / + Netzlaufwerke, Filter-Chips, Spalte zum Eingrenzen mit Treffer-Zahlen (Typ, Ort, Geändert), Treffer mit markierter Fundstelle und Ordnerspalte, Zeile „238 Treffer in 9 ms · Index aktuell“. |
| Kontextmenü, Übertragungen, Netz offline | Kontextmenü mit Schnellleiste (Ausschneiden, Kopieren, Umbenennen, Löschen) und Einträgen mit Tastenkürzeln; Übertragungsfenster: Fortschritt mit Pause/Abbruch, wartende Aufträge, Konfliktfrage (Ersetzen, Beide behalten, Überspringen, für alle), „Rückgängig“; Hinweis „… nicht erreichbar – nach 0,8 s abgebrochen“ mit „Erneut versuchen“. |

**Abgleich:** Nach jedem Schritt wird die Umsetzung mit der Leinwand verglichen; Abweichungen stehen im Bericht an den
Nutzer und hier unter „Abweichungen“. Was sich bei der Umsetzung besser lösen ließe, wird vorgeschlagen, nicht
eigenmächtig geändert.

**Abweichungen des Stands 1.2 vom Entwurf** (in 1.3 behoben): Spaltenreihenfolge (heute Größe vor
Geändert), Pfadleiste nur als Textfeld statt Brotkrumen, Navigation und Filter in einer eigenen Leiste statt in der
Kopfleiste, graue Symbole statt farbiger je Dateiart, Titel „Dateimanager“ in der Kopfleiste (Entwurf: kein Titel),
Statuszeile ohne freien Speicher.

**Grenzen von GTK4/libadwaita 1.5 (Zorin 18), bekannt vorab:** Kachel-Seitenleiste und Befehlsleiste gibt es nicht
fertig, sie werden aus Standard-Widgets gebaut (FlowBox, Buttons). Die Akzentfarbe folgt in libadwaita 1.5 nicht
der Systemeinstellung (das kommt erst mit 1.6); bis dahin Adwaita-Blau wie im Entwurf.

## 6. Phasen (Entwurf)

0. **Entscheidungen und Prototyp:** (1) Toolkit, Name, Lizenz, Repo. (2) Prüfstein-Prototyp aus Abschnitt 2.
   (3) Oberflächen-Entwurf (Abschnitt 5). **Erledigt.**
1. **Kern und Ansicht** nach dem Entwurf. Jeder Schritt nach „go“, danach Test durch den Nutzer und Abgleich:
   - 1.1 Gerüst: Workspace `crates/dm-core` (ohne Oberfläche, mit Tests) und `crates/dm-app` (GTK). **Erledigt.**
   - 1.2 Detailansicht: schnelles Lesen (lokal `std::fs` im Hintergrund, sonst GIO), Sortieren, Ordner zuerst,
     versteckte Dateien (auch `.hidden`), Pfadleiste als Text, Zurück/Vor/Hoch/Home, Öffnen, Filter beim Tippen,
     Statuszeile, beim Hochgehen den vorherigen Ordner markieren. **Umgesetzt 2026-12-09.** Gemessen: 99 999
     Einträge lokal in ca. 0,4 s gelesen (inkl. MIME-Typ aus dem Namen; GIO: 0,9 s).
   - 1.3 **Fensteraufbau nach Entwurf:** Kopfleiste (Seitenleisten-Knopf, Zurück/Vor/Hoch/Neu laden, Brotkrumen
     mit Textmodus, Suchfeld als Filter im Ordner, Hauptmenü), Befehlsleiste (Sortieren, Filter, Ansicht,
     Vorschau, Geteilt; die Dateibefehle sichtbar, aktiv ab Phase 2), Spalten in Entwurfsreihenfolge, farbige
     Symbole je Dateiart, Zeilenstil, Statuszeile mit freiem Speicher und Ladezeit. Behebt die Abweichungen oben.
     **Umgesetzt 2026-12-09, Test durch den Nutzer offen.** Eigene Kopfleiste (Fenstergriff mit den
     Fensterknöpfen des Systems), weil die Pfadleiste in `adw::HeaderBar` mittig und schmal bliebe. Filter-Menü:
     versteckte Dateien und Dateiart (Alle, Ordner, Bilder, Dokumente, Audio, Videos, Archive). Behoben: Bei
     großen Ordnern blieb die Liste leer (Sprung zum ersten Eintrag während des Nachsortierens; betraf auch 1.2),
     jetzt erst nach dem Laden. Abgleich mit der Leinwand per Schnappschuss (`DM_SCHNAPPSCHUSS`, hell und dunkel).
     Verbleibende Abweichungen: Symbole der Befehlsleiste aus dem System-Symbolthema (Trichter und Winkel der
     Pfadleiste selbst gezeichnet wie im Entwurf); Spaltenkopf „Größe“ links statt rechts (GTK 4.14 kann
     Spaltenköpfe nicht ausrichten); Kopf- und Befehlsleiste im Zorin-Thema fast gleich getönt; Größen und
     Typnamen im Systemformat („49,2 KB“, „OpenDocument Tabelle“).
   - 1.4 **Seitenleiste:** Schnellzugriff-Kacheln (XDG-Benutzerordner), Persönlicher Ordner, Zuletzt verwendet,
     Papierkorb mit Anzahl, Laufwerke mit Belegung, Netzwerk-Abschnitt mit eingebundenen Orten und Status (Verbinden
     und schnelles Scheitern in Phase 3), Einstellungen-Knopf. F9 ein/aus.
     **Umgesetzt 2026-12-09, Test durch den Nutzer offen.** Symbole und Kachelfarben wie im Entwurf selbst
     gezeichnet; der aktuelle Ort wird hervorgehoben. „Zuletzt verwendet“ (`recent:///`) und Papierkorb
     (`trash:///`) öffnen sich in der Liste (Anzeigename und eigentliches Ziel aus GIO, Doppelklick öffnet die
     echte Datei). Laufwerke: System plus alle eingebundenen Datenträger mit Belegung (ab 90 % rot), Änderungen
     beim Ein- und Aushängen sofort. Netzwerk: eingebundene Netzorte (grüner Punkt) und Netz-Lesezeichen aus
     `~/.config/gtk-3.0/bookmarks` wie bei Nautilus (grauer Punkt, „nicht verbunden“). Abweichungen: „Mit Server
     verbinden …“ und „Einstellungen“ sind ausgegraut (Phase 3 bzw. 6); statt „offline“ zeigt der Entwurf den
     Zustand erst nach einer Prüfung, die mit Phase 3 kommt; Lesezeichen für lokale Ordner zeigt die
     Seitenleiste nicht (der Entwurf hat dafür keinen Platz; Vorschlag: eigener Abschnitt „Lesezeichen“ später).
   - 1.4b **Ordnerbaum in der Seitenleiste** (Wunsch des Nutzers 2026-12-09, fehlte im ersten Entwurf; Entwurf
     auf der Leinwand ergänzt, Abnahme offen): Persönlicher Ordner, Laufwerke und Netzlaufwerke als Wurzeln mit
     ▸/▾, Unterordner erst beim Aufklappen im Hintergrund gelesen, Baum klappt bis zum geöffneten Ordner auf und
     hebt ihn hervor, Seitenleiste scrollt (Einstellungen unten fest), Breite per Ziehen (etwa 200–400 px),
     Pfeiltasten/Rechts/Links/Enter. **Entwurf abgenommen und umgesetzt 2026-12-09, Test durch den Nutzer offen.**
     Die ganze Seitenleiste (Kacheln, Baum, Orte, Laufwerke, Netz) ist eine einzige Liste (`ListView` mit
     `TreeListModel`): nur sichtbare Zeilen werden gebaut, auch bei tausenden Unterordnern. Unterordner liest
     `dm_core::tree` im Hintergrund (nur Ordner, auch über Links, natürlich sortiert; ob ein Ordner selbst
     Unterordner hat, prüft es beim Lesen, ohne Unterordner kein Winkel). Aufgeklappte lokale Ordner werden
     überwacht (neue, gelöschte, umbenannte Unterordner erscheinen nach 0,3 s, Aufklappzustand bleibt). Klick auf
     den Winkel klappt nur auf/zu, Klick auf die Zeile öffnet, Mittelklick öffnet im neuen Tab. Tasten: Hoch/Runter,
     Enter öffnet, Rechts klappt auf bzw. springt zum ersten Unterordner, Links klappt zu bzw. springt zum
     übergeordneten Ordner. Breite per Ziehen 200–400 px (`gtk::Paned` statt `adw::OverlaySplitView`), F9
     blendet aus. Nachgezogen (Nutzer, 2026-12-09): Der Baum zeigt versteckte Ordner wie die Liste des aktiven
     Tabs (Strg+H); beim Umschalten werden alle aufgeklappten Ordner abgeglichen, Aufgeklapptes bleibt, und der
     Baum klappt bis zum aktuellen Ordner auf (auch wenn der selbst versteckt ist). Abweichungen/Offenes: Netzorte
     zeigen immer einen Winkel (ob es Unterordner gibt, wird dort nicht vorab geprüft, das wäre langsam); die
     Breite wird noch nicht gespeichert (kommt mit den Einstellungen); Benutzerordner im Baum tragen Symbol und
     Farbe ihrer Kachel, andere Ordner ein blaues Ordnersymbol.
   - 1.5 Live-Aktualisierung (Änderungen einzeln einpflegen statt neu laden).
     **Umgesetzt 2026-12-09, Test durch den Nutzer offen.** Ordnerüberwachung (GIO/inotify) für lokale Ordner,
     Papierkorb und „Zuletzt verwendet“; Änderungen werden 150 ms gesammelt, die betroffenen Einträge im
     Hintergrund neu gelesen und einzeln eingepflegt (neu, geändert, gelöscht, umbenannt, überschrieben).
     Geänderte und umbenannte Einträge behalten ihr Listenobjekt, die Markierung bleibt. Mehr als 5000
     Änderungen auf einmal oder eine geänderte `.hidden`: Ordner neu laden. Wird der angezeigte Ordner gelöscht,
     geht es eine Ebene höher (mit Hinweis); wird er umbenannt, folgt die Ansicht. Gemessen: 3000 neue Dateien
     in 0,1 s; eine Änderung im Ordner mit 100 000 Einträgen rund 20 ms (das schrittweise Sortieren von GTK ist
     dafür kurz aus, sonst 150 ms; beim Laden und Umsortieren bleibt es an). Netzorte (SMB, SFTP) melden über
     GVfs keine Änderungen, dort F5; mehr dazu in Phase 3. Am Entwurf ändert sich nichts Sichtbares.
   - 1.6 **Tabs** (Tableiste wie im Entwurf, Strg+T, Strg+W, Strg+Tab, Mittelklick öffnet im neuen Tab).
     **Umgesetzt 2026-12-09, Test durch den Nutzer offen.** Eigene Tableiste statt `adw::TabBar` (die ist
     zentriert und gleich breit): Tabs linksbündig bis 230 px, bei vielen Tabs alle gleich schmaler, Symbol je
     Ort wie in der Seitenleiste (aktiv in Ordnerfarbe), × und Mittelklick schließen, „+“ öffnet. Jeder Tab hat
     eigenen Verlauf, Suchtext, Sortierung und Filter; Kopf-, Befehls- und Statusleiste zeigen den aktiven.
     Tasten: Strg+T (derselbe Ordner, rechts daneben), Strg+W (Tab; der letzte schließt das Fenster),
     Strg+Umschalt+W (Fenster), Strg+Tab/Strg+Bild ab, Strg+Umschalt+Tab/Strg+Bild auf, Alt+1 … Alt+9 (Alt+9 =
     letzter Tab). Mittelklick auf einen Ordner in der Liste oder in der Seitenleiste öffnet ihn im neuen Tab
     im Hintergrund. Geschlossene Tabs geben ihren Bereich frei (Laden abgebrochen, Überwachung beendet).
     Mehrere Angaben beim Start (`dateimanager A B`) ergeben ein Fenster mit je einem Tab statt mehrerer
     Fenster. Testhaken `DM_AKTIONEN="new-tab,next-tab,…"` löst Fensteraktionen vor dem Schnappschuss aus.
     Abweichung: Die Tableiste ist auch bei nur einem Tab sichtbar (wie im Entwurf, der immer drei zeigt).
     Tabs verschieben (Ziehen, Strg+Umschalt+Bild↑/↓) und Strg+Umschalt+T kamen mit 4b.1.
   - 1.7 **Vorschaubereich** rechts: Bild (Bilder direkt), Name, Typ und Größe, „Öffnen“, „Öffnen mit“,
     Eigenschaften; ein/aus über die Befehlsleiste. Weitere Dateiarten und Leertaste-Schnellansicht in Phase 5.
     **Umgesetzt 2026-12-09, Test durch den Nutzer offen.** `preview.rs`, 300 px rechts neben der Liste wie im
     Entwurf, zeigt die Auswahl des aktiven Tabs. Ein Eintrag: Bild (verkleinert schon beim Dekodieren, im
     Hintergrund, EXIF-Drehung beachtet, nie größer als das Original, runde Ecken) oder großes farbiges Symbol
     der Dateiart; Name, „Typ · Größe“, „Öffnen“ (Ordner im Tab, Datei mit der Standardanwendung), „Öffnen mit ▾“
     (empfohlene Anwendungen, darunter die übrigen, gleiche Namen nur einmal); Eigenschaften Typ (mit MIME-Typ),
     Größe (mit Bytes), Abmessungen, Geändert, Erstellt, Ort (`~` für den Persönlichen Ordner), Rechte
     (`rw-r--r-- · Besitzer`), bei Ordnern „Inhalt“ (Anzahl, versteckte extra; nur lokal), bei Links „Ziel“.
     Nichts markiert: der Ordner selbst („Ordner · n Elemente“, ohne Knöpfe). Mehrere: „n Elemente
     ausgewählt“ und die Gesamtgröße. Bilder werden erst nach 80 ms Ruhe gelesen (schnelles Blättern), eine
     neue Auswahl bricht das Laden ab; Bilder über 128 MB bleiben beim Symbol. Ein/aus über den Schalter in der
     Befehlsleiste (eingeschaltet in Akzentfarbe wie im Entwurf) oder **Alt+P** (wie im Windows-Explorer);
     ausgeschaltet lädt er nichts. Ladezeit eines Ordners mit 20 000 Einträgen mit und ohne Vorschau gleich.
     Abweichungen: Alt+P ist neu (der Entwurf nennt keine Taste); bei nicht markiertem Eintrag und bei
     Mehrfachauswahl zeigt der Entwurf nichts, hier Ordner bzw. Summe; „Öffnen“ hat die Akzentfarbe des
     Systemthemas (Zorin: leichter Verlauf); der Zustand ein/aus wird noch nicht gespeichert (1.10).
   - 1.8 **Geteilte Ansicht** (F3): zwei Bereiche mit eigener Pfadleiste, aktiver Bereich markiert, Tab wechselt.
     **Umgesetzt 2026-12-10, Test durch den Nutzer offen.** `split.rs`: Jeder Tab hat einen oder zwei Bereiche
     (wie in Dolphin); F3 oder der Schalter in der Befehlsleiste teilt den aktiven Tab. Rechts startet der neue
     Bereich dort, wo zuletzt einer geschlossen wurde, sonst am selben Ort (versteckte Dateien und Sortierung
     übernommen); F3 aus behält den aktiven Bereich. Beide gleich breit, je mit Kopfzeile aus „Hoch“ und
     Pfadleiste (Strg+L bearbeitet die des aktiven); der aktive mit Akzentlinie oben, getönter Pfadleiste und
     „AKTIV“. Tab in der Liste wechselt den Bereich, ebenso Klick oder Fokus hinein (dazu Fensteraktion
     `win.other-pane`). Kopfleiste zeigt geteilt „links ⇄ rechts“ statt der Pfadleiste, ohne Hoch und Neu laden
     (F5 geht weiter), Suchfeld „Im aktiven Bereich suchen“; Statuszeile „Links: …“, „Rechts: …“ (der aktive
     in voller Schrift) und Tastenhinweise Tab/F3. Suchfeld, Befehlsleiste, Seitenleiste (auch Baum und Strg+H)
     wirken auf den aktiven Bereich; der Reiter zeigt dessen Ordner. Geschlossene Bereiche werden freigegeben.
     Nebenbei: Pfadleisten halten das Ende (aktueller Ordner) auch nach Größenänderung sichtbar; der
     Ordnerbaum fragt „versteckt“ nur ab, wenn das GVfs-Backend es liefert (vorher rund 390 GIO-Warnungen beim
     Start). Abweichungen: Tableiste, Befehlsleiste und Seitenleiste bleiben (der Entwurf zeigt sie hier
     nicht); Vorschau ist geteilt aus (wie im Entwurf, Schalter dann gesperrt) und kommt beim Zurückschalten
     wieder; Spalte „Typ“ geteilt aus (Entwurf: Name, Geändert, Größe, Vergleich); freier Platz und Ladezeit
     geteilt nicht in der Statuszeile (wie im Entwurf). Noch nicht: Vergleichsleiste, Abzeichen, Umschalt+F5/F6
     (Phase 2), Statuspunkt „smb · 4 ms“ (Phase 3), Symbolansicht rechts (1.9), Bereichsbreite ziehen.
   - 1.9 **Listen- und Symbolansicht** (Strg+1/2/3); Vorschaubilder in Phase 5.
     **Umgesetzt 2026-12-10, Test durch den Nutzer offen.** Drei Ansichten über demselben Auswahl- und
     Sortiermodell (Auswahl und Sortierung bleiben beim Wechsel): Details (Strg+1, wie bisher), Liste (Strg+2:
     kleine Symbole, Namen in Spalten von oben nach unten, waagerecht scrollend, wie „Liste“ im
     Windows-Explorer; Spalten 240 px) und Symbole (Strg+3: großes farbiges Symbol der Dateiart, Name darunter
     in 12 px, Kacheln ab 112 px, übriger Platz gleichmäßig verteilt, abgerundet, Auswahl wie in der
     Detailansicht). Umschalter in der Befehlsleiste aktiv; die Ansicht gilt je Bereich (geteilt kann links
     „Symbole“ und rechts „Details“ stehen, ein neuer rechter Bereich übernimmt die des aktiven). Mittelklick,
     Enter/Doppelklick, Rücktaste, Rahmen ziehen, versteckte gedimmt und Tooltip mit vollem Namen in allen
     Ansichten. Tempo: Nur die sichtbare Ansicht hängt am Modell (sonst arbeiten die unsichtbaren jede
     Änderung mit); GTK 4.14 legt Arbeit je möglicher Spalte an, daher höchstens 32 Zeilen (Liste) bzw.
     16 Spalten (Symbole); damit dauert der Wechsel bei 20 000 Einträgen 60–140 ms statt bis zu 9 s, Laden,
     Wechseln und Schließen gleich schnell wie in der Detailansicht. Abweichungen: Vorschaubilder erst in
     Phase 5 (bis dahin das Symbol der Dateiart, der Entwurf zeigt Bilder); für „Liste“ gibt es keinen
     eigenen Entwurf (Aufbau aus dem Knopfsymbol abgeleitet); die Ansicht wird noch nicht gespeichert (1.10).
   - 1.10 Tastatur vervollständigen, Tastenkürzel-Übersicht, Einstellungen merken (Fenster, Ansicht, Sortierung,
     Seitenleiste, Vorschau).
     **Umgesetzt 2026-12-10, Test durch den Nutzer offen.** Einstellungen: Fenstergröße (nur im freien Zustand)
     und maximiert, Seitenleiste an/aus und Breite, Vorschau an/aus, Ansicht und Sortierung (Spalte, Richtung).
     Es gilt das zuletzt Gewählte: neue Fenster, Tabs und Bereiche starten damit (kein Zustand je Ordner).
     Gespeichert gesammelt 0,5 s nach einer Änderung und beim Beenden in `~/.config/dateimanager/einstellungen.ini`
     (GLib-Schlüsseldatei; GSettings bräuchte ein installiertes Schema, Wechsel mit dem Paket in Phase 6 möglich);
     unbekannte oder kaputte Werte fallen auf die Vorgabe zurück. Im Prüfmodus (`DM_SCHNAPPSCHUSS`) wird nichts
     gelesen oder geschrieben, außer mit `DM_EINSTELLUNGEN=datei`. Tastatur neu: Strg+Q (Beenden), Alt+D (Pfad
     eingeben, wie im Windows-Explorer), Strg+? (Übersicht). Übersicht „Tastenkürzel“ (auch im Hauptmenü):
     eigener Dialog mit zwei Spalten (Navigation, Ansicht, Auswahl | Tabs, Geteilte Ansicht, Fenster), Tasten als
     Kappen wie in der Statuszeile, deutsche Tastennamen; nicht `GtkShortcutsWindow`, das ab GTK 4.18 veraltet
     ist und unter Zorin „Ctrl“, „Page_Down“ zeigt. Abweichungen: Für die Übersicht gibt es keinen Entwurf
     (Aufbau nach GNOME-Art); echte Tastendrücke nicht automatisch geprüft (nur die Aktionen).
     Nachgezogen auf Wunsch des Nutzers (2026-12-10): versteckte Dateien (Strg+H) werden ebenfalls gemerkt (Liste
     und Ordnerbaum); ein zu schmaler Bereich blendet die Spalte „Typ“ aus (wie in der geteilten Ansicht), sobald
     neben den festen Spalten weniger als 220 px für den Namen blieben, und zeigt sie wieder, wenn Platz ist.
2. **Dateioperationen** nach Entwurf „Kontextmenü, Übertragungen“: Warteschlange mit Fortschritt, Pause und
   Abbruch, Übertragungsfenster mit Konfliktfrage, Knopf in der Statuszeile, Papierkorb, Rückgängig, Umbenennen
   (auch mehrere Dateien), Zwischenablage, Ziehen und Ablegen, Kontextmenü mit Schnellleiste, „Öffnen mit“,
   „Im Terminal öffnen“, „Pfad kopieren“, Komprimieren, Eigenschaften, Rechte; dazu der **Ordnervergleich** aus dem
   Entwurf „Geteilte Ansicht“ (Vergleichsleiste, Abzeichen, Unterschiede kopieren, Umschalt+F5/F6).
   Schritte (Nutzer: „go für Phase 2“, 2026-12-10; je Schritt Bericht und Abgleich, dann weiter):
   - 2.1 **Grundlage und einfache Operationen:** Auftrags-Warteschlange im Kern (`dm-core/src/ops.rs`, eigener
     Thread, GIO, damit später auch SMB/SFTP), mit Tests. Neuer Ordner und leere Datei (Strg+Umschalt+N, Menü
     „Neu“), Umbenennen einer Datei (F2), Papierkorb (Entf) mit Hinweis „… in den Papierkorb verschoben –
     Rückgängig“, endgültig löschen (Umschalt+Entf, mit Rückfrage), Rückgängig (Strg+Z).
     **Umgesetzt 2026-12-10, Test durch den Nutzer offen.** Kern: `ops::Queue` führt Aufträge nacheinander in
     einem eigenen Thread aus (GIO, URIs), meldet Beginn, Fortschritt und Ergebnis samt Rückgängig-Angabe;
     Abbruch vorbereitet. Papierkorb über `g_file_trash`; Rückgängig sucht im Papierkorb den jüngsten Eintrag mit
     dem alten Pfad (seit dem Löschen) und schiebt ihn zurück. Endgültig löschen rekursiv, ohne Verknüpfungen zu
     verfolgen. Umbenennen prüft selbst, ob es den Namen schon gibt (lokal würde sonst ersetzt). Tests für
     Anlegen, Umbenennen samt Rückgängig, Löschen mit Verknüpfung, Reihenfolge der Warteschlange; der Test mit
     dem echten Papierkorb läuft nur von Hand (`--ignored papierkorb`). Oberfläche (`fileops.rs`): Namensfeld
     als kleines Popover (am Eintrag beim Umbenennen, am Knopf „Neu“ beim Anlegen), bei Dateien ist nur der
     Name ohne Endung vorgewählt, Meldung sofort bei ungültigem oder vorhandenem Namen; danach ist der neue bzw.
     umbenannte Eintrag markiert. Papierkorb mit Hinweis „„x“ wurde in den Papierkorb verschoben · Rückgängig“
     (Entwurf), danach ist der Nachbar markiert, so dass Entf mehrmals hintereinander geht. Gibt es keinen
     Papierkorb (manche Netzlaufwerke), folgt die Frage nach endgültigem Löschen. Rückgängig gilt im ganzen
     Programm. Dateibefehle sind aus, solange in ein Textfeld geschrieben wird (Entf, F2, Strg+Z gehören dann
     dem Feld), in „Zuletzt verwendet“ und im Papierkorb (dort nur endgültig löschen). Befehlsleiste: „Neu“,
     „Umbenennen“ und „Papierkorb“ arbeiten, Ausschneiden/Kopieren/Einfügen folgen mit 2.2. Kürzel-Übersicht um
     „Dateien“ ergänzt. Nebenbei behoben: In der Detailansicht blieb ein Ziel weiter unten (Hoch, Zurück,
     Markieren nach Anlegen) eine Zeile unter dem Rand stehen (GTK 4.14), nun wird nachgeschoben. Prüfhilfen:
     `DM_EINGABE` (Text ins Namensfeld), `DM_ANTWORT` (Rückfrage beantworten), offenes Popover als
     `…-popover.png`. Abweichungen: Für Umbenennen und Neu gibt es keinen eigenen Entwurf (Popover wie in
     Nautilus statt Bearbeiten direkt in der Zeile wie im Windows-Explorer; neuer Ordner fragt erst den Namen);
     Fortschritt langer Aufträge zeigt erst das Übertragungsfenster in 2.2 (bis dahin nur der Hinweis am Ende);
     Entf wirkt auch, wenn der Fokus im Ordnerbaum steht (auf die Auswahl der Liste).
   - 2.2 **Kopieren und Verschieben:** Zwischenablage (Strg+X/C/V, auch mit anderen Programmen), Fortschritt,
     Pause, Abbruch, Konfliktfrage, Übertragungsfenster und Knopf in der Statuszeile.
     **Umgesetzt 2026-12-10, Test durch den Nutzer offen.** Kern (`dm-core/src/transfer.rs`): Aufträge „Kopieren“
     und „Verschieben“ in der Warteschlange; vorher wird gezählt (Einträge, Bytes, Konflikte; in vorhandene Ordner
     wird zusammengeführt und tiefer verglichen). Konflikt: Frage an die Oberfläche mit Ersetzen, Beide behalten
     („Name (2).ext“), Überspringen, auf Wunsch für alle Konflikte des Auftrags. Lokale Dateien werden in Stücken
     von 32 MB kopiert (Kopie im Kernel über `copy_file_range`), damit Fortschritt, Pause und Abbruch sofort
     greifen; sonst `g_file_copy` (Netz). Zeiten und Rechte werden übernommen, Verknüpfungen als Verknüpfung
     kopiert. Beim Ersetzen wird erst in eine Teildatei geschrieben und am Ende umbenannt: Bricht die Kopie ab,
     bleibt die alte Datei. Eine halb kopierte Datei wird bei Abbruch entfernt, auch beim Beenden des Programms.
     Verschieben auf demselben Laufwerk ist ein Umbenennen, über Laufwerke hinweg Kopieren und danach Löschen
     (nur, wenn alles angekommen ist). Ein Ordner lässt sich nicht in sich selbst kopieren; Kopieren in denselben
     Ordner legt „Name (2)“ an. Rückgängig: Kopien in den Papierkorb, Verschobenes zurück. 8 neue Tests (u. a.
     Konflikte, Zusammenführen, Abbruch während Pause, abgebrochenes Ersetzen, große Datei in Stücken).
     Oberfläche: Strg+C, Strg+X, Strg+V und die Knöpfe der Befehlsleiste; das Format ist das von Nautilus
     (`x-special/gnome-copied-files`, dazu `text/uri-list` und Text), Einfügen geht also in beide Richtungen
     (geprüft mit `wl-paste`/`wl-copy`); nach dem Einfügen von Ausgeschnittenem wird die Zwischenablage geleert.
     Umschalt+F5/F6 kopieren bzw. verschieben in den anderen Bereich der geteilten Ansicht (Tastenhinweise in der
     Statuszeile wie im Entwurf). Übertragungen (`transfers.rs`) nach Entwurf: Knopf ganz rechts in der
     Statuszeile („Übertragungen: 1 aktiv · 42 %“, „· 1 Frage“ orange, danach 10 s „fertig“), darüber die Karte
     (440 px) mit „Alle pausieren“, je Auftrag Titel, Pause, Abbruch, Balken und „1,8 GB von 3,1 GB · 3,1 GB/s ·
     noch etwa 1 Sek.“, Wartende mit „wartet, startet nach der Übertragung darüber“, Konfliktkarte mit Neu/Im
     Ziel, und erledigte Aufträge mit „Rückgängig (Strg+Z)“. Bei einer Frage öffnet sich die Karte von selbst.
     Kurze Aufträge (unter 0,5 s) erscheinen nicht in der Karte, nur als Hinweis mit „Rückgängig“; danach ist das
     Eingefügte markiert. Schließt man das letzte Fenster oder beendet (Strg+Q), während noch übertragen wird,
     kommt eine Rückfrage. Prüfhilfe: `DM_KONFLIKT=ersetzen|beide|ueberspringen[,alle]`.
     Abweichungen und Ergänzungen: Rückfrage beim Beenden ist nicht im Entwurf; Umschalt+F5/F6 waren für 2.6
     geplant, sind aber schon da (der Vergleich selbst bleibt in 2.6); das Ziel im Titel ist nur der Ordnername
     („→ gross“), der Entwurf zeigt einen Pfad („→ NAS/Fotos/Sommerfest 2026“); beim Zusammenführen in einen
     vorhandenen Ordner gibt es kein Rückgängig (der Ordner war schon da). GTK meldet nach dem Einfügen von
     Ausgeschnittenem im Terminal eine harmlose Warnung (`gdk_clipboard_write_async`), weil GNOME das geleerte
     Angebot noch einmal abfragt.
   - 2.3 **Ziehen und Ablegen** (in der Liste, zwischen Bereichen, Seitenleiste, andere Programme).
     **Umgesetzt 2026-12-10, Test durch den Nutzer offen** (`dnd.rs`). Für Ziehen und Ablegen gibt es keinen
     Entwurf; Verhalten wie Nautilus. Ziehen aus jeder Zelle der drei Ansichten: die Auswahl, bzw. nur der
     Eintrag unter dem Mauszeiger, wenn er nicht markiert ist; gezogen wird eine Dateiliste, GTK macht daraus
     `text/uri-list` und die Portal-Formate (Browser, Mail, abgeschottete Programme). Bild beim Ziehen: Symbol
     des Eintrags, bei mehreren mit Anzahl. Ablegen: auf eine Ordnerzeile (Details, Liste, Symbole) in diesen
     Ordner, sonst in den angezeigten Ordner (auch im anderen Bereich der geteilten Ansicht), auf Kacheln, Orte
     und Ordner der Seitenleiste, auf den Papierkorb (hineinwerfen, mit Rückgängig) und auf die Teile der
     Pfadleiste. Ziel wird hervorgehoben (Zeile kräftiger als die Markierung, Bereich mit Rahmen). Auf demselben
     Laufwerk wird verschoben, sonst kopiert; Strg kopiert, Umschalt verschiebt (unter Wayland entscheidet der
     Compositor nach den Tasten, das Programm liest die Aktion aus dem Ablegen). Nicht erlaubt: Ordner auf sich
     selbst oder in einen eigenen Unterordner, Ablegen dort, wo schon alles liegt, „Zuletzt verwendet“.
     Abgelegt wird über dieselbe Übertragung wie in 2.2 (Fortschritt, Konflikte, Rückgängig), danach ist das
     Abgelegte markiert. Prüfhilfen: `DM_ABLEGEN_AN="x,y"` (Ziel an der Stelle zeigen und hervorheben),
     `DM_ABLEGEN="QUELLE|QUELLE>ZIEL[,verschieben]"` (Ablegen ohne Maus); 2 Unit-Tests für die Regeln.
     Nicht maschinell geprüft: das echte Ziehen mit der Maus (keine abgeschottete Sitzung, Eingaben in fremde
     Fenster vermieden), das Bild beim Ziehen und das Zusammenspiel mit dem Rahmen zum Markieren.
     Noch nicht (Vorschläge): Ordner oder Tab öffnet sich beim Verweilen während des Ziehens; Ablegen auf Tabs;
     Alt beim Ablegen fragt „Kopieren / Verschieben / Verknüpfen“.
   - 2.4 **Kontextmenü** mit Schnellleiste, „Öffnen mit“, „In neuem Tab öffnen“, „Im Terminal öffnen“, „Pfad
     kopieren“, „In anderen Bereich kopieren“, Komprimieren.
     **Umgesetzt 2026-12-10, Test durch den Nutzer offen** (`contextmenu.rs`, `launch.rs`, Kern `archive.rs`).
     Rechtsklick auf einen Eintrag (markiert ihn, wenn er es nicht ist), Menütaste oder Umschalt+F10: Menü nach
     Entwurf (310 px, Schnellleiste Ausschneiden/Kopieren/Umbenennen/Löschen, Zeilen mit Kürzel rechts, erste
     Zeile vorgewählt). „Öffnen mit „Bildbetrachter““ (Standardanwendung, bei Ordnern „Öffnen“), „Öffnen mit …“
     blättert zur Liste der Anwendungen für den Typ (Standard zuerst und gekennzeichnet). „Im Terminal öffnen“
     nimmt das in GNOME eingestellte Terminal (`x-terminal-emulator` → hier gnome-terminal) mit Startordner,
     sonst das erste bekannte; `DM_TERMINAL` überschreibt. „Pfad kopieren“ (Strg+Umschalt+C) legt die Pfade als
     Text ab. „Komprimieren …“: Name (frei vorgeschlagen) und Format (.zip, .tar.gz, .tar.xz; das zuletzt
     gewählte bleibt für die Sitzung), Hinweis, wenn es den Namen schon gibt; läuft als Auftrag mit Fortschritt,
     Pause, Abbruch und Rückgängig, schreibt in eine Teildatei, Verknüpfungen bleiben Verknüpfungen, Rechte und
     Zeiten kommen mit (Bibliotheken `zip`, `tar`, `flate2`, `lzma-rust2`, alle MIT bzw. Apache-2.0; 3 Tests,
     geprüft mit `unzip -t` und `tar -x`). Einträge hängen an Fensteraktionen und sind grau, wenn sie nicht
     gehen. Prüfhilfe `DM_MENUSEITE=apps`. Abweichungen und Ergänzungen: Rechtsklick ins Leere zeigt ein Menü
     für den Ordner (Neuer Ordner, Neue leere Datei, Einfügen, Terminal, Pfad kopieren, Versteckte Dateien,
     Eigenschaften), das nicht im Entwurf steht; ohne Gleitübergang zur Seite „Öffnen mit“ (GTK 4.14 verkleinert ein
     offenes Popover nicht, daher neu an derselben Stelle). Nicht maschinell geprüft: der Rechtsklick mit der
     Maus und der Start des echten Terminals (geprüft mit einem Probe-Programm, das den Startordner notiert).
     **An den Entwurf angeglichen 2026-12-12** (Hinweis des Nutzers; gilt auch für das Menü der Seitenleiste):
     Strichsymbole aus dem Entwurf (`icons.rs`, Modul `draw`) statt der gefüllten des Systemdesigns, erste Zeile
     sichtbar vorgewählt und die Hervorhebung folgt Maus und Pfeiltasten, „In neuem Tab öffnen“ steht immer da
     (bei Dateien grau), Abstände. Die Farben (Dunkelblau, Verlauf auf „Öffnen“) kommen weiter vom eingestellten
     Zorin-Design, im ganzen Programm. Am selben Tag auf Wunsch des Nutzers auch die Befehlsleiste mit den Strichsymbolen und
     Winkeln des Entwurfs, danach ebenso die Kopfleiste (Seitenleiste, Zurück, Vor, Hoch, Neu laden, Menü und das
     Symbol vorn in der Pfadleiste; ab Testpaket 0.2.1-1). Vom System bleiben die Lupe im Suchfeld und
     die Fensterknöpfe.
   - 2.5 **Mehrere umbenennen, Eigenschaften und Rechte** (Alt+Enter).
     **Umgesetzt 2026-12-10, Test durch den Nutzer offen** (`renamemany.rs`, `properties.rs`, Kern `rename.rs`,
     `usage.rs`). F2 bei mehreren markierten öffnet „n Elemente umbenennen“ mit drei Regeln: Ersetzen (Suchen,
     Ersetzen durch, Groß-/Kleinschreibung beachten; der gemeinsame Anfang wie „IMG_“ ist vorgeschlagen),
     Nummerieren (Vorlage mit `#`, `##` = zweistellig, Startwert; Vorschlag „Ordnername ##“; Reihenfolge der
     Ansicht) und Groß/klein (klein, GROSS, Jedes Wort Groß). Die Endung bleibt immer. Darunter die Vorschau
     jeder Zeile (alt → neu) mit Problemen in Rot (doppelt, gibt es schon, ungültig, Punkt am Anfang);
     „Umbenennen“ ist erst frei, wenn alles geht. Ein Auftrag für alle, in zwei Durchgängen über vorübergehende
     Namen (Tausch a ↔ b, reine Groß-/Kleinschreibung auf SMB/exFAT), nie wird eine fremde Datei ersetzt;
     Rückgängig für alle zusammen; danach sind die neuen Namen markiert. Alt+Enter (auch Kontextmenü):
     Eigenschaften als Dialog mit Symbol, Name, Typ, Größe, Inhalt (Ordner im Hintergrund gezählt, mit
     Zwischenständen, ohne Verknüpfungen zu folgen; geprüft gegen `find`: 185 034 Dateien in /usr/share genau),
     Ort, Verknüpfungsziel, Geändert, Erstellt, Zuletzt geöffnet, Freier Platz; ohne Auswahl für den angezeigten
     Ordner, bei mehreren die Summe. Rechte je Besitzer, Gruppe, Andere als Stufen (Dateien: Kein Zugriff / Nur
     lesen / Lesen und schreiben; Ordner: Kein Zugriff / Nur ansehen / Ansehen und ändern), bei Dateien
     „Als Programm ausführen“, dazu `rwxr-x---` und Oktalwert; gilt sofort (wie Nautilus), bei Fehler zurück
     mit Meldung; nur der Besitzer kann ändern, sonst gesperrt mit Hinweis. Prüfhilfen: `DM_MARKIEREN` mit
     mehreren Namen („a|b“), `DM_UMBENENNEN`, `DM_ANTWORT=rename`, `DM_RECHTE`. Nicht im Entwurf (der zeigt
     keine der beiden Ansichten): Aufbau nach GNOME-Art (libadwaita-Dialoge). Nicht umgesetzt: Rechte für
     mehrere zugleich und rekursiv für Ordnerinhalte, Besitzer/Gruppe ändern (braucht root), Muster mit
     Datum/EXIF beim Umbenennen; auf Wunsch später.
   - 2.6 **Ordnervergleich** in der geteilten Ansicht.
     **Umgesetzt 2026-12-11, Test durch den Nutzer offen** (`compare.rs`, Kern `compare.rs`). Strg+F3 oder
     Hauptmenü „Ordner vergleichen“ (schaltet die geteilte Ansicht mit ein; Strg+F3, das × der Leiste oder F3
     beenden ihn). Leiste nach Entwurf über beiden Bereichen: Symbol, „Ordner vergleichen“, Zähler (gleich,
     nur links, neuer links, nur rechts, dazu neuer rechts und anders, wenn vorhanden), „Nur Unterschiede
     zeigen“, „N Unterschiede nach rechts kopieren“ (Richtung vom aktiven Bereich aus, bei rechts aktiv „nach
     links“), ×. In „Details“ die Spalte „Vergleich“ mit Abzeichen (gleich, nur links/rechts, neuer, älter,
     anders), in „Symbole“ das Abzeichen oben rechts auf dem Symbol (ohne „gleich“, wie im Entwurf), in
     „Liste“ hinter dem Namen. Verglichen wird nach Namen, Größe und Änderungszeit (bis 2 Sekunden Abstand
     gilt als gleich, wegen FAT/exFAT/SMB); gleiche Zeit bei anderer Größe oder Datei gegen Ordner ist
     „anders“; Ordner auf beiden Seiten werden nicht hineinverfolgt und bekommen kein Abzeichen; versteckte
     Dateien zählen nur, wenn sie gezeigt werden. Neu verglichen wird nach jeder Änderung in einem der
     Bereiche (gebündelt), auch nach dem Kopieren. „Unterschiede kopieren“ kopiert, was nur im aktiven Bereich
     liegt oder dort neuer ist, über die Übertragung aus 2.2; ältere Dateien drüben werden erst nach der
     Konfliktfrage ersetzt (Zeitstempel bleiben), „anders“ wird nie kopiert. Prüfhilfen `DM_RECHTS=ORDNER`
     (Ort des rechten Bereichs) und `DM_NUR_UNTERSCHIEDE=1`; 1 Unit-Test für die Regeln. Abweichungen und
     Ergänzungen: Abzeichen „älter“ und „anders“ sowie die Zähler „neuer rechts“ und „anders“ stehen nicht im
     Entwurf; das Starten des Vergleichs zeigt der Entwurf nicht (hier Strg+F3 und Hauptmenü). Noch nicht
     (Vorschläge): Inhalt vergleichen (Prüfsumme) bei gleicher Größe und Zeit, Unterordner mitvergleichen,
     bei „anders“ fragen, welche Seite gilt.
3. **Netz und Server:** SMB und SFTP über gvfs, „Mit Server verbinden …“, gespeicherte Verbindungen, Lesezeichen,
   Laufwerke einbinden und auswerfen, Statuspunkte in der Seitenleiste, schnelles Scheitern bei offline (Zeitlimits,
   nie im Oberflächen-Thread, Hinweis mit „Erneut versuchen“ wie im Entwurf).
   Schritte (Freigabe „go für Phase 3“ am 2026-12-11; je Schritt umsetzen, dann abstimmen):
   - 3.1 **Verbinden und schnelles Scheitern:** Netzorte öffnen (Probe, Einbinden mit Anmeldung, Lesen),
     Hinweis „nicht erreichbar – nach 0,8 s abgebrochen“ mit „Erneut versuchen“, Statuspunkte in der
     Seitenleiste, „smb · 4 ms“ im Bereichskopf, „Mit Server verbinden …“ mit gespeicherten Verbindungen.
     **Umgesetzt 2026-12-11, Test durch den Nutzer offen** (Kern `net.rs`, `connect.rs`, `pane.rs`,
     `sidebar.rs`). Vor jedem Öffnen eines Netzorts (smb, sftp, ftp, dav, afp, nfs) prüft ein Hintergrund-Faden,
     ob der Server antwortet: Namensauflösung höchstens 1,5 s, TCP-Verbindung zum Dienst-Port höchstens 0,8 s
     (IPv4 zuerst). Erst danach wird gvfs gefragt; ist der Ort noch nicht eingebunden, bindet der Bereich ihn
     ein (Benutzer/Passwort fragt der GTK-Dialog, Merken im Schlüsselbund). Scheitert die Probe, kommt sofort
     der Hinweis mit Grund („nicht erreichbar – nach 0,8 s abgebrochen“, „nicht gefunden (Name unbekannt)“,
     „erreichbar, aber der Dienst antwortet nicht“) und „Erneut versuchen“; liest ein eingebundener Ort nach
     8 s noch nichts, kommt „antwortet nicht“ (ebenfalls mit „Erneut versuchen“). Kopf des Bereichs in der
     geteilten Ansicht: Punkt und „smb · 4 ms“ bzw. „offline“. Seitenleiste: jeder Netzort (eingebunden oder
     Lesezeichen) wird beim Start, bei Änderungen und jede Minute angetestet (nur solange das Fenster aktiv
     ist), grüner Punkt mit Art bzw. grauer Punkt mit „offline“, Hinweis mit Antwortzeit; eingebundene Orte
     tragen den Namen ihres Lesezeichens. Wurzel einer Freigabe heißt „fotos auf nas“ (Pfadleiste, Tab).
     „Mit Server verbinden …“ (Seitenleiste und Hauptmenü): Adresse mit Knöpfen SMB/SFTP/WebDAV/FTP, Probe
     schon beim Tippen („antwortet (3 ms)“ bzw. Grund), Prüfung der Adresse, „In der Seitenleiste merken“ mit
     Namen (Lesezeichen in `~/.config/gtk-3.0/bookmarks`, wie Nautilus; die Seitenleiste folgt Änderungen
     der Datei sofort), Liste „Gespeichert“ (Klick setzt die Adresse, Papierkorb entfernt das Lesezeichen).
     Nebenbei: GIO-Warnungen bei Orten ohne `is-symlink` oder `size` (z. B. „Zuletzt verwendet“, WebDAV)
     behoben. Geprüft mit Dokumentations-Adressen (RFC 5737) und lokalen Testservern auf 127.0.0.1 (WebDAV mit
     und ohne Passwort), nicht mit NAS oder Server. Prüfhilfen `DM_LESEZEICHEN=DATEI` (statt der echten
     Lesezeichen), `DM_ADRESSE`, `DM_ANTWORT=connect`, Aktion `connect-server`; 6 Unit-Tests im Kern.
     Abweichungen und Ergänzungen: Den Dialog „Mit Server verbinden“ zeigt der Entwurf nicht (Aufbau nach
     GNOME-Art); „smb · 4 ms“ erscheint wie im Entwurf nur im Kopf der geteilten Ansicht, in der einfachen
     Ansicht nur über den Punkt in der Seitenleiste; die Passwortabfrage ist der GTK-Standarddialog (bei
     manchen Servern ohne Bereichsnamen steht dort „für »«“; eigener Dialog wäre ein Vorschlag).
   - 3.2 **Laufwerke einbinden und auswerfen:** nicht eingebundene Datenträger zeigen und per Klick einbinden,
     Auswerfen/Trennen (Knopf und Kontextmenü der Seitenleiste), Lesezeichen umbenennen und entfernen dort.
     **Umgesetzt 2026-12-11, Test durch den Nutzer offen** (`sidebar.rs`). Nicht eingebundene Datenträger
     stehen blass unter „Laufwerke“ („nicht eingebunden“), nicht verbundene Online-Konten (z. B. Google aus
     den GNOME-Online-Konten) blass unter „Netzwerk“; Klick oder Enter bindet ein (Anmeldung über GTK) und
     öffnet. Eingebundene Orte, die sich aushängen lassen, haben rechts ⏏: „Auswerfen“ bei
     Wechseldatenträgern (danach „kann jetzt entfernt werden“), sonst „Aushängen“, bei Netzorten „Trennen“;
     „wird noch benutzt“ als eigene Meldung. Bereiche, die in dem Ort stehen, wechseln vorher in den
     persönlichen Ordner, ebenso wenn ein Ort von außen ausgehängt oder ein Stick gezogen wird.
     Kontextmenü der Seitenleiste (Rechtsklick, Menü-Taste, Umschalt+F10), Aufbau wie das Kontextmenü der
     Liste: Öffnen, In neuem Tab öffnen (bzw. Einbinden/Verbinden), Auswerfen/Aushängen/Trennen, bei
     Netz-Lesezeichen „Umbenennen …“ und „Aus der Seitenleiste entfernen“, bei eingebundenen Netzorten ohne
     Lesezeichen „In der Seitenleiste merken“ (alles in der Lesezeichen-Datei wie bei Nautilus).
     Geprüft mit einem lokalen WebDAV-Testserver auf 127.0.0.1 (Menü, Umbenennen, Merken, Trennen aus einem
     geöffneten Ordner, Entfernen) und mit Test-Lesezeichen; USB-Datenträger und das Einbinden des
     Google-Kontos nicht geprüft (kein Stick angesteckt; das Konto ist echt). Prüfhilfe
     `DM_SEITENMENUE="Name"` bzw. `"Name>Eintrag"` (Menü einer Zeile öffnen bzw. Eintrag wählen), mit
     `DM_EINGABE` für den neuen Namen. Nicht im Entwurf: Knopf ⏏ und Kontextmenü der Seitenleiste.
   - 3.3 **Netzwerk durchsuchen:** Server im lokalen Netz finden.
     **Umgesetzt 2026-12-11, Test durch den Nutzer offen** (Kern `discover.rs`, `connect.rs`). gvfs findet
     hier nichts (`network:///` leer: für WS-Discovery fehlt das Paket `wsdd`, NetBIOS antwortet nicht mehr,
     über mDNS kündigt kein Gerät Dateidienste an); daher eine eigene Suche ohne Zusatzpakete:
     WS-Discovery (wie Windows: Probe an 239.255.255.250:3702, nur Rechner `pub:Computer`, keine Drucker;
     ohne Adresse in der Antwort ein „Resolve“, dann der Rechnername per „Get“ an die gemeldete Adresse) und
     mDNS/DNS-SD (Frage nach `_smb`, `_sftp-ssh`, `_ssh`, `_webdav(s)`, `_ftp`, `_nfs`, `_afpovertcp` mit
     Antwort direkt an uns, fehlende SRV-Angaben werden nachgefragt). Alles im Hintergrund, 2 s Zuhören, je
     Name höchstens 1 s; als Adresse dient der Name, wenn er sich zur selben IP auflöst, sonst die IP.
     Anzeige im Dialog „Mit Server verbinden …“ als Gruppe „Im Netzwerk gefunden“ (Treffer erscheinen
     sofort, Kreisel während der Suche, „Erneut suchen“, „Nichts gefunden“ mit Hinweis); Klick setzt
     Adresse und Namen. Im lokalen Netz geprüft: findet Samba mit wsdd und Windows
     (dieses über „Resolve“), erster Treffer nach rund 50 ms, Drucker ausgefiltert. Ein Server, der sich
     weder per WS-Discovery noch per mDNS meldet, wird nicht gefunden (bei OpenMediaVault z. B. WSDD bzw.
     Zeroconf in den Einstellungen; Änderungen am Server nur nach OK). 3 Unit-Tests mit nachgebauten Antworten
     (WS-Discovery, Drucker, Resolve, mDNS-Paket mit Zeigern, kaputte Pakete), dazu ein Handtest
     `cargo test -p dm-core suche_im_netz -- --ignored --nocapture` (gibt keine Namen aus). Nicht im Entwurf:
     die Gruppe „Im Netzwerk gefunden“. Vorschläge: gefundene Server auch in der Seitenleiste; Freigaben eines
     gefundenen Rechners gleich aufklappen; auf Wunsch „Netz absuchen“ (Port 445/22 im eigenen Subnetz) für
     Geräte, die sich nicht melden.
4. **Suche** nach Entwurf „Sofortsuche“: Index über die ganze Platte (erster Lauf parallel, danach Änderungen über
   fanotify bzw. inotify), Bereich, Kurzsyntax, Filter-Chips, Spalte zum Eingrenzen, markierte Fundstelle;
   Inhaltssuche später.
   Schritte (Freigabe „go für Phase 4“ am 2026-12-11; je Schritt umsetzen, dann abstimmen):
   - 4.1 **Index im Kern** (`index.rs`, `query.rs`).
     **Umgesetzt 2026-12-11** (nur Kern, noch nichts zu sehen). Eingelesen werden alle lokalen Dateisysteme aus
     `/proc/self/mounts` (ext4, btrfs, xfs, vfat, exfat, ntfs …; keine Pseudo-, Netz- und Snap-Dateisysteme),
     je Dateisystem nur dieses (wie `find -xdev`), parallel mit einem Faden je Kern, abbrechbar, mit
     Fortschritt. Je Eintrag 24 Byte (Eltern, Name als Ausschnitt eines großen Texts, Größe, Änderungszeit,
     Art aus der Endung, versteckt), Namen einmal wie geschrieben und einmal klein mit gleichen Byte-Positionen.
     Zwischenspeicher als Datei (prüft beim Laden alle Verweise, eine kaputte Datei wird verworfen).
     Suche parallel: alle Wörter müssen vorkommen (ohne Groß-/Kleinschreibung, auch Umlaute), Bewertung
     gleich > beginnt mit > Wortanfang > irgendwo, dann neueste zuerst; höchstens N Treffer, gezählt werden
     alle; Fundstelle für die Markierung; Bereich „unter diesem Ordner“; versteckte nur auf Wunsch oder wenn
     der Suchtext mit „.“ beginnt. Zählungen für „Eingrenzen“: Typ, Ort (`~/Bilder`, andere Datenträger,
     `/usr`), Geändert (heute, diese Woche, dieses Jahr, älter). Kurzsyntax: Wörter, `"mit Leerzeichen"`,
     Muster `*.jpg`/`IMG_48??.*`, `größer:1M`, `kleiner:500k`, `geändert:heute|gestern|woche|monat|jahr|2026|
     2026-09|2026-09-14`, `typ:bilder|dokumente|videos|audio|archive|code|ordner|dateien`, `ext:pdf`; auch
     ae/oe/ue und englische Schlüssel; Chips mit Text wie im Entwurf („Größe: über 1 MB“). Gemessen auf dem
     Laptop (8 Kerne, SSD): 1,25 Mio. Einträge in 1–2 s eingelesen (Platte im Cache), Zwischenspeicher 55 MB,
     speichern 0,2 s, laden 0,13 s; Suchen 3–13 ms, „e“ (510 000 Treffer) 57 ms, `*.jpg` 6 ms. Speicher etwa
     80 MB im Programm. 7 Unit-Tests, dazu der Handtest
     `cargo test --release -p dm-core platte -- --ignored --nocapture`.
   - 4.2 **Oberfläche nach Entwurf „Sofortsuche“:** eigene Ansicht im Fenster (großes Suchfeld, Bereich,
     Chips, Spalte „Eingrenzen“, Treffer mit Fundstelle und Ordner, Zeile „238 Treffer in 9 ms · Index
     aktuell“, Tasten Enter/Strg+Enter/Esc); Index beim Start aus dem Zwischenspeicher, danach im Hintergrund
     neu einlesen. Öffnen: Vorschlag Strg+Umschalt+F, Hauptmenü und Enter im Ordner-Suchfeld (der Entwurf
     zeigt den Einstieg nicht).
     **Umgesetzt 2026-12-11** (`search.rs`, Freigabe „go für 4.2“): eigene Seite des Fensters (ohne
     Seitenleiste, wie im Entwurf) mit Zurück, großem Suchfeld samt Hinweis, Bereich (Dieser Ordner /
     Persönlicher Ordner / Ganzer Rechner; „+ Netzlaufwerke“ ausgegraut bis 4.3), Chips mit ×, „+ Filter“
     (Typ, Größe, Geändert), Zählzeile „N Treffer in N ms · Index aktuell (vor N Min.) · 1,3 Mio. Dateien“,
     Spalte „Eingrenzen“ (Typ, Ort, Geändert; je Gruppe ohne ihren eigenen Filter gezählt, damit man
     umschalten kann; Klick setzt bzw. entfernt den Filter), Trefferliste Name mit gelb markierter
     Fundstelle, Ordner (mit `~`, Kennzeichen USB), Größe, Geändert; Fußzeile mit Tasten. Enter öffnet
     (Ordner im aktiven Bereich, Datei mit ihrem Programm), Strg+Enter öffnet den Ordner mit markiertem
     Treffer, ↑↓/Bild↑↓ aus dem Suchfeld, Esc schließt. Einstieg: Strg+Umschalt+F, Hauptmenü „Überall
     suchen …“, Enter im Ordner-Suchfeld (übernimmt den Text). Solange die Suche offen ist, sind die
     Fensteraktionen (Entf, F2, Strg+X …) gesperrt, damit sie nicht unsichtbar auf den Ordner dahinter
     wirken. Index: beim Programmstart aus `~/.cache/dateimanager/index.bin` (55 MB), älter als 15 Minuten
     → im Hintergrund mit halber Kernzahl neu einlesen und speichern; während des Einlesens sucht die
     Ansicht im alten Stand. Versteckte Dateien nach der Einstellung des aktiven Bereichs. Geprüft mit
     Testbaum (hell, dunkel, Typ-Filter, Bereich „Dieser Ordner“ mit Ort, Strg+Enter) und auf dem echten
     Index (1,3 Mio. Einträge, Suche 14 ms). Abweichungen vom Entwurf: Ort-Kennzeichen „NAS“ erst mit
     4.3; die Spalte zeigt die 8 häufigsten Orte; die Ordnung der Treffer folgt der Güte (gleich, beginnt
     mit, Wortanfang, irgendwo), nicht dem Beispiel im Entwurf.
   - 4.3 **Aktuell halten und Netzlaufwerke:** Änderungen nachziehen; inotify erlaubt hier nur 65 536
     überwachte Ordner, allein der persönliche Ordner hat rund 89 000 (fanotify für ganze Dateisysteme braucht
     root). Vorschlag: inotify für die häufig benutzten Orte, sonst regelmäßig neu einlesen (unter 2 s);
     Alternativen: Grenze per sysctl erhöhen oder ein kleiner Systemdienst mit fanotify (beides nur nach OK).
     „+ Netzlaufwerke“: eingebundene Netzorte auf Wunsch mit einlesen.
     **Umgesetzt 2026-12-11** (Freigabe „go für 4.3 mit deinem Vorschlag“). Kern: `Index::patch` zieht
     gemeldete Ordner nach (ihr Inhalt neu gelesen, neue Unterordner ganz, alles andere übernommen; ganze
     Platte 80 ms), `merge` hängt Netzlaufwerke an (Kennzeichen je Eintrag, gesucht nur mit Schalter),
     `watch_dirs` wählt die Ordner zum Überwachen, `net_roots` die Netzorte. App (`search.rs`): Index-Dienst
     mit einem Auftrag zur Zeit (laden, ganz einlesen, nachziehen, Netz), Wünsche dazwischen werden gemerkt.
     Überwacht werden höchstens 8 000 Ordner des persönlichen Ordners, flache Ebenen zuerst, ohne versteckte,
     Verknüpfungen und Bauordner (`target`, `node_modules`, `__pycache__`, `venv`, `build`); dazu melden offene
     Ordner ihre Änderungen. Nachziehen 2 s nach der letzten Änderung, danach mindestens 10 s Pause. Ganz neu
     einlesen alle 15 Minuten, wenn die Last unter der halben Kernzahl liegt (2 Fäden). Belegt waren vorher
     393 von 65 536 inotify-Überwachungen; mit dem Programm rund 8 000 mehr. Zwischenspeicher nur mit dem
     lokalen Teil. „+ Netzlaufwerke“ (gemerkt): gvfs-Einhängepunkte von Servern (SMB, SFTP, WebDAV, FTP, NFS,
     AFP) und Netz-Dateisysteme des Kernels (cifs, nfs, sshfs …); nicht Cloud-Konten (Google Drive, OneDrive)
     und Geräte (Handy, Kamera). Eingelesen beim Einschalten, wenn älter als 15 Minuten, und beim Ein- oder
     Aushängen; höchstens 2 Minuten. Treffer mit Kennzeichen (NAS, SFTP, WebDAV, FTP) und Ort „daten auf nas“
     statt des gvfs-Pfads; „Dieser Ordner“ geht auch auf einem Netzlaufwerk. Bei einer Änderung des Index
     bleibt die Auswahl beim selben Treffer. Geprüft: Datei und Ordner während offener Suche angelegt →
     nach etwa 2 s in der Liste; WebDAV (rclone, nur 127.0.0.1) über gvfs eingebunden, mit und ohne Schalter
     gesucht, Strg+Enter auf einen Netz-Treffer, „Dieser Ordner“ auf dem Netzlaufwerk; echter Lauf 8 004
     Überwachungen, 284 MB Speicher. Bekannt: Änderungen tiefer im persönlichen Ordner (jenseits der 8 000) und
     außerhalb davon kommen erst beim regelmäßigen Einlesen; Netzlaufwerke werden nicht überwacht.
     Damit ist Phase 4 umgesetzt (Inhaltssuche bleibt für später).
   - **Testpaket 0.1.0-1** (2026-12-11, auf Wunsch des Nutzers zum Test auf einem zweiten Laptop mit Zorin OS):
     `cargo deb -p dm-app`, enthält `/usr/bin/dateimanager`, den Menüeintrag (ohne `MimeType`, ersetzt Nautilus
     also nicht) und die Lizenzen; Abhängigkeiten automatisch (GTK 4, libadwaita ≥ 1.5, glibc ≥ 2.39),
     empfohlen gvfs-backends und gvfs-fuse. Symbol vorerst das des Systems (`system-file-manager`).
4b. **Offene Punkte vor Phase 5** (Entscheidung Nutzer 2026-12-11: alle Vorschläge bis auf den Abschnitt
   „Lesezeichen“ umsetzen, und zwar vor Phase 5; parallel testet der Nutzer das Testpaket auf einem zweiten
   Laptop). Vorgeschlagene Schritte, je nach „go“:
   - 4b.1 **Tabs und Ziehen** (umgesetzt 2026-12-11): Tabs per Ziehen verschieben, zuletzt geschlossenen Tab
     wiederherstellen (Strg+Umschalt+T), Ablegen auf Tabs, Ordner und Tabs öffnen sich beim Verweilen während
     des Ziehens. Umsetzung: Ein Tab wandert beim Ziehen in der Leiste mit (wie im Browser), wird dabei aktiv
     und ist abgeblendet; das Zugbild ist ein Standbild des Tabs. Nur innerhalb eines Fensters (Ziehen in ein
     anderes Fenster oder hinaus als neues Fenster: nicht umgesetzt, Vorschlag). Zusätzlich per Tastatur
     Strg+Umschalt+Bild↑/↓ (Tab nach links/rechts, wie Nautilus und Browser). Strg+Umschalt+T öffnet den
     zuletzt geschlossenen Tab an seiner alten Stelle, mit Verlauf (Zurück/Vor) und, war er geteilt, mit beiden
     Bereichen; gemerkt werden bis zu 20 je Fenster, auch im Hauptmenü („Geschlossenen Tab wiederherstellen“,
     ausgegraut, wenn keiner da ist). Dateien auf einen Tab: in den Ordner seines aktiven Bereichs, Regeln wie
     beim übrigen Ablegen (2.3). Verweilen: über einem Tab wechselt die Ansicht nach 0,5 s (auch wenn dort nicht
     abgelegt werden darf), über einem Ordner in Liste, Seitenleiste (Orte, Baum) und Pfadleiste öffnet er sich
     nach 0,8 s; nicht der gezogene Ordner selbst, keiner darin und nicht der Papierkorb. Geprüft mit
     Prüfhilfen (Tab ziehen in beide Richtungen, Tastatur, Wiederherstellen mit Verlauf und geteilt, Ablegen
     auf Tab, Verweilen über einer Ordnerzeile, hell und dunkel); echtes Ziehen mit der Maus noch nicht (keine
     Eingaben in die Arbeitsfläche), das prüft der Nutzer.
   - 4b.2 **Dateien** (umgesetzt 2026-12-11): Rechte für mehrere Dateien auf einmal, Datum bzw.
     EXIF-Aufnahmedatum beim Umbenennen, Ordnervergleich auf Wunsch nach Inhalt. Umsetzung:
     *Rechte:* Eigenschaften zeigt bei mehreren Einträgen die Rechte aller; weichen sie ab, steht in der Stufe
     „unterschiedlich“ (nur dann wählbar), „Zusammengefasst“ nennt die Zahl. Eine Änderung gilt für alle, je
     Eintrag mit seinen Regeln (Ordner r-x/rwx, bei Dateien bleibt das Ausführen-Bit; Schalter „Als Programm
     ausführen“ nur ohne Ordner, „bei manchen an“). Nur wenn alle dir gehören; Fehler je Eintrag, der Rest gilt.
     Nicht umgesetzt: Rechte auch für den Inhalt von Ordnern (rekursiv), Vorschlag.
     *Umbenennen nach Datum:* vierte Seite „Datum“ in „Mehrere umbenennen“: Quelle „Aufnahme, sonst Änderung“
     oder „Änderungsdatum“, Form `2026-07-04 18.30.05`, `2026-07-04` oder `20260704_183005` (keine
     Doppelpunkte wegen SMB/Windows), Stelle statt/vor/hinter dem Namen; gleiche Namen (Serienbilder) bekommen
     „ (2)“ usw.; Zeilen ohne Aufnahmedatum sagen es. EXIF über die Bibliothek `kamadak-exif` (BSD-2-Clause;
     JPEG, TIFF/RAW, HEIF/HEIC, PNG, WebP), gelesen im Hintergrund erst beim Öffnen der Seite; Netzorte ohne
     Pfad nur die ersten 512 KiB. Videos haben kein EXIF (dort das Änderungsdatum).
     *Vergleich nach Inhalt:* Schalter „Nach Inhalt“ in der Vergleichsleiste (im Entwurf nicht vorgesehen):
     gleich große Dateien werden im Hintergrund Byte für Byte verglichen (statt Prüfsumme: bricht beim ersten
     Unterschied ab und liest nichts doppelt); gleicher Inhalt gilt als „gleich“ auch bei anderer Zeit, anderer
     Inhalt bei gleicher Zeit als „anders“. Fortschritt im Schalter („Nach Inhalt · 12/40“), Ergebnisse gemerkt,
     solange Größe und Zeiten gleich bleiben. Die Zähler der Leiste werden bei schmalem Fenster abgeschnitten,
     statt das Fenster zu verbreitern (bei 1280 px mit Seitenleiste trifft das den letzten Zähler).
     Geprüft mit Prüfhilfen (3 Dateien mit 644/600/755 → alle „Nur lesen“ für Gruppe und Andere, Ausführen
     blieb; Test-JPEGs mit EXIF → Datum samt „(2)“, Textdatei mit Änderungsdatum; Vergleich mit gleichem
     Inhalt bei anderer Zeit, anderem Inhalt bei gleicher Zeit, 150 MB). Neue Prüfhilfen: `DM_UMBENENNEN=
     "datum|QUELLE|FORM|STELLE"`, `DM_NACH_INHALT=1`.
   - 4b.3 **Netz:** eigener Passwort-Dialog für Server, gefundene Server in der Seitenleiste, Knopf
     „Netz absuchen“. Dafür gab es keinen Entwurf: Skizze auf der Entwurfs-Leinwand (Zeichenfläche „4b.3 Netz“),
     abgenommen 2026-12-11 mit der Vorgabe, dass „Netz absuchen“ nur die bisherige Suche wiederholt (keine
     Portprüfung im Subnetz). **Umgesetzt 2026-12-11, Test durch den Nutzer offen** (`login.rs`, `netfind.rs`,
     `sidebar.rs`).
     *Anmelden:* eigener Dialog statt des GTK-Standarddialogs für alle Einbindungen (Netzorte, gefundene Server,
     Online-Konten und Datenträger). Kopf mit Name, Freigabe, Art und Adresse; die Felder richten sich nach dem,
     was gvfs verlangt: Benutzer, Domäne (nur wenn verlangt, z. B. SMB), Passwort mit Auge, „Mit Benutzerkonto /
     Als Gast“ nur wenn möglich, „Passwort merken“ (Nicht / Bis zum Abmelden / Dauerhaft, Vorgabe Dauerhaft,
     Schlüsselbund) nur wenn möglich. Nach „Verbinden“ bleibt der Dialog mit „Verbinde …“ offen, bis das Einbinden
     fertig ist; lehnt der Server ab, steht „Benutzer oder Passwort falsch“ im Dialog, Eingaben bleiben, das
     Passwortfeld ist markiert (fragt gvfs nicht selbst neu, startet „Verbinden“ einen neuen Versuch). Abbrechen
     und Esc sind still („Verbinden abgebrochen“). Rückfragen des Servers (z. B. unbekannter SSH-Schlüssel) kommen
     als Rückfrage mit den Antworten des Servers. Technisch: `gio::MountOperation` mit eigenen Handlern; deren
     Standard-Handler antwortet sonst sofort „nicht behandelt“.
     *Im Netz gefunden:* eigener Abschnitt der Seitenleiste unter den gemerkten Servern, gleiche Suche wie im
     Dialog „Mit Server verbinden …“ (WS-Discovery, mDNS), einmal beim Start im Hintergrund (für alle Fenster
     gemeinsam), Treffer erscheinen sofort, „Nichts gefunden“ nach leerer Suche. Klick öffnet den Server, ▸ zeigt
     die Freigaben (erst beim Aufklappen wird eingebunden, ggf. mit Anmeldung; scheitert es, Hinweis und die
     Zeile klappt zu), „+“ beim Überfahren bzw. Kontextmenü „In der Seitenleiste merken“ legt ein Netz-Lesezeichen
     an, der Server steht dann oben. Gemerkte Server erscheinen nicht doppelt; ein über „Im Netz gefunden“
     eingebundener Server steht zusätzlich oben unter „Netzwerk“ (eingebunden), damit die aufgeklappte Zeile beim
     Einbinden nicht wegspringt. *Netz absuchen:* letzte Zeile des Abschnitts, wiederholt die Suche; während der
     Suche „Netz wird abgesucht …“ mit Kreisel (ohne Fortschrittsbalken und „Abbrechen“ der Skizze: die Suche
     dauert nur rund 2 s, eine Portprüfung gibt es nicht).
     Geprüft mit einem WebDAV-Testserver mit Passwort auf 127.0.0.1 (rclone): falsches Passwort → Meldung im
     Dialog, dann richtiges → Dateiliste; falsch → Abbrechen → still; gefundenen Server (nachgebaut, zeigt auf den
     Testserver) aufklappen → Anmeldung, Einbinden, Inhalt; Merken über das Kontextmenü (Test-Lesezeichendatei);
     nur Anzeigen bindet nichts ein; echte Suche im lokalen Netz (wie in 3.3), hell und dunkel.
     Beim Test nie gemerkt (kein Eintrag im echten Schlüsselbund). Nicht geprüft: SMB mit Domäne und „Als Gast“,
     SFTP mit Schlüssel-Rückfrage (kein Testserver; Prüfung durch den Nutzer am NAS/Server). Neue Prüfhilfen:
     `DM_ANMELDEN="benutzer|passwort[|domäne]"` (Versuche mit „;“, `gast`, `abbrechen`; `DM_ANMELDEN_MS`),
     `DM_NETZFUND="name|art|rechner[|port];…"` (nachgebaute Treffer, `DM_NETZFUND_MS` hält die Suche offen),
     `DM_AUFKLAPPEN="Name"` (gefundenen Server aufklappen).
   - 4b.4 **Inhaltssuche** (Vorschlag und „go für 4b.4“ am 2026-12-12; **umgesetzt 2026-12-12, Test durch den
     Nutzer offen**; Kern `extract.rs`, `content.rs`, Oberfläche `search.rs`). Text in Dateien finden, anders als
     zuerst geplant **ohne eigenen Textindex**: Messung auf dem Laptop rund 56 000 Text- und Code-Dateien (880 MB)
     im persönlichen Ordner, ganz durchsucht in 0,5 s (beim ersten Mal 3,4 s); ein Textindex läge bei mehreren
     hundert MB, müsste nachgezogen werden und wäre eine zweite Kopie der Dokumente.
     *Kern:* Der Namensindex wählt die Dateien aus (Bereich, Name/Muster, Größe), gelesen werden sie bei jeder Suche
     frisch, parallel (ein Kern bleibt frei), zuletzt geänderte zuerst, abbrechbar. Alle Wörter müssen vorkommen
     (ohne Groß-/Kleinschreibung, auch Umlaute), `"zwei Wörter"` auch über einen Zeilenumbruch. Arten: Text und Code
     (UTF-8, UTF-16 mit Kennung, sonst Windows-1252; bis 10 MB), PDF über `pdftotext` (Paket `poppler-utils`, jetzt
     Abhängigkeit; Grenze 20 s), Word/Excel/PowerPoint (neues Format), LibreOffice, EPUB (bis 100 MB). Nicht: gescannte
     PDF ohne Text, `.doc/.xls/.ppt`, Bilder, Archive, Verknüpfungen, Bau- und Paketordner unterhalb des Bereichs
     (`target`, `node_modules`, `build`, `venv`, `__pycache__`, `.git`). In HTML-Quelltext wird der Rohtext durchsucht
     (`f&uuml;r` findet man nicht mit „für“). Nur der Text von PDF und Office wird gemerkt
     (`~/.cache/openfileman/texte.bin`, Rechte 0600, höchstens 64 MB, nur Dateien aus dem persönlichen Ordner;
     gelöschte und geänderte fallen beim nächsten Laden weg). Ein begonnenes PDF wird trotz Weitertippen fertig gelesen.
     *Oberfläche:* Umschalter „Name | Inhalt“ neben dem Bereich (Strg+I), dazu `inhalt:wort` im Suchtext, auch
     zusammen mit Namen (`plan inhalt:sommerfest`). Bereich „Dieser Ordner“ oder „Persönlicher Ordner“; „Ganzer
     Rechner“ und „+ Netzlaufwerke“ sind ausgegraut, auf einem Netzlaufwerk kommt ein Hinweis. Zweite Zeile je Treffer
     mit Ausschnitt, markierten Fundstellen und „3 Stellen“ (Zeilennummer im Tooltip); Treffer erscheinen laufend
     („12 Treffer · 3.400 von 58.420 Dateien durchsucht …“). Typ, Ort und Geändert filtern die gefundenen Dateien ohne
     neues Lesen. F5 sucht erneut; Änderungen während offener Suche lösen sonst keine neue Suche aus (nur ein ganz neu
     eingelesener Index). Ab 2 Zeichen. Enter im Ordner-Suchfeld sucht immer nach Namen.
     *Gemessen* (58 420 Dateien): erster Treffer nach rund 20 ms, erste Suche 1,7 s, danach 0,45 s; mit Anzeige
     „und“ (34 101 Treffer) 2,1 s. Geprüft mit Testbaum (Umlaute, Latin-1, Wortgruppe, Bereich, Ort, Strg+Enter, hell und
     dunkel), mit echten DOCX/ODT/PDF/XLSX/PPTX und schnellem Tippen im echten Ordner; nicht geprüft: Netzlaufwerk
     (Hinweis), echte Tastendrücke (Strg+I, F5). 6 neue Tests im Kern, Handtest
     `cargo test --release -p dm-core inhalt_platte -- --ignored --nocapture`.
     *Nebenbei behoben:* Ein gewählter Ort der Spalte „Eingrenzen“ wurde über seine Nummer im Index gemerkt und konnte
     nach dem Auffrischen auf einen anderen Ordner zeigen; jetzt über den Pfad.
     *Bekannt (schon seit 4.2):* Dateien direkt im persönlichen Ordner stehen unter „Ort“ einzeln mit ihrem Namen,
     ein Klick darauf findet nichts; besser wäre „~“ (Vorschlag).
     Nicht im Entwurf: Umschalter und zweite Zeile (mit dem Vorschlag abgenommen).
     Damit ist die Zwischenphase 4b vollständig.
   - **Programme ausführen** (Fehlermeldung des Nutzers 2026-12-12: als Programm markierte Datei ließ sich nicht
     starten; **behoben 2026-12-12, Test durch den Nutzer offen**; `launch.rs`). Doppelklick, Enter, „Ausführen“ im
     Vorschaubereich und im Kontextmenü sowie Enter in der Sofortsuche starten ausführbare Programme (ELF, auch
     AppImage) direkt: im Ordner des Programms, unabhängig von openfileman, ohne Rückfrage (wie „Dateien“). Nötig sind
     das Recht zum Ausführen und der passende Dateianfang (auf FAT-Sticks haben alle Dateien das Recht; Bibliotheken
     `.so` zählen nicht). Neu im Kontextmenü „Im Terminal ausführen“ (Programme und Skripte mit `#!`), das Terminal
     bleibt bis Enter offen. Skripte öffnet Enter weiter im Editor. Endet ein Programm in den ersten 5 s mit Fehler,
     kommt ein Hinweis. Nicht auf Netzlaufwerken; `.desktop`-Dateien unverändert. In der Liste heißt der Typ weiter
     „Unbekannt“ (dort nur aus dem Namen bestimmt), im Vorschaubereich „Programm“.
   - **Standardanwendung** (Fehlermeldung des Nutzers 2026-12-12: beim Öffnen, z. B. von HTML, wurde trotz Standard
     nach dem Programm gefragt, ohne Möglichkeit, es zu merken; **behoben 2026-12-12, Test durch den Nutzer offen**;
     `openwith.rs`). Ursache: `gtk::FileLauncher` geht über das Desktop-Portal, und das fragt nach, bis dreimal
     dasselbe Programm gewählt wurde. Geöffnet wird jetzt direkt mit der Standardanwendung des Systems; der Typ kommt
     aus Name und Inhalt. Gibt es keinen Standard, kommt ein eigener Dialog „Öffnen mit“ (Suche, passende und alle
     Anwendungen, „Immer für diesen Typ verwenden“). Derselbe Dialog über „Andere Anwendung, Standard ändern …“ im
     Kontextmenü („Öffnen mit …“) und im Vorschaubereich. Der Standard steht in `~/.config/mimeapps.list` und gilt
     damit auch in anderen Programmen. Für „Unbekannt“ (`application/octet-stream`) lässt sich keiner festlegen.
     Nicht im Entwurf, Gestaltung wie die übrigen Dialoge.
   Nicht gewählt: Abschnitt „Lesezeichen“ in der Seitenleiste. Weiter offen: Abnahme des ergänzten
   Ordnerbaum-Entwurfs. **Name** entschieden (Nutzer, 2026-12-11): **openfileman**.
   - **Umbenennung in openfileman** (umgesetzt 2026-12-11, nach „go“): Programm, Paket und Menüeintrag
     `openfileman` (App-ID `io.github.tomcslk.openfileman`), Fenstertitel und „Über openfileman“, Einstellungen
     und Zwischenspeicher unter dem neuen Namen (alte Einstellungen werden übernommen, der alte Index gelöscht),
     Testpaket `openfileman_0.1.0-1` mit Conflicts/Replaces auf `dateimanager`, Repo `tomCSLK/openfileman`,
     Ordner `~/Claude/Projekte/openfileman`. Ältere Einträge in diesem Plan nennen noch die alten Namen.
5. **Vorschau:** Leertaste wie Quick Look (Bilder, Text/Code, Markdown, PDF, Archive, Office, Video, Musik),
   Vorschaubilder nach freedesktop-Standard (auch in der Symbolansicht und im Vorschaubereich).
   Schritte (Nutzer, 2026-12-12; 5.5 auf Wunsch des Nutzers dazugekommen), jeder einzeln nach „go“:
   - 5.1 **Vorschaubilder** in der Symbolansicht und im Vorschaubereich.
     **Umgesetzt 2026-12-12, Test durch den Nutzer offen.** `dm-core/thumbs.rs` (Ablage, Programme, Sandbox),
     `dm-app/thumbs.rs` (Aufträge, Speicher, Kachel). Ablage `~/.cache/thumbnails` gemeinsam mit „Dateien“ (beide
     erkennen die Bilder des anderen an); Merker für „kein Bild möglich“ in `fail/openfileman`. Erzeugt wird mit den
     im System eingetragenen Programmen (`*.thumbnailer`: Bilder, PDF, Video, Schriften, SVG, EXE, AppImage, E-Books,
     Kamera-Rohdaten …), höchstens 4 zugleich, mit niedrigem Vorrang, höchstens 20 s je Datei und nur für das, was
     zu sehen ist (3000 Fotos: 30 Bilder beim Öffnen, der Rest beim Scrollen). Jedes Programm läuft in `bwrap`: ohne
     Netz, ohne Persönlichen Ordner, die Datei nur lesbar (Namen in der Sandbox wie bei GNOME, sonst sperrt das
     AppArmor-Profil von Evince). Gemessen: Foto rund 30 ms, PDF 80–100 ms, Video 0,5 s; aus der Ablage sofort.
     Von Netzlaufwerken wird nichts erzeugt, Vorhandenes aber gezeigt. Gerade geschriebene Dateien kommen nach 2 s
     dran, Bilder über 128 MB bleiben beim Symbol. Die GNOME-Einstellung zum Abschalten gilt auch hier. Kachel nach
     dem Entwurf: Bildfläche 120 × 84, Ecken 6 px; dazu eine feine Kante, damit weiße PDF-Seiten sichtbar sind
     (nicht im Entwurf). „Details“ und „Liste“ behalten die Symbole (wie im Entwurf). Sehr kleine Bilder
     (z. B. 16 × 16) vergrößert das Systemprogramm, wie in „Dateien“. Abzeichen des Ordnervergleichs auf
     Kacheln jetzt deckend (Entwurf), vorher schien das Foto durch. Paket: hängt jetzt von `bubblewrap` ab.
   - 5.2 **Schnellansicht** (Leertaste): Grundgerüst und Bilder; Pfeiltasten zur nächsten Datei, Enter öffnet,
     Leertaste/Esc schließt, Zoom und Drehen nur in der Ansicht; sonst Symbol und Eigenschaften. Auch auf
     Netzlaufwerken. Im Suchfeld bleibt die Leertaste ein Leerzeichen. Entwurf am 2026-12-12 abgenommen (Leinwand und
     `docs/entwurf/ui/Schnellansicht*.dc.html`: Bild hell/dunkel, Ordner).
     **Umgesetzt 2026-12-12, Test durch den Nutzer offen** (`quicklook.rs`; Eigenschaften gemeinsam mit
     `preview.rs`). Karte über dem Fenster, F11 Vollbild. Pfeile blättern in der Reihenfolge der Liste, die
     Markierung wandert mit; bei mehreren markierten nur durch diese („2 von 3 markierten“). Bilder: eingepasst nie
     über 100 %, Zoom 5–800 % (+, −, Mausrad am Zeiger, Touchpad, Doppelklick, 0 einpassen, 1 Originalgröße),
     Ziehen verschiebt, R/Umschalt+R dreht; Drehung aus der Kamera wird beachtet. Zuerst wird in Fenstergröße
     gelesen, die volle Auflösung (bis 12 000 px je Seite) erst beim Vergrößern; 6000 × 4000 in rund 0,1–0,17 s.
     Ergänzungen zum Entwurf: was keine eigene Ansicht hat, zeigt sein Vorschaubild statt des Symbols; Klick neben
     die Karte schließt; Enter schließt die Ansicht und öffnet; bis 1 s nach dem Tippen in der Liste ist die
     Leertaste ein Leerzeichen im Suchtext. In der Sofortsuche gibt es noch keine Schnellansicht.
     Dabei behoben: Fand der in der Liste getippte Suchtext nichts mehr, gingen weitere Zeichen verloren (jetzt
     geht es im Suchfeld weiter); nach Esc im Umbenennen-Feld lag der Fokus manchmal auf „Öffnen“ in der Vorschau
     (`keep_focus` in `contextmenu.rs`).
     Geprüft mit Schnappschüssen und mit echten Tasten und Mausrad, Ziehen, Klicks über GTKs Broadway-Anzeige
     (je Lauf nur ein Klickziel brauchbar, Broadway verteilt weitere Klicks falsch). Nicht geprüft: Touchpad-Zoom,
     echtes Vollbild, Netzlaufwerke, Maus unter Wayland.
   - **Testpaket 0.2.0-1** (2026-12-12, auf Wunsch des Nutzers): alles bis einschließlich 5.2 und die Befehlsleiste
     mit Strichsymbolen; `cargo deb -p dm-app`, kein Release und kein Tag. Ersetzt 0.1.0-1 und das frühere
     `dateimanager`. **0.2.1-1** (am selben Tag): dazu die Kopfleiste mit Strichsymbolen.
     **0.2.2-1** (am selben Tag): dazu 5.3 (Text, Code, Markdown).
     **0.2.3-1** (am selben Tag): dazu 5.4 und 5.5 (PDF, Archive, Office, Video, Musik).
     **0.2.4-1** (am selben Tag): dazu 6.1 bis 6.4 („Im Ordner anzeigen“, Entpacken, Einstellungen, Standard-Dateimanager).
     **0.3.0-1** (am selben Tag): dazu 6.5 (Programmsymbol, Beschreibung für die Softwareverwaltung, Wechsel auf die neue
     Fassung im laufenden Hintergrundbetrieb).
   - 5.3 **Text, Code, Markdown:** Code farbig mit Zeilennummern (GtkSourceView; zum Bauen `libgtksourceview-5-dev`),
     Markdown formatiert, sehr große Dateien nur der Anfang mit Hinweis.
     **Umgesetzt 2026-12-12, Test durch den Nutzer offen.** `dm-core/plain.rs` (Anfang lesen, Kodierung, Grenzen),
     `dm-core/markdown.rs` (zerlegen mit `pulldown-cmark`, MIT), `dm-app/textpage.rs` (Blatt in der Schnellansicht).
     - Ein Blatt an der Stelle des Bildes: Code farbig mit Zeilennummern in hellem bzw. dunklem Farbschema, einfacher
       Text ohne Nummern und umbrochen, Markdown als Spalte mit Überschriften, Listen, Kästchen, Tabellen, Zitaten,
       Codeblöcken und Verweisen. Ob eine Datei Text ist, entscheidet der Inhalt; Binärdateien zeigen wie bisher
       Symbol und Eigenschaften. UTF-8, UTF-16 mit Kennung, sonst Windows-1252.
     - Tasten: ↑ ↓, Bild auf/ab, Pos1/Ende blättern im Text (nur ← → wechseln die Datei), + − 0 oder Strg+Mausrad
       Schriftgröße, W Umbruch, M formatiert/Quelltext, Strg+A/Strg+C markieren und kopieren. Knöpfe dafür im Fuß.
     - Grenzen: 2 MB (Markdown 512 KB), 50 000 Zeilen, 4 000 Zeichen je Zeile, formatiert höchstens 4 000 Absätze und
       60 Tabellen; ein Streifen unter dem Text sagt, was fehlt.
     - Es wird nichts nachgeladen: Bilder im Markdown erscheinen nur mit ihrem Text, HTML nur mit seinem Text. Ein Klick
       auf einen Verweis öffnet nur `http(s)` im Browser. Tabellentext lässt sich nur im Quelltext markieren.
     - Kein eigenes Entwurfsbild; Rahmen, Fuß und Knöpfe wie im Entwurf „Schnellansicht“, das Blatt ist ergänzt.
     Behoben unterwegs: GtkSourceView stürzt ohne Textpuffer ab (Wechsel von Text zu einer anderen Datei).
     Geprüft: Schnappschüsse hell/dunkel, Blättern durch alle Arten, echte Tasten, Markieren, Mausrad und
     Strg+Mausrad über Broadway; 48-MB-Protokoll in 50 ms, großes Markdown in rund 200 ms. Nicht geprüft:
     Netzlaufwerke, Klick auf Verweise, Kopieren unter Wayland.
   - 5.4 **PDF und Archive:** PDF zum Blättern durch alle Seiten, Archive als Inhaltsliste ohne Entpacken.
     **Umgesetzt 2026-12-12, Test durch den Nutzer offen.** `dm-core/pdf.rs`, `dm-core/contents.rs`,
     `dm-core/sandbox.rs` (aus `thumbs.rs` herausgezogen), `dm-app/pdfpage.rs`, `dm-app/archivepage.rs`.
     - PDF: alle Seiten untereinander, gezeichnet mit `pdftoppm` in der Sandbox (Poppler ist GPL, deshalb als
       Programm und nicht als Bibliothek), nur die sichtbaren Seiten und ihre Nachbarn. Im Fuß „Seite 3 von 12“, − / + ,
       Prozent (Klick: Originalgröße), „Seitenbreite“ (Standard) und „Ganze Seite“. Tasten: ↑ ↓, Bild auf/ab,
       Pos1/Ende, + −, 0 Seitenbreite, 1 Originalgröße, G ganze Seite (dann blättert Bild auf/ab seitenweise),
       Strg+Mausrad. Mit Kennwort geschützt: Symbol und Hinweis. Höchstens 3 000 Seiten. Text markieren geht nicht.
     - Archive: Ordnerbaum mit Datum und Größe, Klick klappt auf und zu, + / − bzw. Knöpfe für alle Ordner; bis 200
       Einträge gleich alles offen. ZIP, TAR (auch gz, xz, bz2, zst) und `.deb` selbst gelesen, alles andere (7z, RAR,
       ISO …) über das Programm `7z` in der Sandbox; fehlt es, steht das unter dem Namen. Höchstens 20 000 Einträge
       und 5 s, dann ein Hinweis. Bei verschlüsselten Archiven mit lesbarer Liste steht der Hinweis darunter.
     Behoben unterwegs: TAR im alten Format ohne Kennung (so baut `cargo deb`), Zeitzone bei 7z.
   - 5.5 **Office, Video, Musik:** Word, Excel, PowerPoint als reiner Text (`extract.rs`), Video und Musik mit
     Abspielknopf.
     **Umgesetzt 2026-12-12, Test durch den Nutzer offen.** `dm-core/office.rs`, `textpage.rs`, `quicklook.rs`.
     - Office: DOCX, PPTX („Folie n“), ODT, ODP und EPUB als Text mit Überschriften, Listen und Tabellen; XLSX und ODS als
       ausgerichtete Spalten (bis 2 000 Zeilen, 60 Spalten, 40 Zeichen je Zelle). Kein Layout, keine Bilder; unter dem
       Namen steht „nur der Text“. Alte Formate (DOC, XLS, PPT) zeigen weiter Symbol bzw. Vorschaubild.
     - Video und Musik: Abspielknopf auf Standbild bzw. Symbol, Taste P spielt und hält an, Umschalt+← → springt 10 s.
       Abspielleiste mit Lautstärke unter der Bühne. Geladen wird erst beim Abspielen, beim Blättern und Schließen ist
       Schluss. GStreamer ist im Paket empfohlen, nicht Pflicht; was nicht geht, meldet ein kurzer Hinweis.
     Anders als PDF, 7z und die Vorschaubilder läuft GStreamer im Programm selbst und nicht in der Sandbox, deshalb nur
     auf Knopfdruck.
     Geprüft (5.4 und 5.5, künstliche Dateien): Schnappschüsse hell/dunkel, Blättern durch alle Arten, echte Tasten, Klicks,
     Mausrad und Strg+Mausrad über Broadway; Zeiten 30–210 ms. ODS, ODP und EPUB nur in den Kern-Tests. Kein eigenes
     Entwurfsbild, Rahmen und Knöpfe wie im Entwurf. Nicht geprüft: Netzlaufwerke, RAR und ISO, hörbarer Ton, sehr große
     PDFs, Maus unter Wayland.
     Prüfhilfe: Der Schnappschuss wiederholt sich, wenn das Fenster gerade neu zeichnet (vorher fehlte das Bild manchmal).
6. **Einbindung und Paket:** als Standard-Dateimanager eintragen (`inode/directory`), D-Bus
   `org.freedesktop.FileManager1` („Im Ordner anzeigen“ aus Browsern), Einstellungen, `.deb`.
   Schritte (Nutzer, 2026-12-12; Entpacken auf Vorschlag dazugekommen), jeder einzeln nach „go“:
   - 6.1 **„Im Ordner anzeigen“** und Betrieb im Hintergrund ab der Anmeldung (zunächst aus).
     **Umgesetzt 2026-12-12, Test durch den Nutzer offen** (Schalter seit 6.4). `service.rs`, `show_places` in
     `window.rs`. Der Dienst kennt `ShowItems` (Ordner öffnen, Dateien markieren), `ShowFolders` und `ShowItemProperties`
     (eigenes Fenster). Ist ein einzelner Ordner schon offen, wird dieser Tab benutzt; mehrere Ordner kommen als Tabs in ein
     neues Fenster, höchstens 10. Filter werden dabei aufgehoben, versteckte Dateien nur in diesem Bereich eingeblendet.
     - Den Namen hält immer nur ein Programm, und Zorins Desktop startet „Dateien“ rund 3 s nach dem Autostart selbst.
       openfileman meldet ihn deshalb an, bevor GTK geladen ist (gut 50 ms nach dem Start). Fällt es aus, übernimmt
       „Dateien“. Die Dienst-Datei von „Dateien“ bleibt unberührt.
     - Einstellung `hintergrund` in `einstellungen.ini` (Vorgabe aus): legt `~/.config/autostart/<App-ID>.desktop` an bzw.
       entfernt sie (nur den eigenen Eintrag). Strg+Q schließt dann nur die Fenster. Der Suchindex lädt 30 s nach der
       Anmeldung. Speicher: 50 MB ohne Fenster, rund 170 MB mit geladenem Suchindex.
     Behoben unterwegs: Geschlossene Fenster blieben bis zum Programmende im Speicher (`window::watch`).
     Grenzen: je geöffnetem Fenster bleiben etwa 0,3 MB zurück (1,4 MB bei 20 000 Dateien).
     Geprüft in einer getrennten Sitzung (eigener D-Bus, Broadway) neben dem echten „Dateien“. Nicht geprüft: echte
     Anmeldung, Aufruf aus Browser und Desktop-Symbolen, ob das Fenster unter Wayland nach vorn kommt.
   - 6.2 **Entpacken** wie im Windows-Explorer, direkt im Programm (Nutzer, 2026-12-12): Archiv markieren und „Entpacken“
     wählen; „Hier entpacken“ und „Entpacken nach …“, mit Fortschritt und Konfliktfrage wie beim Kopieren.
     **Umgesetzt 2026-12-12, Test durch den Nutzer offen.** Kern `unpack.rs`, Oberfläche in `fileops.rs`. Knopf
     „Entpacken“ in der Befehlsleiste (nur bei markierten Archiven, Ergänzung zum Entwurf) und zwei Einträge im
     Kontextmenü, auch für mehrere Archive. Ein einzelner Eintrag im Archiv kommt direkt ins Ziel, mehrere in einen Ordner
     mit dem Namen des Archivs; gibt es ihn schon, wird zusammengeführt und je Datei gefragt. Rückgängig legt Entpacktes in
     den Papierkorb.
     - ZIP und TAR (gzip, xz, bzip2, zstd) und einzeln gepackte Dateien liest das Programm selbst, 7z, RAR, CAB, ISO und
       Verschlüsseltes `7z` in der Sandbox. Das Kennwort geht über die Eingabe an `7z` und wird nicht gespeichert.
     - Entpackt wird in einen versteckten Arbeitsordner im Ziel; bei Fehler, Abbruch oder falschem Kennwort bleibt nichts
       liegen. Pfade mit „..“, Schreiben durch Verknüpfungen, setuid und Gerätedateien werden abgewehrt.
     Grenzen: RAR braucht zusätzlich das Paket `7zip-rar`; mehrteilige Archive gehen nicht; bei `7z` wirkt Pause erst beim
     nächsten Archiv; nur lokale Ordner. Ein Doppelklick öffnet Archive weiter mit der Standardanwendung.
     Geprüft: Tests im Kern (auch bösartige, beschädigte, abgebrochene, verschlüsselte Archive), Oberfläche per
     Schnappschuss. Nicht geprüft: RAR, ISO, Netzlaufwerke, der Ordner-Dialog von „Entpacken nach …“ von Hand.
   - 6.3 **Einstellungen:** zuerst ein Entwurfsbild zur Abnahme, dann der Dialog hinter dem Knopf in der Seitenleiste
     (Startordner, Standardansicht, versteckte Dateien, Einfach-/Doppelklick, Vorschaubilder, Suchindex).
     Entwurf am 2026-12-12 auf die Leinwand gelegt (drei Seiten: Allgemein, Ansicht, Suche; 6.4 steckt in „Allgemein“),
     abgenommen am selben Tag.
     **Umgesetzt 2026-12-12, Test durch den Nutzer offen.** Dialog in `prefs.rs`, Werte in `settings.rs`; Knopf unten in der
     Seitenleiste, Strg+Komma und Hauptmenü. Alles gilt sofort.
     - Neue Fenster: „Neue Fenster öffnen mit“ gilt auch für Strg+N (öffnete bisher den Ordner des Fensters). Gibt es den
       gemerkten Ordner auf diesem Rechner nicht mehr, kommt der persönliche.
     - Einfachklick ist selbst gebaut, weil GTKs eigene Fassung schon beim Darüberfahren markiert. Er gilt auch für die Treffer
       der Sofortsuche; ein gewohnter Doppelklick öffnet trotzdem nur einmal.
     - Vorschaubilder „überall“ nutzt die Dateisicht von gvfs; „nie“ zeigt auch vorhandene nicht.
     - Index aus gibt Speicher (rund 90 MB), Überwachungen und die Dateien in `~/.cache/openfileman` frei; die Sofortsuche
       sagt es und bietet „Einschalten“ an.
     Behoben unterwegs: Beim Wechsel von hell auf dunkel blieben die Dateisymbole der Liste im alten Farbschema.
     Geprüft in einer getrennten Sitzung mit echten Klicks, Netzlaufwerk über einen lokalen WebDAV-Testserver. Nicht geprüft:
     der Ordner-Dialog für „Eigener Ordner …“ von Hand, SMB und SFTP.
   - 6.4 **Standard-Dateimanager:** Schalter in den Einstellungen (Ordner, USB, Papierkorb, Super+E), dazu der Betrieb im
     Hintergrund; jederzeit zurückstellbar. „Dateien“ bleibt installiert (Zorins Desktop-Symbole brauchen es).
     **Umgesetzt 2026-12-12, Test durch den Nutzer offen.** `service.rs` (`manager`, `set_manager`, `set_background`). Trägt die
     Standardanwendung für `inode/directory` in `~/.config/mimeapps.list` ein und merkt sich die vorige (`standard_vorher`);
     „Zurück“ setzt diese wieder ein und schaltet den Hintergrundbetrieb ab. Der Menüeintrag nennt jetzt
     `MimeType=inode/directory`, damit ist openfileman wählbar, aber durch die Installation allein nicht Standard. Wird es
     entfernt, gilt von selbst wieder „Dateien“.
     Geprüft in einer getrennten Sitzung: Umstellen und zurück, Ordner und Papierkorb von außen öffnen, Dienst und Autostart.
     Nicht geprüft: Super+E, USB-Stick und Anmeldung auf dem echten Desktop.
   - 6.5 **Paket:** eigenes Programmsymbol, Beschreibung für die Softwareverwaltung, Installieren, Aktualisieren und
     Entfernen prüfen.
     **Umgesetzt 2026-12-12.** Vier Symbolentwürfe auf der Leinwand (SVG in `docs/entwurf/symbol/`), der Nutzer hat
     **B „Ordner mit Lupe“** gewählt (seit 7.3a ersetzt durch E „Ordner mit o“). Eingebaut als `packaging/linux/icons/hicolor/` (farbig und einfarbig), im
     Menüeintrag, im Autostart (vorhandene Einträge bekommen das neue Symbol beim nächsten Start) und im Dialog „Info“.
     **Neue Vorschläge 2026-12-13** (Nutzer: wirkt klein, Ordner mit „o“ gewünscht): Tafel `ProgrammsymbolO`, SVG `e-` bis `i-`,
     entschieden (Nutzer, 2026-12-13): **E „Ordner mit o“**, Einbau siehe 7.3a. Das heutige füllt in der Leiste 26 × 25 von 32 Pixeln, die neuen etwa 29 × 27.
     Beschreibung für die Softwareverwaltung: `packaging/linux/…metainfo.xml` (AppStream, englisch und deutsch); bei
     neuer Version oben einen Eintrag unter `releases` anlegen, ein Test achtet darauf.
     Geprüft im Ubuntu-24.04-Container (Basis von Zorin 18): Installieren, Aktualisieren, erneut Einspielen, Entfernen.
     Gefunden und behoben: im Hintergrundbetrieb lief nach einer Aktualisierung bis zur Abmeldung die alte Fassung
     weiter. Der Dienst beobachtet (ab 0.3.0) jetzt seine Programmdatei und startet sich neu, sobald kein Fenster offen ist und
     nichts übertragen wird (frühestens nach 10 s); nach dem Entfernen endet er. Danach ist „Dateien“ wieder Standard,
     der Autostart-Eintrag bleibt liegen, wirkt aber nicht (TryExec), ebenso Einstellungen und Zwischenspeicher im
     persönlichen Ordner. Testpaket 0.3.0. Beim Umstieg von 0.2.4 oder älter einmal abmelden.
     Mit 0.4.0 nachgeholt: Bildschirmfotos in der Beschreibung, Debian-Changelog, Handbuchseite. Nicht geprüft: Anzeige in
     Zorins „Software“.

7. **Feinschliff** (Schritte vorgeschlagen 2026-12-12; alle Schritte freigegeben am selben Tag):
   - 7.1 **Papierkorb:** Wiederherstellen und „Papierkorb leeren“ (mit Rückfrage), dazu Ursprungsort und Löschdatum als
     Spalten. Bisher geht nur Rückgängig direkt nach dem Löschen und endgültiges Löschen einzelner Einträge. Zuerst ein
     Entwurfsbild. **Entwurf 2026-12-12** auf der Leinwand (drei Bilder, „Papierkorb 7.1“), **abgenommen** am selben Tag: Die Befehlsleiste
     zeigt im Papierkorb Wiederherstellen, Endgültig löschen und Papierkorb leeren statt der Befehle, die dort nicht gehen;
     Wiederherstellen legt fehlende Ordner wieder an und fragt bei gleichem Namen wie beim Kopieren.
     **Umgesetzt 2026-12-12, geprüft 2026-12-13** (hell und dunkel, echte Tasten und Klicks, beide Kontextmenüs, geteilte
     Ansicht); offen der Papierkorb auf einem USB-Stick und der Test durch den Nutzer. Ist der Bereich schmal, weicht die Spalte
     „Ursprungsort“ (er steht dann im Hinweis beim Überfahren). Kern `trash.rs`: `Job::Restore`, `Job::EmptyTrash`, `Undo::Restore`, Belegung; neue Tests. Oberfläche: Spalten
     „Ursprungsort“ und „Gelöscht“ (eigene Sortierung, wird nicht als Einstellung gemerkt), Befehlsleiste, Kontextmenüs,
     Vorschau, Rückfrage. Behoben: „Löschen“ im Papierkorb ließ die Angabe in `Trash/info` liegen.
     **Prüfen nur abgeriegelt** (bwrap, echter Papierkorb ausgeblendet): `EmptyTrash` leert sonst den echten.
   - 7.2 **Sofortsuche:** Dateien direkt im persönlichen Ordner unter „Ort“ als „~“ zusammenfassen (Fehler seit 4.2),
     Schnellansicht mit der Leertaste auch für Treffer.
     **Umgesetzt 2026-12-12, Test durch den Nutzer offen.** `Index::place`: Dateien direkt im persönlichen Ordner
     zählen zu „~“, Dateien direkt unter `/` zu „/“. Der Filter vergleicht jetzt denselben Ort, den die Spalte zählt; vorher
     fehlte beim Anklicken auch der Ordner selbst (Suche „bilder“, Ort „~/Bilder“). Test `orte_gehen_auf`.
     Schnellansicht: Beim Tippen bleibt die Leertaste ein Leerzeichen; nach ↑/↓ oder einem Klick auf einen Treffer öffnet
     sie ihn. Blättern läuft durch die Trefferliste, Enter öffnet, danach geht es im Suchfeld weiter. Kommen währenddessen
     neue Treffer dazu, bleibt der gezeigte stehen. Geht auch in der Inhaltssuche. Geprüft mit Schnappschüssen und echten
     Tasten (Broadway), Suchzeiten unverändert. Prüfhilfe: Schritt `@schnell` in `DM_SUCHFOLGE`.
     Nicht im Entwurf: Hinweis „Leertaste Schnellansicht“ in der Fußzeile der Suche.
   - 7.3 **Fehlende Dateibefehle:** Verknüpfung erstellen, Duplizieren, „Neu“ aus dem Ordner „Vorlagen“, Wiederholen
     (Strg+Umschalt+Z), beim Ablegen mit Alt fragen (Kopieren, Verschieben, Verknüpfen).
     **Umgesetzt 2026-12-13, Test durch den Nutzer offen.**
     **Duplizieren** (Strg+D): Kopie im selben Ordner als „Name (2)“. **Verknüpfung erstellen** (Strg+M): „Verknüpfung mit
     NAME“, voller Pfad als Ziel, nur lokal; beides auch im Kontextmenü. **Vorlagen:** `templates.rs` liest den Ordner „Vorlagen“
     (Unterordner als Untermenü, höchstens 100), im Knopf „Neu“ und im Menü des Ordners; dazu „Ordner „Vorlagen“ öffnen“.
     **Wiederholen** (Strg+Umschalt+Z, auch Strg+Y): `Job::Undo` liefert in `Report::undo` das Gegenstück; `fileops.rs` führt zwei
     Listen, jeder neue Auftrag leert die zum Wiederholen. Der Hinweis nach „Rückgängig“ hat den Knopf „Wiederholen“.
     **Alt beim Ablegen:** kleines Menü an der Ablegestelle (`dnd.rs`, `How`, GDK-Aktion `ASK`).
     Behoben: Pfeiltasten und Tab führten aus den Kontextmenüs hinaus; ältere Hinweise mit „Rückgängig“ stauten sich und ihr
     Knopf traf den falschen Schritt; abgebrochenes Zurückverschieben galt als erledigt. Geprüft mit echten Tasten in der
     Abriegelung und neuen Tests. **Nicht geprüft:** Ziehen mit der Maus und Alt unter GNOME (Broadway kann kein Ziehen), das Menü
     selbst über `DM_ABLEGEN="…,fragen"`.
     Nicht im Entwurf: die zwei Zeilen im Kontextmenü, „Neu aus Vorlage …“, der Abschnitt „Aus Vorlage“ in „Neu“, das Frage-Menü.
   - 7.3a **Symbol und Sandbox unter Ubuntu.** **Umgesetzt 2026-12-13, Test durch den Nutzer offen.**
     *Symbol E „Ordner mit o“* (`docs/entwurf/symbol/e-ordner-o*.svg`) liegt in `packaging/linux/icons/hicolor/` und ersetzt den
     Ordner mit Lupe; geprüft in 32, 48 und 128 px, im Dialog „Info“, hell und dunkel. Leiste und App-Menü zeigen es erst nach
     dem Einspielen des nächsten Pakets.
     *AppArmor:* Das Paket bringt `/etc/apparmor.d/openfileman` mit (`packaging/linux/apparmor/`, nach dem Muster von Ubuntus
     Profil für Nautilus; erlaubt nur `userns`, schränkt nichts ein), `packaging/linux/debian/postinst` lädt es, `prerm` entlädt
     es; ohne AppArmor passiert nichts. Geprüft: `bwrap` als Kindprozess behält die Erlaubnis. Gilt nur für
     `/usr/bin/openfileman`, nicht für einen Start aus `target/`.
     *Meldung:* `sandbox::blocked()` fragt nach einem Fehlschlag mit einem Probelauf (`true` in der Sandbox), ob das System sie
     verbietet; „geht“ bleibt gemerkt, „gesperrt“ nur 30 s. Gemeldet wird es in der Schnellansicht (unter dem Namen), beim
     Entpacken, in der Zählzeile der Inhaltssuche und in den Einstellungen unter „Vorschaubilder“ (Zeile nur, wenn es zutrifft).
     Fehlversuche deswegen kommen nicht mehr unter `thumbnails/fail`.
     *Inhaltssuche:* `pdftotext` läuft in der Sandbox, je PDF rund 6 ms mehr (30 kleine PDF: 510 → 700 ms, nur beim ersten Mal,
     der Text wird gemerkt).
     *Prüfung bei GitHub:* eigener Lauf „package, sandbox on stock Ubuntu“ in `ci.yml` auf Ubuntu 24.04 mit der Sperre wie ab
     Werk: Paket bauen, einspielen, `dev/sandbox-pruefen.sh` mit dem eingespielten Programm (Vorschaubild, PDF, 7z ansehen und
     entpacken, Text im PDF) und mit einer Kopie ohne Profil (richtige Meldung überall), danach entfernen (Profil entladen).
     **Alles bestanden (2026-12-13).** Neuere Ubuntu-Versionen und Debian bleiben ungeprüft; unter AppArmor 3 (Debian 12, nicht
     unterstützt) ließe sich das Profil nicht laden.
   - 7.4 **Ordnervergleich:** Unterordner mitvergleichen, bei „anders“ fragen, welche Seite gilt.
     **Umgesetzt 2026-12-13, Test durch den Nutzer offen** (Kern `compare.rs` `inside`, Auftrag `Job::CopyEach` in `transfer.rs`,
     Oberfläche `compare.rs`).
     *Unterordner:* Schalter im neuen Menü „Genauer“ der Vergleichsleiste, anfangs aus. Ordner auf beiden Seiten werden im
     Hintergrund durch alle Ebenen verglichen (Verknüpfungen auf Ordner nicht, sie könnten im Kreis führen) und bekommen ein
     Abzeichen: „gleich“, „4 darin“ (Tooltip: wie viele wovon) oder „unklar“ (nicht alles lesbar). Die Zähler zählen mit; ein nur
     einseitig vorhandener Ordner zählt als ein Unterschied. „N Unterschiede kopieren“ bringt genau diese Einträge an ihren Platz,
     der Ordner wird nicht als Ganzes kopiert. Solange verglichen wird, ist der Knopf gesperrt. Neu verglichen wird nach eigenen
     Dateioperationen und mit F5; Änderungen anderer Programme tief in einem Ordner merkt die Ansicht nicht von selbst.
     *„anders“:* Gibt es Dateien mit gleicher Zeit, aber anderer Größe oder anderem Inhalt, fragt der Knopf („…“ bzw. „2 Dateien
     klären …“) mit dem Dialog „Welche Seite gilt?“: je Datei und für alle „Auslassen“ (Vorgabe), „Links gilt“, „Rechts gilt“; das
     geht in beide Richtungen zugleich. Datei gegen Ordner wird weiter nie angefasst. Ersetztes lässt sich nicht zurückholen,
     das steht im Dialog.
     *Behoben:* Mit „Nach Inhalt“ blieb eine Datei nach dem Kopieren „anders“, weil Kopien Größe und Zeit behalten und das alte
     Ergebnis gemerkt war.
     Geprüft: neue Tests im Kern (`unterordner`, `jeder_eintrag_mit_eigenem_ziel`), Abläufe in beide Richtungen mit künstlichen
     Ordnern, hell und dunkel, alle drei Ansichten; 2000 Ordner mit 50 000 Dateien je Seite in 0,4 s, nach Inhalt 2,1 s.
     Nicht geprüft: Netzlaufwerke, schmale Fenster mit allen Zählern.
     **Nicht im Entwurf:** das Menü „Genauer“ (dort steckt jetzt auch „Nach Inhalt“, das bisher die Zähler verdrängte), die
     Abzeichen „darin“ und „unklar“, der Dialog.
     Prüfhilfen: `DM_UNTERORDNER=1` (`offen` klappt das Menü auf), `DM_SEITE=links|rechts`.
     **Nachtrag 2026-12-13 (Rückmeldung des Nutzers):** Vergleich mit dem NAS getestet, Tempo in Ordnung. Strg+F3 wirkte
     unter Wayland nur wie F3 (bei den F-Tasten gilt Strg dort als verbraucht, für GTK passten beide Kürzel); das Fenster
     unterscheidet die beiden jetzt selbst. Umschalt+F5 war nicht betroffen. Unter Broadway tritt der Fehler nicht
     auf: Kürzel deshalb in einer getrennten GNOME-Sitzung ohne Bildschirm prüfen (`CLAUDE.md`).
   - 7.5 **Bedienbarkeit:** Namen für Vorleseprogramme an allen Knöpfen ohne Text, hoher Kontrast, große Schrift,
     reduzierte Animationen. Dazu die Mindestbreite: Das Fenster lässt sich nicht schmaler als rund 1140 px ziehen (aufgefallen
     bei 7.2, schon vorher so), auf einem Bildschirm mit 1920 px passt es also nicht auf die halbe Breite.
     **Umgesetzt 2026-12-13, Test durch den Nutzer offen** (`access.rs`, `kontrast.css`).
     *Vorleseprogramme:* Die Knöpfe hatten schon Namen (jetzt ohne das Kürzel darin). Ergänzt: Zeilen der Seitenleiste (mit freiem
     Platz bzw. „erreichbar“/„nicht erreichbar“, den Punkt sieht man sonst nur an der Farbe), Dateiliste, Treffer, Suchfeld,
     Belegung, Seiten der Einstellungen. Hinweise am unteren Rand werden angesagt (libadwaita 1.5 tut das nicht selbst), vom Fenster
     aus: von einem noch nicht gelesenen Teil schickt GTK nichts.
     Nur wenn AT-SPI läuft: sonst stürzt GTK 4.14 beim Ansagen ab (mit `dev/sandbox-pruefen.sh` aufgefallen, behoben).
     *Hoher Kontrast:* eigene Regeln nur bei eingeschaltetem Systemschalter: gedämpfte Texte voll, Linien, Auswahl und Schalter mit Rahmen.
     *Große Schrift:* alle Schriftgrößen in pt statt px (bei normaler Schrift gleich groß), Spalten und Dialog wachsen mit.
     *Animationen:* nichts zu tun, alle laufen über GTK und folgen dem Systemschalter.
     *Schmale Fenster:* Mindestbreite 680 statt rund 1140 px (Schwellen wachsen mit der Schrift). Bis 1040 px ohne Vorschau, Tastenhinweise
     und Hinweis in der Pfadleiste, Suchbereich der Sofortsuche in eigener Zeile; bis 920 px Befehle nur als Symbole. Wird es für den Namen
     eng, weichen Typ, Größe, Datum in dieser Reihenfolge. Die Vergleichsleiste wird zweizeilig, sobald nicht alles in eine Zeile passt.
     **Nicht im Entwurf** (der zeigt nur breite Fenster): alles unter „Schmale Fenster“ und der hohe Kontrast.
     Geprüft in einer getrennten GNOME-Sitzung: 680, 960, 1400 px, Schrift 1,5-fach, Kontrast hell und dunkel, Super+Links und zurück,
     Namen und Ansagen über AT-SPI. Nicht geprüft: Orca selbst (startet in der Sitzung ohne Bildschirm nicht), Braille.
     Prüfhilfe: `DM_MASSE=1` schreibt, was die Mindestbreite bestimmt, und „ZU BREIT“, wenn etwas nicht passt.
   - 7.6 **Prüfrunde:** Prüfliste für den Nutzer mit allem, was hier nicht prüfbar war (Super+E, USB-Stick, Anmeldung,
     SMB/SFTP, RAR, Touchpad, Ziehen mit der Maus); Befunde beheben, dazu Tempo und Speicher im Dauerbetrieb messen.
     **Prüfliste erstellt 2026-12-13** (50 Punkte in 10 Abschnitten): `~/Dokumente/openfileman-Pruefliste-0.3.3.docx` und `.pdf`,
     Rückmeldung des Nutzers fast vollständig, der Rest steht noch aus.
     **Speicher im Dauerbetrieb, behoben 2026-12-13** (`service::limit_memory`, noch in keinem Testpaket): Beim Nutzer 290 bis 440 MB
     mit offenem Fenster. Ursache: Jede Änderung in einem überwachten Ordner schreibt den Suchindex neu (rund 90 MB, höchstens
     alle 10 s), und glibc behielt die freigegebenen Blöcke. Jetzt gehen Blöcke ab 1 MB sofort ans System zurück. Gemessen in
     einer getrennten Sitzung, 9 Runden Blättern, Tabs, Vergleich, Suche: vorher 327 bis 546 MB, jetzt gleichbleibend 274 MB
     (davon rund 100 MB Programm und Grafiktreiber); nur Suchindex und Änderungen: vorher bis 396, jetzt 231 MB.
     *Rechenzeit:* beim Nutzer 35 bis 45 % eines Kerns, aber nur während der Bedienung. In Ruhe 0 %; bei Maus, Mausrad und
     Pfeiltasten etwa wie „Dateien“ oder darunter (Mausrad 32 gegen 81 %, Pfeiltasten 59 gegen 75 %). Nichts geändert.
     Offen: mehrere Tage beim Nutzer (Punkt 50 der Prüfliste).
   - 7.7 **Wünsche aus der Prüfrunde** (Nutzer, 2026-12-13; „go“ für a und b am selben Tag, ohne Entwurfsbild vorab):
     - 7.7a **Eigener Dialog „Ordner wählen“**, umgesetzt (`folderpick.rs`), Test durch den Nutzer offen. Ersetzt das GNOME-Fenster
       (`gtk::FileDialog`) bei „Entpacken nach …“ und „Neue Fenster öffnen mit“. Links Orte und Laufwerke, rechts Pfadleiste und
       Unterordner, unten das Ziel: der markierte Ordner, ohne Markierung der geöffnete. „Neuer Ordner“ oben rechts. Ohne
       Schreibrecht bleibt „Entpacken“ gesperrt, mit Grund; Netzorte nur beim Startordner (Entpacken geht nur lokal).
       Tasten: ↑↓, Tippen springt zum Namen, Enter hinein, Rücktaste/Alt+Hoch hinauf, Strg+Enter nimmt das Ziel, Strg+L Pfad,
       Strg+H Verstecktes, Strg+Umschalt+N, F5, Esc. Geprüft mit echten Tasten unter Wayland, 680 px, Schrift 150 %, hell, dunkel,
       hoher Kontrast, Namen für Vorleseprogramme. **Nicht im Entwurf.**
     - 7.7b **Laufwerksbezeichnung ändern**, umgesetzt (`drives.rs`, Regeln in `dm-core/label.rs`), Test durch den Nutzer offen.
       „Umbenennen …“ im Kontextmenü der Seitenleiste, nur Wechseldatenträger, über UDisks2 (kein Passwort). Ablauf: ansehen,
       fragen, aushängen, `SetLabel`, wieder einhängen; offene Bereiche kehren in ihren Ordner zurück, auch wenn es scheitert.
       Regeln stehen unter dem Feld: FAT 11 Zeichen ohne Umlaute und in Großbuchstaben, exFAT 11, NTFS 32, ext4 16 Bytes. Leer
       entfernt die Bezeichnung. Belegt: GNOME fragt nach, beim Abbrechen bleibt alles. exFAT braucht `exfatprogs`; das Paket
       installiert es fest mit (Nutzer, 2026-12-13). Fehlt ein Werkzeug trotzdem, nennt ein Dialog den Befehl. Verschlüsselte Sticks (LUKS) gehen noch nicht.
       Geprüft am echten UDisks2, nur mit Abbildern (FAT32, ext4, NTFS; exFAT nur die Meldung). **Nicht im Entwurf.**
     - Paketliste ergänzt (Nutzer, 2026-12-13): empfohlen jetzt auch `7zip-rar`, HEIC/AVIF, WebP, SVG, UDisks2, `dosfstools`,
       `ntfs-3g`. Beim Nutzer fehlten nur `exfatprogs` und `7zip-rar`. **RAR entpacken ist weiter ungeprüft** (kein Testarchiv).
     - 7.7c **Wechseldatenträger formatieren**, „go“ 2026-12-14, umgesetzt am selben Tag (`formatdrive.rs`, `drives.rs`, Entscheidungen in
       `dm-core/disks.rs`), als Testpaket vom Nutzer angenommen. **Nicht im Entwurf.** Erschienen als v0.5.2.
       *Bedienung:* „Formatieren …“ (rot) im Kontextmenü der Seitenleiste, nur Wechseldatenträger. Dialog mit Laufwerk, Größe, belegtem Platz,
       Dateisystem (FAT32, exFAT, NTFS, ext4; vorbelegt das bisherige, sonst FAT32 bis 32 GB, darüber exFAT) und Bezeichnung (Regeln wie 7.7b).
       Danach eine zweite Frage mit Name, Größe und dem, was verloren geht; vorbelegt ist „Abbrechen“. Während es läuft, steht „nicht abziehen“ da,
       „Im Hintergrund“ schließt nur den Dialog; Beenden fragt nach. Nur Schnellformatierung, der Dialog sagt, dass alte Daten nicht überschrieben werden.
       *Ganzer Datenträger:* Schalter, wenn es mehrere Partitionen oder ungenutzten Platz gibt; die Frage nennt alle Teile. Neu angelegt wird eine
       Partitionstabelle (MBR, ab 2 TiB GPT) mit einer Partition. Bei aufgespielten ISO-Abbildern und leeren Sticks geht nur das.
       *Dazugekommen:* Leere oder unlesbare Sticks stehen jetzt als „nicht lesbar“ in der Seitenleiste (vorher unsichtbar), Klick öffnet den Dialog.
       Sonst wäre ein Stick nach einem gescheiterten Formatieren verschwunden.
       *Sicherungen:* nie feste Platten, CD-Laufwerke, Schreibgeschütztes oder etwas, das außerhalb von `/media`, `/run/media`, `/mnt` eingehängt ist
       (laufendes System auf USB). Vor dem Aushängen und unmittelbar vor dem Formatieren muss noch derselbe Datenträger stecken (Zeit des Einsteckens,
       Größe, UUID, alle Partitionen), sonst bricht es ab. Scheitert es vorher, kommt das Laufwerk zurück und die Bereiche in ihren Ordner.
       Verschlüsselte Sticks (LUKS) werden gesperrt und überschrieben; verschlüsselt anlegen geht nicht.
       *Geprüft* an einem nachgebildeten UDisks2 (eigener Systembus, eigener Namensraum, `mkfs` auf Abbilddateien, echtes gvfs), mit echter Maus und Tasten:
       alle vier Dateisysteme, ganzer Datenträger, leer, ISO, LUKS, Stickwechsel an zwei Stellen, belegtes Laufwerk, fehlendes Paket,
       fehlende Rechte, Fehler in `mkfs` und Tabelle, Schreibschutz, Beenden; 680 px, Schrift 150 %, dunkel, hoher Kontrast, Englisch.
       Am echten UDisks2 nur gesehen: Eingehängtes lehnt er ab, ohne etwas zu ändern. **Von Claude nicht geprüft: echter Stick, „Trotzdem aushängen“.**
     Beim Prüfen gefunden: GNOME Shell 46 stürzt in der Testsitzung ab, wenn ein Programm mit offenem Menü hart beendet wird (auch
     mit 0.3.2). Strg+Q und Alt+F4 lösen es nicht aus, das offene Menü nimmt sie nicht an. Die Prüfhilfe schließt Menüs jetzt vorher.
   Nicht enthalten, nur auf Wunsch: mehrteilige Archive, Lesezeichen in der Seitenleiste (2026-12-11 nicht gewählt).

   - 7.8 **Fortschrittsfenster beim Kopieren** (Wunsch des Nutzers 2026-12-13, **vor Phase 8**). **Entwurf 2026-12-13** auf der Leinwand
     (`Fortschritt`, `FortschrittZustaende`, `Fortschrittsfenster`), **abgenommen** am selben Tag, **umgesetzt 2026-12-13**,
     Test durch den Nutzer offen:
     - Eigenes kleines Fenster, nicht sperrend, ein Fenster für alle Aufträge. Es öffnet sich bei Kopieren, Verschieben, Entpacken und
       Komprimieren nach 1 s und schließt sich am Ende selbst; nur mit Fehlern bleibt es offen und nennt sie.
     - Diagramm wie bei Windows: waagerecht der Anteil der Übertragung, senkrecht die Geschwindigkeit, Linie für das aktuelle Tempo; dazu Ziel, Quelle,
       Datei, Restzeit, Verbleibendes. „Weniger Details“ zeigt nur den Balken und wird gemerkt. Dafür den Verlauf je Auftrag ganz merken (bisher 3 s).
     - „Im Hintergrund“, × und Esc schließen nur das Fenster, „Abbrechen“ beendet den Auftrag. Der Knopf „Übertragungen“ und seine Karte
       bleiben und zeigen dasselbe. Konfliktfragen erscheinen im Fenster, wenn es offen ist, sonst in der Karte wie bisher.
     - Kein Knopf ist vorbelegt, damit Enter beim Aufgehen nichts auslöst. Wo das Fenster aufgeht, bestimmt unter Wayland GNOME (über dem
       Hauptfenster); es bleibt darüber und lässt sich verschieben.
     - Schalter in den Einstellungen („Allgemein“): „Fortschrittsfenster zeigen“, Vorgabe an.
     - *Umsetzung:* `progress.rs` (Fenster und Diagramm, ein eigenes Widget ohne neue Abhängigkeit), `dm-core/tempo.rs` (Verlauf, höchstens
       200 Punkte). Fenster und Karte zeichnen denselben Zustand aus `transfers.rs`. Kopiert wird jetzt in Stücken von 1 bis 32 MB je nach
       Tempo, damit Anzeige, Pause und Abbruch auch auf langsamen Zielen folgen. Fehler nennen den Weg („Belege/Kasse.ods“).
     - *Abweichungen vom Entwurf:* Einmal offen, bleibt es mindestens 1 s (sonst blitzt es auf). Ist gerade ein Menü offen, wartet es, bis
       das zu ist. Ohne Platz über der Linie steht das Tempo darunter. Tempo ab 10 ohne Nachkommastelle. Zwei Zustände mehr als im Entwurf:
       „wird gezählt …“ und Aufträge ohne Datenmenge (Balken statt Diagramm). Schalter in einer eigenen Gruppe „Übertragungen“.
     - *Verhalten im Einzelnen:* Nach „Im Hintergrund“ bleibt es für die laufenden Aufträge zu, ein neuer Auftrag öffnet es wieder. Schließt man
       es während einer Frage, steht sie in der Karte. Geht das Dateifenster zu, wandert es zu einem anderen. Fragt das Programm beim Beenden
       nach, tritt es beiseite (lag sonst über der Frage). Rückgängig, Wiederherstellen und Papierkorb leeren zeigen weiter nur die Karte.
     - *Dabei behoben:* Ein abgebrochener wartender Auftrag verschwindet sofort, auch aus Karte und Zähler; die Karte nennt während einer
       Frage kein Tempo mehr; ein nicht lesbarer Ordner bricht das Zählen nicht mehr ab.
     - *Geprüft* in einer getrennten GNOME-Sitzung mit echten Tasten und gebremstem Kopieren: Öffnen, Enter löst nichts aus, Pause, Esc, Fragen,
       Fehler, mehrere Aufträge, zwei Fenster, Beenden, Schalter aus, Komprimieren, Entpacken; hell, dunkel, hoher Kontrast, Schrift 150 %,
       Namen für Vorleseprogramme. Nicht geprüft: Maus, Netzlaufwerk, USB-Stick.
     - *Prüfhilfe:* `DM_FORTSCHRITT=laeuft|kompakt|pause|frage|mehrere|fehler|zaehlt|umbenennen` zeigt einen Zustand mit erfundenen Angaben.
     - *Fenster zurückholen* (2026-12-13, nach v0.4.1): Laut Notiz auf der Leinwand holt der Knopf „Übertragungen“ das Fenster nach „Im Hintergrund“
       zurück. Er öffnet weiter die Karte (auch für Rückgängig und Verlauf), dort steht jetzt „Fenster zeigen“, solange etwas läuft und das Fenster zu
       ist. Der Knopf selbst ist nicht im Entwurf der Karte, dem Nutzer zu melden.

8. **Mehrsprachige Oberfläche** (Wunsch des Nutzers 2026-12-13, nach 7.8 und vor 7.7c; „go“ am selben Tag, schrittweise).
   Anlass: Das Repo ist öffentlich, die Oberfläche gibt es nur auf Deutsch.
   **Bestand** (grob gezählt): rund 900 Textstellen, etwa 680 verschiedene Texte, davon gut 140 mit eingesetzten Werten; die meisten in
   `fileops.rs`, `window.rs`, `shortcuts.rs`, `quicklook.rs`, `search.rs`. Gut 100 stecken in `dm-core` (Fehlermeldungen, Dateiarten).
   Viele Stellen bilden die Mehrzahl von Hand („1 Datei“/„3 Dateien“, „wurde“/„wurden“) oder setzen Sätze aus Teilen zusammen.
   **Vorschlag zur Technik:** Fluent (`fluent-bundle`, MIT/Apache) wie bei den Schwesterprojekten: Texte in `locales/<sprache>/*.ftl`, im
   Programm eingebaut, Mehrzahl und Satzbau je Sprache. Eigenes kleines Crate (`dm-i18n`) für `dm-core` und `dm-app`. Deutsch bleibt
   Ausgangssprache, Englisch wird mitgepflegt; ein Test achtet darauf, dass beide Kataloge dieselben Texte mit denselben Werten haben
   und keiner unbenutzt ist. Eine weitere Sprache ist dann nur ein weiterer Katalog, auch als Beitrag von außen.
   **Vorschlag zum Verhalten:** Sprache des Systems, sonst Englisch; in den Einstellungen („Allgemein“) „Sprache: Wie das System / Deutsch /
   English“, wirkt ab dem nächsten Start. Die gewählte Sprache muss vor dem Start von GTK gesetzt sein (`LANGUAGE`), damit auch Texte aus
   GTK, GIO und den Dateiarten („JPEG-Bild“) mitwechseln.
   - 8.1 **Grundlage:** `dm-i18n` mit Katalogen, Sprachwahl und Tests; ein Bereich als Muster (Einstellungen). Die Auswahl „Sprache“ steht nicht
     im Entwurf, zuerst ein Entwurfsbild. Sichtbar wird sie erst, wenn Englisch vollständig ist (8.4).
     **Umgesetzt 2026-12-13:**
     - *Kataloge:* `locales/{de,en}/common.ftl` und `settings.ftl`, fest eingebaut über `dm-i18n`. Im Programm `tr!("name", wert = …)`; der Name
       steht immer als fester Text da. Zahlen gliedert der Katalog (1.234 / 1,234), Nachkommastellen über `dm_i18n::decimal`. Keine Verweise,
       Attribute und Begriffe in den Katalogen, jeder Text in einer Zeile.
     - *Tests:* gleiche Texte und Werte in allen Sprachen, jeder Text wird im Programm gebraucht und umgekehrt, mit denselben Werten; in Englisch
       keine Umlaute und deutschen Anführungszeichen.
     - *Sprachwahl* (`language.rs`): vor GTK, über `LANGUAGE`, nur wenn die Sprache von der des Systems abweicht. Gestartete Programme und Terminals
       bekommen die ursprüngliche Umgebung. Einstellung `sprache` (leer = System). Bis 8.4 bleibt alles deutsch (`ENGLISH_READY`), Englisch
       zeigt nur die Prüfhilfe `DM_SPRACHE=en`.
     - *Muster:* Dialog „Einstellungen“ ganz, samt Stand des Index und Fehlermeldungen. Deutsch pixelgleich wie vorher (Seite „Allgemein“).
     - *Entwurfsbild „Sprache“* auf der Leinwand (`EinstellungenSprache`), abgenommen 2026-12-14: eigene Gruppe oben in „Allgemein“, Vorgabe „Wie
       das System (Deutsch)“, Knopf „Neu starten“ nach der Auswahl. Ohne den Knopf gälte die Auswahl im Hintergrundbetrieb erst nach der Anmeldung.
   - 8.2 **Hauptfenster:** Kopf- und Befehlsleiste, Seitenleiste, Dateiliste, Kontextmenüs, Vorschau, Statusleiste, Vorlesenamen, Tastenkürzel
     („Strg“/„Ctrl“). **Umgesetzt 2026-12-13**, Test durch den Nutzer offen:
     - *Kataloge:* `window.ftl` und `sidebar.ftl` neu, gemeinsame Wörter (Aktionen, Orte, Dateiarten, Tasten) in `common.ftl`. Kürzel stehen im
       Programm sprachneutral („Ctrl+Shift+C“), `shortcuts::spell` macht daraus „Strg+Umschalt+C“; in Hinweistexten stehen sie im Katalog.
     - *Logik ohne Textvergleiche:* Netzzeilen prüfen die Erreichbarkeit statt des Worts „offline“.
     - *Schnellzugriff* wie im Entwurf: drei gleich breite Spalten über die ganze Breite. Vorher richtete sich die Breite nach dem längsten Namen,
       mit kurzen englischen Namen rückte alles nach links; auf Deutsch stehen die Kacheln dadurch etwas weiter auseinander.
     - *Geprüft:* Deutsch gegen 0.4.1 im Bildvergleich gleich bis auf die Kacheln (davor aufgenommen, einzige Abweichung 5 px am Rollbalken); Englisch
       angesehen: Ordner, Menüs, Mehrfachauswahl, geteilt, Papierkorb, Tastenkürzel, Schrift 150 %; 680 px passt unter Wayland in beiden Sprachen.
       Nicht geprüft: Englisch mit verbundenen Netzlaufwerken und USB-Stick.
     - *Auf Englisch noch deutsch:* Vergleichsleiste, Schnellansicht, Übertragungen, Dialoge, Sofortsuche (8.3), Datum und Dezimalkomma (8.4).
   - 8.3 **Dialoge und Kern:** Dateioperationen, Übertragungen, Umbenennen, Eigenschaften, Vergleich, Schnellansicht, Netz, Sofortsuche,
     Meldungen aus `dm-core` (dort Fehlerarten statt fertiger Sätze, wo das Programm sie auswertet).
     **Umgesetzt 2026-12-14**, Test durch den Nutzer offen:
     - *Kataloge:* `files.ftl` (Dateioperationen, Übertragungen, Fehler), `dialogs.ftl` (Vergleich, Umbenennen, Eigenschaften, Öffnen mit,
       Ordner wählen, Verbinden, Anmelden), `quicklook.ftl`, `search.ftl`. Damit stehen alle Texte der Oberfläche in den Katalogen.
     - *Logik ohne Textvergleiche:* Vorgänge (`transfers::Verb`), Restzeit (`About`), Gruppen in „Öffnen mit“ und die Seite im Vergleich sind
       Aufzählungen; `dm-core` baut seine Meldungen selbst mit `tr!`, ausgewertet wird davon keine. Fehler bleiben „Name: Grund“.
     - *Geprüft:* Deutsch gegen 0.4.1 im Bildvergleich (25 Ansichten) gleich bis auf Zeilen- und Seitenzahlen in der Schnellansicht, die jetzt
       wie überall einen Tausenderpunkt haben (vorher schmales Leerzeichen; Bytezahlen unverändert). Englisch angesehen: Sofortsuche, Inhaltssuche,
       Vergleich mit Frage, Umbenennen, Eigenschaften, Schnellansicht, Verbinden, Komprimieren, Löschen, Entpacken nach, Fortschrittsfenster.
       Nur im Katalog, nicht im Bild: Anmelden, Dialog „Öffnen mit“, aufgeklappte Übertragungskarte, Meldungen unten im Fenster.
     - *Auf Englisch noch deutsch (8.4):* vorgeschlagene Namen („Neuer Ordner“, „Archiv“, „Datei ##“, „Verknüpfung mit …“), Kurzsyntax der
       Filterknöpfe, Datum und Dezimalkomma. Der Hinweis im Suchfeld nennt schon die englischen Schlüssel (`larger:`, `modified:`), die gelten.
   - 8.4 **Formate, Suche, Englisch:** Datum, Uhrzeit, Zahlen und Sortierung nach der Region des Systems. Kurzsyntax der Suche: deutsche und
     englische Schlüssel gelten immer (`größer:`/`larger:`, geht großteils schon), die Filterknöpfe schreiben sie in der Sprache der Oberfläche.
     Neue Namen („Neuer Ordner“, „Kopie“) in der Sprache der Oberfläche. Englische Texte vollständig, vom Nutzer durchgesehen.
     **Umgesetzt 2026-12-14** („go“ für 8.4 und 8.5 am selben Tag), Durchsicht der englischen Texte durch den Nutzer offen:
     - *Region* (`dm-core/region.rs`): Datum, Uhrzeit (12 oder 24 Stunden), Trennzeichen der Zahlen und Größen aus `LC_TIME`/`LC_NUMERIC`, nicht aus
       der Sprache. Wer auf Deutsch eingestellt ist und Englisch wählt, sieht also weiter „28.12.2026“ und „1,2 MB“. Jahr immer vierstellig.
       Die Spalte „Geändert“ wird so breit, wie es die Schreibweise braucht. Unverändert: genaue Bytezahlen mit schmalem Leerzeichen.
     - *Sortierung* (`sort::order`): Zeichen, dann Zahlen nach Wert, dann Buchstaben nach `LC_COLLATE` („Äpfel“ bei „Apfel“); auch Baum, Archive,
       Vorlagen, Laufwerke. Je Wort gemerkt, 100.000 Einträge kosten zusammen unter 0,2 s.
     - *Suche:* Schlüssel und Wörter stehen in `query.rs` (beide Sprachen gelten immer), die Filter schreiben `find-token-…` aus dem Katalog; ein Test
       liest jedes Kürzel jeder Sprache wieder ein.
     - *Namen:* „Neuer Ordner“, „Neue Datei“, „Archiv“, „Datei ##“, „Verknüpfung mit …“ aus dem Katalog.
     - *Sprachwahl* sichtbar wie im Entwurf (mit dem „go“ abgenommen). „Neu starten“ öffnet dieselben Ordner wieder, alle in einem Fenster, der
       gezeigte Tab zuerst; laufen Übertragungen, wird vorher gefragt. Geprüft in der unsichtbaren GNOME-Sitzung, auch im Hintergrundbetrieb.
   - 8.5 **Prüfen und Paket:** alle Ansichten auf Englisch und mit künstlich verlängerten Texten (weitere Sprachen), auch bei 680 px und
     Schrift 150 %; Menüeintrag und Paketbeschreibung auf Englisch mit deutscher Fassung, README mit englischen Bildern, `CONTRIBUTING.md` mit Anleitung zum Übersetzen.
     Die Prüfhilfen, die Menütexte auf Deutsch erwarten (`DM_SEITENMENUE`, `dev/sandbox-pruefen.sh`), laufen fest auf Deutsch.
     Danach Testpaket, Release (Vorschlag 0.5.0) nur auf Ansage.
     **Umgesetzt 2026-12-14**, Test durch den Nutzer offen:
     - *Prüfhilfen:* `DM_LANGE_TEXTE=1` verlängert alle Texte um etwa 40 %; `DM_MASSE=1` meldet jetzt auch einen Dialog, der aus dem Fenster ragt.
       `dev/sandbox-pruefen.sh` läuft fest auf Deutsch. `DM_SEITENMENUE` erwartet die Texte der eingestellten Sprache, also mit `DM_SPRACHE=de`.
     - *Geprüft unter Wayland* (24 Ansichten): Englisch und verlängert bei 680 px, dazu mit Schrift 150 %; vier davon verlängert bei 970 und 1200 px.
       Dabei gefunden und behoben (betraf auch Deutsch): „Mehrere umbenennen“ ragte aus schmalen Fenstern, in der Kürzel-Übersicht brach „Previous tab“
       buchstabenweise um (schmal jetzt eine Spalte), die Tastenhinweise der Schnellansicht schoben sie bei großer Schrift aus dem Fenster.
     - *Bleibt:* mit 40 % längeren Texten fehlen der geteilten Ansicht bei 680 px drei Pixel, und die Spalte „Vergleich“ (100 px) schneidet dann ab.
       Erst mit einer weiteren Sprache angehen.
     - *Paket:* Menüeintrag, Beschreibung und Handbuchseite englisch, Menüeintrag und AppStream auch deutsch. README mit englischen Bildern (erfundene
       Dateien, US-Region), `CONTRIBUTING.md` „Translating“. Die Bildadressen in der AppStream-Datei zeigen immer auf das letzte Release.
     - *Testpaket* `0.5.0~test1-1` (inzwischen test2, siehe 9.1) (`cargo deb -p dm-app --deb-version …`), erschienen als v0.5.0.
   **Entschieden (Nutzer, 2026-12-13):** Start mit Deutsch und Englisch, weitere Sprachen auf Anfrage. Vorerst bleibt es bei der Planung; in der
   README vermerkt. Nicht enthalten: Doku und Code-Kommentare bleiben deutsch.
9. **Bedienbarkeit** (vom Nutzer am 2026-12-14 angekündigt; vor Release 0.5.0 vorgeschlagen). Je Wunsch ein Schritt, Umsetzung jeweils nach „go“.
   - 9.1 **Tabs oben, Adresse darunter** (Wunsch des Nutzers 2026-12-14: Tabs ganz oben, Adressleiste eine Zeile tiefer, „+“ links bei den Tabs, wie
     im Windows-Explorer). **Entwurf** auf der Leinwand (`TabsOben`, `TabsObenDunkel`, `TabsObenZustaende`), **abgenommen und umgesetzt 2026-12-14**,
     Test durch den Nutzer offen:
     - *Aufbau:* Tab-Zeile mit den Fensterknöpfen ganz oben (`tabs.rs`), darunter die Adresszeile mit den übrigen Knöpfen. Die Tab-Zeile ist dunkler
       (`mix(@headerbar_bg_color, black, …)`, hell 9 %, dunkel 36 %), der aktive Tab hat die Farbe der Adresszeile. Mindestens 48 px bleiben frei
       zum Verschieben. Die Sofortsuche legt sich weiter über das ganze Fenster. Ersetzt die Anordnung im Entwurf von 2026-12-09 (`Main`, `Geteilt` …).
     - *„+“* stand schon im ersten Entwurf neben den Tabs, im Programm ganz rechts (die Beschriftungen vererbten `hexpand`), behoben.
     - *Viele Tabs:* Passen nicht alle in die Zeile, rollt sie so, dass der aktive zu sehen ist (vorher war er abgeschnitten).
     - *Alte Fehler, erst mit echter Maus gefunden:* Tabs ließen sich seit 4b.1 nicht mit der Maus ziehen (der Knopf beanspruchte das Drücken; Ziehen und
       Knopf jetzt in einer Gestengruppe), Mittelklick schloss keinen Tab (der Fenstergriff von `adw::ToolbarView` nahm ihn; jetzt schon beim Drücken beansprucht).
     - *Geprüft* in der unsichtbaren GNOME-Sitzung mit echter Maus: Tab ziehen, Mittelklick, „+“, Datei auf einen Tab ablegen, Doppelklick auf die freie Fläche,
       Fenster verschieben; im Bild hell, dunkel, hoher Kontrast, 680 px, Schrift 150 %, längere Texte, zwölf Tabs. README-Bilder neu. Testpaket `0.5.0~test2-1`.
   - **9.2 Feinschliff der Gestaltung** (Wunsch 2026-12-14, Durchsicht aller Ansichten gegen den Entwurf; **umgesetzt und angenommen 2026-12-14**, erschienen als v0.5.1). Befunde vorher:
     - *Reihen und Maße:* „+“ und Fensterknöpfe 3 px höher als der aktive Tab, übrige Tabs 2,5 px; Knopf „Seitenleiste“ füllt die ganze Adresszeile (46 statt
       34 px); linke Ränder 8/6/10 px in Tab-, Adress- und Befehlszeile; helle 3-px-Streifen über den Tabs und unter der Befehlsleiste (Polster von
       `adw::ToolbarView`); „Gelesen in …“ rechts 30 statt 14 px; Pfeil und Symbol bei Laufwerken 4 px tiefer als Name und Balken; „SMB“ bei gefundenen Servern eingerückt.
     - *Liste:* Spaltenköpfe 6 px neben den Werten, „Größe“ links statt rechts, Kontrast nur 1,7:1 (hell) bzw. 2,2:1 (dunkel); „Typ“ läuft über den Auswahlrahmen.
     - *Vergleich:* Zähler 38 px hohe Kästen statt flacher Pillen, dadurch Umbruch auf zwei Zeilen; 8 px dunkler Streifen links (Trenner der Seitenleiste).
     - *Sofortsuche:* „+ Filter“ ohne die gestrichelte Pille (Stilregel trifft den `MenuButton` nicht), springt 8 px; Auswahl randlos statt abgerundet mit Rahmen.
     - *Sonstiges:* „Öffnen“/„Öffnen mit“ in der Vorschau 44 statt 34 px; zwei Sorten Pfeile (Winkel und Dreieck); Pfad vorn mitten im Buchstaben abgeschnitten;
       SMB/SFTP-Knöpfe kleben am Adressfeld; blauer Fleck im orangen Fortschrittsbalken (Verlauf des Zorin-Themas).
     - Prüfhilfe `DM_MASSE=2` (`masse.rs`) meldet Reihen, deren Teile nicht auf einer Höhe stehen.
     - *Lösungen:* Tabzeile 40 px, darin alle Tabs, „+“ und Fensterknöpfe auf einer Mitte (aktiver Tab 36 px, übrige Flächen 30 px); Ränder von Tab-, Adress-,
       Befehls- und Suchzeile links und rechts 10 px; Überschriften genau über den Werten, „Größe“ rechtsbündig (`access::numeric_title`); Trefferliste mit
       denselben Regeln wie die Dateiliste (Klasse `dm-list`); zu langer Pfad beginnt mit „…“ (ganze Teile weg, Klick öffnet den Pfad als Text), der letzte
       Teil wird notfalls gekürzt; „+“ bei gefundenen Servern erscheint beim Überfahren an der Stelle von „SMB“.
     - Eigene Pfeilsymbole (`crates/dm-app/icons/`, `build.rs` mit `glib-compile-resources`, gehört zu `libglib2.0-dev`): GTK und die Themen bringen nur
       Dreiecke mit; `adw::ComboRow` setzt seinen Pfeil im Programm, dafür `access::combo_arrow`.
     - Dabei gefunden und behoben: Datum der Trefferliste lief mit amerikanischer Region über den Auswahlrahmen; Symbole im Kopf der Sofortsuche im eigenen Strich.
     - Ordnervergleich: Die Leiste bleibt bei 1300 px mit Seitenleiste zweizeilig, der Inhalt ist auch mit flachen Pillen breiter als der Platz.
     - Geprüft: `DM_MASSE=2` über alle Ansichten ohne `SCHIEF`; Bilder in Zorin und Adwaita, hell/dunkel, hoher Kontrast; 680 px auf Deutsch und Englisch, auch mit
       Schrift 150 %; echte Maus (Tabs ziehen, schließen, Datei auf Tab, Fenster ziehen, Server merken). Bekannt: mit künstlich verlängerten Texten braucht
       der geteilte Vergleich 699 statt 680 px (keine der beiden Sprachen betroffen).
   - 9.3 **Tab aus dem Fenster ziehen öffnet ein neues Fenster** (Wunsch des Nutzers 2026-12-18: „wenn ich einen Tab aus dem Programmfenster
     rausziehe, passiert einfach nichts“; erwartet wie im Browser). **Umgesetzt 2026-12-18, erschienen als v0.6.2.**
     - *Verhalten:* Außerhalb aller openfileman-Fenster losgelassen (Schreibtisch, Leiste, anderes Programm), kommt der Tab in ein neues
       Fenster, mit Verlauf, Ansicht, Sortierung, versteckten Dateien und, war er geteilt, beiden Bereichen; im alten Fenster wird der
       rechte Nachbar aktiv. Auf der Tableiste eines anderen openfileman-Fensters losgelassen, wandert er dorthin an die Stelle unter dem
       Zeiger (war er dort der einzige, schließt sich das alte Fenster). Im eigenen Fenster losgelassen (Liste, Seitenleiste, freie Fläche
       der Tableiste) bleibt er; Verschieben in der Leiste wie bisher. Der einzige Tab eines Fensters löst sich nicht (das Fenster
       verschiebt man an der Leiste). Esc über dem eigenen Fenster bricht ab.
     - *Technik:* Unter Wayland meldet GTK „außerhalb losgelassen“ und „Esc“ beide als Abbruch mit Fehler. Zwei Erkennungen:
       (1) die Ziehdaten bieten zusätzlich `application/x-rootwindow-drop` an; GNOME holt das ab, wenn auf keinem Fenster losgelassen
       wird, dann endet das Ziehen regulär (dieselbe Abmachung nutzt libadwaita, kein Code übernommen); (2) unter Zorin deckt das
       Fenster der Schreibtisch-Symbole den ganzen Schreibtisch ab und lehnt Tabs ab, dort gilt ein Abbruch als „außerhalb“, wenn der
       Zeiger die eigenen Fenster mindestens 150 ms vorher verlassen hat (Ablageziele über jedem Fenster melden Betreten und Verlassen).
       Zustand eines Tabs (`TabState` in `window.rs`) dient jetzt auch Strg+Umschalt+T: ein wiederhergestellter Tab behält je Bereich
       seine eigene Ansicht (bisher übernahm der rechte die des linken).
     - *Grenzen:* Unter Wayland bestimmt GNOME die Lage des neuen Fensters (meist oben links bzw. versetzt), nicht der Mauszeiger. Esc
       erst *außerhalb* der eigenen Fenster löst den Tab trotzdem (nicht zu unterscheiden). Das aufnehmende Fenster bekommt beim Hinüberziehen
       nicht den Fokus (GNOME lässt es sich nicht vordrängen), ein Klick genügt. Keine Einfügemarke beim Hinüberziehen auf eine fremde
       Tableiste (Vorschlag). Seit 4b.1 (also schon in 0.6.1) erscheinen beim Ziehen eines Tabs aus dem Fenster GTK-Warnungen
       („gdk_content_provider_get_value“) im Terminal, ohne Folgen.
     - *Geprüft* mit echter Maus in der unsichtbaren GNOME-Sitzung (ohne und mit Zorins Schreibtisch-Symbolen): herausziehen (einfach,
       geteilt mit Symbolansicht), auf den Schreibtisch, auf ein zweites Fenster (auch der einzige Tab, Fenster schließt sich), im
       eigenen Fenster loslassen (Liste, freie Tableiste), Esc darüber, einziger Tab, Verschieben in der Leiste, Strg+W und
       Strg+Umschalt+T bei geteiltem Tab. Nicht geprüft: echtes Zorin mit Leiste unten und mehreren Bildschirmen.

   - 9.4 **Neuer Tab öffnet den Startordner** (Wunsch des Nutzers 2026-12-18: „wenn ich einen neuen Tab öffne, ist der selbe Ordner offen
     wie im bereits offenen; ein neuer Tab soll den vorgegebenen Startordner öffnen“). **Umgesetzt 2026-12-18, erschienen als v0.6.2.**
     - *Bisher:* „+“ und Strg+T öffneten den Ordner des aktiven Tabs (wie Nautilus, seit 1.6, Aktion `new-tab` in `window.rs`).
     - *Umsetzung:* „+“ und Strg+T öffnen den Ordner aus Einstellungen → „Neue Fenster öffnen mit“ (persönlicher Ordner, zuletzt
       geöffneter oder eigener; fehlt er, der persönliche Ordner), wie ein neues Fenster. Unverändert: Mittelklick bzw. „In neuem Tab
       öffnen“ auf einen Ordner öffnet diesen Ordner. Die Beschriftung der Einstellung wird „Neue Fenster und Tabs öffnen mit“
       (Deutsch und Englisch), damit klar ist, dass sie für beides gilt.
     - *Geprüft* unter Broadway (Aktion `new-tab`, wie „+“ und Strg+T) je Einstellung: persönlicher Ordner, zuletzt geöffneter (= der
       gerade offene), eigener Ordner; Einstellungen auf Deutsch und Englisch ohne Platzprobleme (DM_MASSE). Mittelklick unverändert
       (Code nicht berührt).

10. **openfileman im ganzen System** (Wunsch des Nutzers 2026-12-14: auch beim Hochladen im Browser usw. nur noch openfileman). Umsetzung je Schritt nach „go“.
   - *Befund (nur gelesen):* Der Dialog in Brave und Chrome ist nicht „Dateien“, sondern der von `xdg-desktop-portal-gnome`. Ersetzbar über eine eigene
     `.portal`-Datei (`org.freedesktop.impl.portal.FileChooser`: OpenFile, SaveFile, SaveFiles) und `portals.conf`; die des Nutzers in `~/.config/xdg-desktop-portal/`
     ersetzt die des Systems ganz, muss also `default=gnome;gtk;` und `Secret` mitführen. Fest auf `nautilus`: Rechtsklick auf den Startknopf (`zorin-taskbar`,
     `zorin-menu`), „Dateien öffnen“ beim USB-Symbol (`drive-menu`, über `org.gnome.Nautilus.desktop`), Suche im Startmenü (Suchanbieter), Leertaste auf dem
     Desktop (`org.gnome.NautilusPreviewer`), Kopieren und Löschen auf dem Desktop (`org.gnome.Nautilus`; doch ersetzbar, siehe 10.3). LibreOffice hat einen eigenen GTK3-Dialog.
   - 10.1 **Auswahldialog**: Entwurf 2026-12-14 auf der Leinwand (`Auswahl`, `AuswahlSpeichern`, `AuswahlDunkel`, `AuswahlFaelle`, `Auswahlfenster`), am selben Tag
     abgenommen mit dem Zusatz „ausklappbare Ordner in der Seitenleiste“; **umgesetzt 2026-12-14, Test durch den Nutzer offen** (Testpaket `0.5.3~test1-1`; wirkt erst mit installiertem Paket).
     - *Aufbau:* `chooser.rs` (Fenster), `portal.rs` (Dienst `org.freedesktop.impl.portal.desktop.openfileman`), `choose.rs` (Dateitypen, Namen), `portals.rs`
       (`portals.conf` des Nutzers). Das Paket bringt `openfileman.portal` (`UseIn=` leer, also nie von allein) und die D-Bus-Datei mit.
     - *Einschalten:* Einstellungen › Allgemein › „Auswahldialog im ganzen System“; „openfileman verwenden“ und „Zurück zu …“ schalten ihn mit um. Schreibt
       `~/.config/xdg-desktop-portal/…-portals.conf` (vorhandenes bleibt, selbst Angelegtes wird beim Ausschalten gelöscht) und startet das Portal neu. Fehlt
       openfileman später, nimmt das Portal von selbst wieder den Dialog von GNOME.
     - *Erkenntnisse zum Portal 1.18.4:* Aus einer Liste nimmt es nicht den ersten, sondern den zur Oberfläche passenden Eintrag, deshalb steht dort nur
       `openfileman`. Es startet unseren Dienst schon beim eigenen Start und wartet auf ihn, GTK wartet beim Laden auf das Portal: Der Dienst läuft darum in einem
       eigenen Faden und meldet sich vor GTK an (`portal::announce`). Ohne Fenster endet er nach 60 s.
     - *„Ordner wählen“ (7.7a):* Knöpfe jetzt ebenfalls unten rechts, oben nur noch Titel und Schließen.
     - *Abweichungen vom Entwurf:* „Zuletzt verwendet“ fehlt beim Speichern und Ordnerwählen (dorthin lässt sich nichts speichern); Treffer der Suche immer als Liste;
       Zeilenhöhe, Suchfeld und Pfadleiste wie im Hauptfenster; die Vorschau nennt bei PDF keine Seitenzahl.
     - *Nebenbei korrigiert:* Hinweise mit „&“ im Text blieben leer (`access::toast`). Strg+Q im Hauptfenster lässt Auswahldialoge anderer Programme offen.
     - *Geprüft* mit echten Tasten und Maus in einer abgeschotteten GNOME-Sitzung über das echte Portal: alle Fälle (öffnen, mehrere, speichern, ersetzen, freier Name,
       Dateityp wechseln, Ordner, SaveFiles, Zusatzfelder, Schließen von außen, kein Schreibrecht), Chrome (hochladen, herunterladen), Schalter in den
       Einstellungen, dunkel, hoher Kontrast, Schrift 150 %, Englisch, 660 × 440. *Nicht geprüft:* Brave, Firefox, Flatpak-Programme, Netzlaufwerke im Dialog,
       Vorlesen, Neustart des Portals über systemd, „für PROGRAMM“ im Titel (in der Prüfsitzung kennt das Portal den Namen des Browsers nicht).
   - 10.2 **Suche im Startmenü und in der Übersicht**: **umgesetzt 2026-12-14, Test durch den Nutzer offen** (wirkt erst mit installiertem Paket).
     - *Aufbau:* `shellsearch.rs`, D-Bus-Dienst `io.github.tomcslk.openfileman.SearchProvider` (`org.gnome.Shell.SearchProvider2`). Das Zorin-Menü fragt dieselben
       Anbieter wie die Übersicht. Das Paket bringt die Beschreibung (`….search-provider.ini`, ab Werk aus: `DefaultDisabled`) und die D-Bus-Datei mit; läuft openfileman
       nicht, startet D-Bus es ohne Fenster, nach 60 s endet es wieder.
     - *Einschalten:* Einstellungen › Allgemein › „Suche im Startmenü“; „openfileman verwenden“ und „Zurück zu …“ schalten mit um. Ändert in gsettings
       `org.gnome.desktop.search-providers` drei Listen (`enabled`, `disabled`: „Dateien“ heraus, `sort-order`: an dessen Stelle) und stellt sie beim Ausschalten
       wieder her. Wird das Paket entfernt, während openfileman im Hintergrund läuft, schaltet es die Suche von „Dateien“ wieder ein.
     - *Treffer:* aus dem Suchindex, ab zwei Zeichen; erst der Persönliche Ordner, dann andere Laufwerke, keine Ordner des Systems (`/usr`, `/etc` …). Symbole wie in
       openfileman, für Bilder und Videos das Vorschaubild, wenn es schon eines gibt. Ohne Index keine Treffer.
     - *Öffnen:* Ordner in openfileman (ist er schon offen, kommt das Fenster nach vorn), Dateien mit ihrer Anwendung, **Programme nur im Ordner zeigen** (kein
       Ausführen durch ein versehentliches Enter), „Weitere Treffer“ öffnet die Sofortsuche mit dem Text.
     - *Geprüft* in der abgeschotteten Sitzung mit Zorin-Menü und Übersicht: Start aus dem Stand (0,7 s, danach rund 20 ms), Treffer, Öffnen, Sonderzeichen, gelöschte
       Dateien, Schalter einzeln und mit dem Standard zusammen, „Dateien“ vorher schon abgeschaltet, Index aus, Ende nach 60 s. *Nicht geprüft:* Netzlaufwerke,
       Entfernen des Pakets im Betrieb, englische Texte im Bild, Menü im dunklen Zorin-Design.
   - 10.3 **„Dateien“ ganz ersetzen** (Startknopf, Leiste, USB-Symbol, Schreibtisch): **umgesetzt 2026-12-14, Test durch den Nutzer offen** (wirkt erst mit
     installiertem Paket).
     - *Kern:* Fast alles hängt an dem D-Bus-Namen `org.gnome.Nautilus`. `desktop.rs` hält ihn samt `org.gtk.Application`, `org.freedesktop.Application`,
       `FileOperations2` und dem Suchanbieter, dazu `org.gnome.NautilusPreviewer`. Der Befehl `nautilus` meldet sich dann nur noch dort.
     - *Einschalten:* eigener Schalter Einstellungen › Allgemein › „‚Dateien‘ ganz ersetzen“, nur wenn openfileman der Standard ist. „openfileman verwenden“ schaltet ihn
       nicht mit ein, „Zurück zu …“ und „Im Hintergrund bereit“ aus schalten ihn aus. Eingeschaltet heißt: drei Startdateien in `~/.local/share/dbus-1/services/` und der
       unsichtbare Menüeintrag `~/.local/share/applications/org.gnome.Nautilus.desktop`, alle mit unserer ersten Zeile; fremde Dateien dort bleiben unberührt. Wirkt ohne
       Neuanmeldung; hat „Dateien“ noch Fenster offen, rückt openfileman nach, sobald es endet. Nach einer Aktualisierung erneuert das Programm die Dateien beim Start.
     - *Paket entfernt:* Die Startdateien rufen dann wieder `/usr/bin/nautilus` auf (Weiche in `Exec`), der Schreibtisch geht also weiter; nur der Menüeintrag
       „Dateien“ bliebe unsichtbar, wenn openfileman beim Entfernen nicht lief.
     - *Schreibtisch:* Aufträge ohne Fenster (`fileops::alone_*`): Erfolg sieht man dort selbst, Konfliktfragen, Fortschritt und Fehler kommen ins Fortschrittsfenster (bei Fragen
       und Fehlern auch, wenn es abgeschaltet ist; Schließen bei offener Frage bricht ab), Rückfragen zum Löschen, Papierkorb und Kennwort als eigene Fenster. Papierkorb
       leeren fragt immer. Rückgängig gilt gemeinsam mit den Fenstern. Leertaste: `quickwindow.rs`, die Schnellansicht als eigenes Fenster (blättert nach Namen).
     - *Archive:* „Dateien“ ist unter GNOME auch die Standardanwendung für ZIP und andere; ein Doppelklick entpackt, das macht jetzt openfileman (mit Kennwortfrage).
     - *Reihenfolge:* Objekte vor den Namen anmelden, sonst nimmt der Schreibtisch auf Dauer eine alte Schnittstelle an. `nautilus --version` (ruft der Schreibtisch bei jeder
       Anmeldung) darf kein Fenster öffnen.
     - *Geprüft* in der abgeschotteten Sitzung mit den echten Zorin-Erweiterungen und gvfs: Umschalten in beide Richtungen, Anmeldung, `nautilus` mit Angaben, Startknopf,
       Umbenennen, Ziehen mit Konflikt („Beide behalten“), Kopieren mit Fortschritt und Fehler (Aufruf nachgestellt), Papierkorb, endgültig löschen, Leeren, Strg+Z, Leertaste, Archive mit und ohne Kennwort, Symbolpositionen
       nach Rückgängig, Englisch und dunkel. *Nicht geprüft:* echter USB-Stick, echte Anmeldung, Entfernen des
       Pakets im Betrieb (nur nachgestellt), Strg+V auf dem Schreibtisch, Antwort „Ersetzen“, Abschalten über „Im Hintergrund bereit“, Treffer der Suche über den Namen von „Dateien“
       (Index war im Test aus), mehrere Bildschirme, Vorlesen.
     - *Bleibt:* der Text „Schreibtisch in Dateien anzeigen“; Komprimieren/Entpacken im Menü des Schreibtischs (File-Roller); sein Menü zeigt „Rückgängig“ nie (Fehler dort,
       Strg+Z geht). Hängt an Schnittstellen von Zorin, nach größeren Aktualisierungen prüfen.
     - *Nebenbei:* Fenster ohne Hauptfenster hatten ein Zahnrad statt des Symbols in der Leiste (Programmname = App-ID); lange Fehlertexte im Fortschrittsfenster
       waren unten abgeschnitten; `openfileman DATEI` zeigt die Datei in ihrem Ordner bzw. entpackt ein Archiv.
     - *Abweichung vom Entwurf:* keine Entwürfe für Schalter und Schnellansicht-Fenster; beide folgen den vorhandenen Mustern.

11. **Zwei Fehler aus dem Alltag** (gemeldet vom Nutzer 2026-12-15, untersucht in einer Sitzung im Ordner `opentypeman/`). „go“ am selben Tag,
   **beide umgesetzt 2026-12-15**, als Testpaket `0.6.1~test1` vom Nutzer angenommen, erschienen als v0.6.1.
   - 11.1 **Geänderte Einträge bleiben veraltet stehen** (Meldung: „nach dem Umbenennen muss ich manuell aktualisieren“). **Nachgestellt** unter
     Broadway in einem Testordner (Release-Build vom 2026-12-14, `pane.rs` seither unverändert):
     - F2 im Programm, `beta-neu.txt` → `beta-zwei.txt`: auf der Platte umbenannt, die Liste zeigt weiter `beta-neu.txt`.
     - Von außen `alpha.txt` → `zeta.txt` (wandert ans Ende der Liste): richtig angezeigt.
     - Von außen 5000 Bytes in `gamma.txt` geschrieben: die Liste zeigt weiter 6 Bytes und die alte Uhrzeit.
     *Ursache:* `apply_live` (`pane.rs`) behält absichtlich dasselbe `Item` (wegen der Markierung), setzt nur `set_entry` und meldet
     `store.items_changed(p, 1, 1)`. Bleibt der Eintrag nach dem Sortieren an derselben Stelle, verwendet GTK 4.14 die Zeile weiter, ohne `bind`
     erneut aufzurufen; die Zellen lesen den Eintrag aber nur in `bind`. Rutscht er an eine andere Stelle, entsteht die Zeile neu und alles stimmt.
     Betrifft also auch Größe, Datum, Typ und Symbol nach dem Speichern einer Datei, in allen drei Ansichten (Details, Liste, Symbole).
     *Vorschlag:* `Item` meldet Änderungen selbst (eigenes Signal oder Eigenschaft); jede Zelle verbindet sich in `bind` damit, löst in `unbind`, und
     füllt sich bei der Meldung neu (Füllen aus `bind` in eine eigene Funktion je Spalte bzw. Ansicht ziehen). Markierung bleibt, weil das Objekt bleibt.
     Prüfen wie oben (Umbenennen per F2 mit `DM_MARKIEREN`, `DM_AKTIONEN="x,x,x,x,x,x,rename"`, `DM_EINGABE`; Änderung von außen während
     `DM_SCHNAPPSCHUSS_MS`), dazu Vorschau rechts und Statuszeile.
     *Umgesetzt wie vorgeschlagen, ohne eigenes Signal:* Jede Spalte bzw. Ansicht hat eine Füll-Funktion (`Fill`), `bind_fill` in `pane.rs` ruft sie in `bind`
     und meldet die Zelle mit ihr am `Item` an (`watch`, in `unbind` `unwatch`); `apply_live` ruft nach den Modelländerungen `Item::refresh` für jeden
     geänderten Eintrag, das füllt nur Zellen neu, die ihn noch zeigen. In der Symbolansicht wird dabei auch das Vorschaubild neu angefragt.
     *Geprüft* unter Broadway in allen drei Ansichten: Umbenennen per F2 an derselben Stelle (Name, Symbol, Typ, Vorschau, Statuszeile richtig, Markierung
     bleibt) und von außen geänderte Größe (6 Bytes → 5,0 KB).
   - 11.2 **Linksklick ins Leere hebt die Markierung nicht auf.** Nur im Quelltext geprüft (Mausklick braucht die unsichtbare GNOME-Sitzung):
     `background_click` (`pane.rs`) behandelt nur den Rechtsklick ins Leere (Auswahl aufheben, Ordnermenü); für Taste 1 fehlt eine Behandlung, und GTK
     hebt die Auswahl nur beim Aufziehen eines Rahmens auf, nicht bei einem einfachen Klick.
     *Vorschlag:* Linksklick ohne Strg/Umschalt auf eine Stelle ohne Eintrag (`item_at` liefert nichts) hebt die Auswahl auf, wie in „Dateien“. Nicht
     betroffen sein dürfen: Spaltenköpfe (Sortieren, Breite ziehen), Rahmen aufziehen, Doppelklick, Einfachklick-Öffnen, Ablegen. Prüfen mit echter Maus in
     der unsichtbaren GNOME-Sitzung, alle drei Ansichten und geteilte Ansicht.
     *Umgesetzt:* `background_click` hat dazu einen Linksklick (beim Loslassen, nur Einfachklick ohne Strg/Umschalt); `empty_at` sucht vom getroffenen
     Widget aufwärts und zählt nur die Fläche der Liste bzw. des Rasters selbst als leer, nicht Zeilen samt Rand, Spaltenköpfe oder Bildlaufleisten.
     Ein aufgezogener Rahmen löst kein Loslassen aus (GTK bricht den Klick beim Ziehen ab).
     *Geprüft* mit echter Maus in der unsichtbaren GNOME-Sitzung (heiße Ecke dort abschalten, sonst öffnet das Ausrichten der Maus oben links die
     Übersicht): Klick ins Leere hebt die Auswahl auf (Details, Liste, Symbole), Strg+Klick ins Leere nicht, Klick auf den Rand einer Zeile wählt sie,
     Spaltenkopf sortiert und lässt die Auswahl stehen, Rahmen aufziehen wählt aus, Doppelklick auf einen Ordner öffnet ihn. *Nicht geprüft:* geteilte
     Ansicht (derselbe Code je Bereich), Einfachklick-Öffnen, Auswahldialog.

12. **Andere Derivate** (Wunsch des Nutzers 2026-12-20: openfileman soll auch zu anderen Ubuntu-/Debian-Derivaten passen, bisher nur unter Zorin OS 18
   entwickelt). Erster Prüfrechner: Linux Mint 27, Cinnamon, X11 (GTK 4.22, libadwaita 1.9 mit Mint-Anpassung). Umsetzung je Schritt nach „go“.
   - *Befund mit 0.6.2 auf Mint 27:* Clippy, Tests und `dev/sandbox-pruefen.sh` (frei) bestanden; Hauptfenster und Einstellungen stimmen auf der echten Anzeige
     samt Akzentfarbe des Mint-Themas. Unter Broadway fehlt dort die Akzentfarbe (aktiver Reiter, Schalter, blaue Texte unsichtbar): liegt an der Prüfumgebung,
     Farben deshalb auf der echten Anzeige prüfen.
   - 12.1 **Absturz, wenn der Sitzungsbus endet**: **umgesetzt 2026-12-20, vom Nutzer getestet, erschienen als v0.6.3**. Nicht auf Mint beschränkt.
     *Ursache:* GLib meldet „Name verloren“ dann ohne Verbindung, gio 0.22.11 (`own_closure`, `vanished_closure`) liest sie trotzdem aus und bricht das Programm ab
     (SIGABRT). Betroffen: alle vier Dienste (`portal.rs`, `shellsearch.rs`, `service.rs`, `desktop.rs`) und die Beobachtung des Portals im Auswahldialog.
     *Umgesetzt:* `bus.rs` meldet Namen an und beobachtet sie, ohne die Angaben auszulesen. `gio::bus_own_name` schied aus: es meldet sich erst mit der
     Hauptschleife an, zu spät gegenüber „Dateien“ unter Zorin.
     *Geprüft:* neuer Test `bus_endet` (eigener `dbus-daemon`); 0.6.2 und neuer Stand in abgeschotteter Sitzung, Bus beendet: vorher Abbruch, jetzt reguläres Ende (SIGTERM).
     *Nicht geprüft:* echtes Abmelden, Bus-Ende bei offenem Auswahldialog.
   - 12.2 **„Im Terminal öffnen“: „Kein Terminal gefunden“**: **umgesetzt 2026-12-20, vom Nutzer getestet, erschienen als v0.6.3**.
     *Ursache:* Mint 27 bringt `velocitty` mit, das in der Liste fehlte; die GNOME-Einstellung nennt dort `xdg-terminal-exec`, das nicht installiert ist.
     *Umgesetzt:* unter Cinnamon zuerst dessen Einstellung, überall danach `x-terminal-emulator` vor der festen Liste, `velocitty` mit seinen Schaltern
     (`--working-directory=`, `--`).
     *Geprüft:* Ordner öffnen und Skript ausführen mit einem Platzhalter, der die Angaben mitschreibt (Cinnamon und eine Oberfläche ohne eigene Einstellung);
     echtes `velocitty` mit denselben Schaltern. *Nicht geprüft:* Klick im Kontextmenü mit echtem `velocitty`; `xdg-terminal-exec`, wo es installiert ist.
   - 12.3 **Nemo ersetzen, „Im Ordner anzeigen“** (Wunsch des Nutzers 2026-12-20: die Einstellungen sollen nicht „Dateien“ sagen, wenn Nemo gemeint ist, und Nemo soll
     sich ersetzen lassen): **umgesetzt 2026-12-20, vom Nutzer getestet, erschienen als v0.6.3**.
     - *Befund:* Nemo heißt im Menü von Mint selbst „Dateien“, daher „Zurück zu „Dateien““. `nemo-desktop` hält `org.freedesktop.FileManager1` ohne Erlaubnis zum Ersetzen,
       reicht „Im Ordner anzeigen“ aber an die Standardanwendung weiter (die erste Vermutung, es lande bei Nemo, war falsch). Auch Schreibtisch, USB-Sticks und
       Ortsliste richten sich nach dem Standard. Fest auf `nemo.desktop` zeigen nur Menüeintrag und angeheftetes Symbol.
     - *Zwei Fehler dabei gefunden:* `nemo-desktop` ruft `openfileman DATEI`, und das entpackte Archive statt sie zu zeigen; lief openfileman noch nicht, endete
       `openfileman DATEI` sofort ohne Fenster (das Programm hielt sich erst in der Aufgabe selbst am Leben).
     - *Umgesetzt:* `desktop.rs` kennt zwei Dateimanager (`FILES`, `NEMO`; `rival()` wählt nach der Oberfläche). Für Nemo genügen der unsichtbare Menüeintrag
       `~/.local/share/applications/nemo.desktop` und die Startdatei für `FileManager1`, beide mit Weiche zurück zu Nemo, falls das Paket fehlt. Entpackt wird
       beim Öffnen nur noch, wenn openfileman für „Dateien“ einsteht (`answers_for_files`). Alle Texte nennen den gemeinten Dateimanager; kennt
       openfileman keinen der beiden, fehlt die Zeile „ganz ersetzen“ (Standard werden geht trotzdem).
     - *Geprüft* im eigenen X-Server (Xephyr) mit echter Maus: Schalter ein, Start über den Nemo-Eintrag, „Zurück zu Nemo“ räumt alles weg; „Im Ordner anzeigen“
       für eine ZIP mit dem echten `nemo-desktop`, mit und ohne laufendes openfileman. *Nicht geprüft:* angeheftetes Symbol in der echten Cinnamon-Leiste,
       Abmelden, Entfernen des Pakets, Englisch im Bild, echtes GNOME/Zorin nach dem Umbau (in einer
       Nachbildung auf Mint verhielt sich das Ersetzen von „Dateien“ wie in 0.6.2, die geschriebenen Dateien waren identisch).
     - *Bleibt:* Das Fenster erscheint in der Leiste vermutlich neben dem angehefteten Nemo-Symbol; der Befehl `nemo` öffnet weiter Nemo.
   - 12.4 **Wirkungslose Schalter und README**: **umgesetzt 2026-12-20, vom Nutzer getestet, erschienen als v0.6.3**. „Suche im Startmenü“ erscheint nur noch auf Oberflächen von GNOME;
     „Zurück zu …“ trägt sie auch dort wieder aus, wo 0.6.2 sie unnötig eingeschaltet hat. README um Linux Mint ergänzt.
   - 12.5 **Fest eingebaute Laufwerke ohne Aushängen** (Wunsch des Nutzers 2026-12-20): **umgesetzt 2026-12-20, vom Nutzer getestet, erschienen als v0.6.3**. Laufwerke aus `/etc/fstab`
     erscheinen in der Seitenleiste wie die Systemplatte, ohne ⏏ und ohne „Aushängen“ im Kontextmenü.
     - *Umgesetzt:* Maßgeblich ist UDisks2: `HintSystem` und ein Eintrag `fstab` in `Configuration` (`disks::permanent_mounts`, zugeordnet über den Einhängeort). `drives.rs` fragt
       im Hintergrund einmal je Neuaufbau, höchstens 3 s; ohne Antwort bleibt Aushängen möglich. Knopf und Menü nutzen dieselbe Bedingung (`Data::releasable`).
     - *Geprüft* mit zwei echten internen SSDs aus `fstab` und einem von Hand eingehängten Abbild (gilt als Systemgerät ohne `fstab`): nur das Abbild lässt sich aushängen.
     - *Bleibt:* Auch Einträge mit `noauto` gelten als fest. Eine Änderung an `fstab` wirkt erst, wenn sich die Laufwerksliste das nächste Mal ändert, oder nach einem Neustart.
   - *Testpakete*, gebaut auf Mint 27: `0.6.3~test1-1` (12.1 bis 12.4), `0.6.3~test2-1` (dazu 12.5); vom Nutzer getestet, „bisher keine Probleme“
     (2026-12-21), erschienen als v0.6.3.
   - Nächste Dateimanager für „ganz ersetzen“: Caja, Thunar, Dolphin (je Oberfläche erst untersuchen).
   - Danach möglich: Debian 13, Ubuntu mit GNOME, weitere Oberflächen.

**Vorbereitung auf das öffentliche Repo** (Auftrag des Nutzers 2026-12-13, umgesetzt am selben Tag; Aufbau wie bei den
Schwesterprojekten): README auf Englisch mit Bildern (`docs/images/`), `CHANGELOG.md`, `SECURITY.md`, `CONTRIBUTING.md`,
`THIRD-PARTY-LICENSES.txt` (`dev/third-party-licenses.py`, auch im Paket), `deny.toml`, CI (`.github/workflows/ci.yml`), Vorlagen für
Meldungen. Inhalt und Historie auf Zugangsdaten, Adressen und Namen durchsucht: nichts gefunden. Die Bilder zeigen erfundene
Dateien eines erfundenen Benutzers „alex“ und entstehen in einer Abriegelung, nie aus dem echten Persönlichen Ordner.
Kein `cargo fmt` (der Code folgt nicht dem rustfmt-Standard).
**Befunde der CI** (Ubuntu 24.04): Dort sperrt AppArmor ab Werk die Sandbox (`kernel.apparmor_restrict_unprivileged_userns=1`; Zorin
schaltet das ab; Ubuntu selbst gibt „Dateien“ mit dem Profil `/etc/apparmor.d/nautilus` frei). Seit 7.3a bringt das Paket ein eigenes Profil mit und meldet eine
gesperrte Sandbox richtig; `pdftotext` der Inhaltssuche läuft seitdem ebenfalls in der Sandbox.
**Öffentlich seit 2026-12-13** (Auftrag des Nutzers). Vorher geprüft: ganze Historie (Adressen, Schlüssel, Kennwörter, Namen), Texte,
Bilder samt Metadaten, CI-Protokolle, Rechte der CI. Danach eingeschaltet: private Schwachstellenmeldung, Suche nach Geheimnissen mit
Push-Schutz, Warnungen zu Abhängigkeiten.

**Releases** (nur auf Ansage des Nutzers) mit `dev/release.sh`: prüft Code, Lizenzen, Beschreibung und Paket, mit `--publish --notes DATEI`
dazu Tag und GitHub-Release mit `.deb` und `SHA256SUMS`. Das Skript baut mit umgeschriebenen Pfaden, sonst stünde der persönliche Ordner
in der Programmdatei. Vorher Version erhöhen: `Cargo.toml`, `CHANGELOG.md`, `packaging/linux/changelog`, `…metainfo.xml` (Eintrag und
Adressen der Bilder), `README.md` (Dateiname).
- **v0.4.0** (2026-12-13): erstes Release; neu gegenüber 0.3.3: Schritt 7.7a, 7.7b, Speicher-Korrektur, `--version`, Handbuchseite.
  Nicht geprüft: RAR entpacken, exFAT umbenennen. Test durch den Nutzer (Rest der Prüfliste) läuft.
- **v0.4.1** (2026-12-13): Fortschrittsfenster (7.8). Nicht geprüft: Maus im neuen Fenster, Netzlaufwerk, USB-Stick. Test durch den Nutzer offen.
- **v0.5.0** (2026-12-14): Englisch (Phase 8), Tabs oben (9.1), Tab ziehen und Mittelklick repariert. Nicht geprüft: englische Texte beim Anmelden
  und bei verbundenen Netzlaufwerken/USB-Sticks, RAR, exFAT. Durchsicht der englischen Texte durch den Nutzer offen. README-Hauptbilder mit drei Tabs.
- **v0.5.1** (2026-12-14): Feinschliff der Gestaltung (9.2), vom Nutzer als Testpaket abgenommen. Nicht geprüft: wie bei 0.5.0.
- **v0.5.2** (2026-12-14): Wechseldatenträger formatieren (7.7c), vom Nutzer als Testpaket abgenommen. Von Claude nur an nachgebildeten Laufwerken geprüft;
  sonst offen wie bei 0.5.0.
- **v0.6.0** (2026-12-15): openfileman im ganzen System (Phase 10: Auswahldialog, Suche im Startmenü, „Dateien“ ganz ersetzen), vom Nutzer als Testpaket
  0.5.3~test3 abgenommen. Nicht geprüft: echter USB-Stick, mehrere Bildschirme, Vorlesen, Suchtreffer über `org.gnome.Nautilus`; sonst offen wie bei 0.5.0.
- **v0.6.1** (2026-12-15): zwei Fehler behoben (11.1 veraltete Einträge, 11.2 Klick ins Leere), vom Nutzer als Testpaket abgenommen. Nicht geprüft: Klick ins Leere
  in der geteilten Ansicht und im Auswahldialog.
- **v0.6.2** (2026-12-18): 9.3 (Tab aus dem Fenster ziehen öffnet ein neues Fenster, auf ein anderes Fenster ziehen) und 9.4 (neuer Tab
  öffnet den Startordner); als Testpaket `0.6.2~test2` vom Nutzer angesehen („viel besser so“), Veröffentlichung auf Ansage. Nicht
  geprüft: echtes Zorin mit Leiste unten und mehreren Bildschirmen.
- **v0.6.3** (2026-12-21): Phase 12.1 bis 12.5 (Linux Mint 27 mit Cinnamon: Nemo ersetzen, Terminal, „Im Ordner anzeigen“, kein Absturz am Ende
  des Sitzungsbusses, Laufwerke aus `fstab` ohne Aushängen); Testpaket `0.6.3~test2` vom Nutzer getestet, bisher keine Probleme.

Danach: Arbeitsbereiche (noch nicht näher beschrieben) und die Einbindung in die eigene Distro.
