# CLAUDE.md – Dateimanager (Arbeitstitel)

Sprache: Deutsch. Stand: 2026-12-09 (**Entwurf**, noch nicht abgenommen; Prüfsteine mit GTK4 (`prototyp/`) und libcosmic (`prototyp-cosmic/`) gemacht, Toolkit-Festlegung offen; Repo privat).

## Ziel

Eigener Dateimanager für Linux, auf Thomas' Bedürfnisse zugeschnitten, als Baustein einer späteren eigenen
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

## Arbeitsregeln

1. **Schritt für Schritt:** Umsetzung erst nach „go“, nur den freigegebenen Schritt, danach abstimmen.
2. Nach Änderungen hier und in `PLAN.md` dokumentieren und die Zeile in `~/Claude/Projekte/CLAUDE.md` nachziehen.
3. **Kein Code aus Arke** (AGPL-3.0) und keinem anderen Programm mit unverträglicher Lizenz übernehmen; Ideen und
   Verhalten ja. Ausnahme nur nach ausdrücklicher Entscheidung (z. B. Fork von COSMIC Files, dann GPL-3.0).
4. Heimnetz-Details (NAS, Server, Adressen, Benutzer) nur in einer gitignorierten `CLAUDE.local.md`, nie im Repo,
   in Tests oder Beispielen.
5. Repo anlegen, Releases und Öffentlich-Schalten nur auf Ansage.

## Entscheidungen

Entschieden (Nutzer, 2026-12-09): **MIT OR Apache-2.0**; Repo `tomCSLK/dateimanager`, **privat** bis zum ersten
Release (Name des Repos folgt dem späteren Programmnamen).
Offen: **Oberflächen-Technik**. Beide Prüfsteine bestanden (`PLAN.md` Abschnitt 2); für Zorin/GNOME passt GTK4
(libcosmic dort schwarz, Knöpfe unsichtbar); Empfehlung GTK4 + libadwaita + GIO, Festlegung durch den Nutzer offen.
**Name** (Arbeitstitel „Dateimanager“).

## Nebenbei: Arke-Probe

`arke-probe-starten.sh` startet einen Probe-Build von Arke (`github.com/Koimsurai/Arke`) aus dem Scratchpad
(verschwindet beim Neustart). Rezept: `ARKE_UNPORTED=1 cargo build --profile release-fast -p arke-app --bin arke`
mit Rust 1.100.0; ohne das GPUI-Feature `wayland` (lokal in `crates/app/Cargo.toml` zugeschaltet) läuft GPUI
headless und zeigt kein Fenster. Nur die Oberfläche funktioniert, die Systemfunktionen sind Platzhalter.
Arke plant selbst eine Linux-Fassung (Issue #65, Discussion #640).
