#!/bin/bash
# Prüft mit dem fertigen Programm, was die Sandbox braucht: Vorschaubild, PDF in der Schnellansicht, Text aus einem PDF
# in der Inhaltssuche, 7z ansehen und entpacken. Läuft ohne Bildschirm (Broadway), mit eigenem HOME und ohne die
# laufende Sitzung anzufassen.
#
#   dev/sandbox-pruefen.sh PROGRAMM frei       alles muss gehen
#   dev/sandbox-pruefen.sh PROGRAMM gesperrt   das System verbietet die Sandbox: nichts geht, aber mit richtiger Meldung
#
# Gebraucht: gtk4-broadwayd (libgtk-4-bin), 7z, gdk-pixbuf-thumbnailer (libgdk-pixbuf2.0-bin), poppler-utils, bubblewrap,
# python3.
set -u
programm=$(realpath "$1")
soll=$2
arbeit=$(mktemp -d)
trap 'kill "$broadway" 2>/dev/null; rm -rf "$arbeit"' EXIT
export HOME="$arbeit/home" XDG_RUNTIME_DIR="$arbeit/run" DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent
unset XDG_CACHE_HOME XDG_CONFIG_HOME XDG_DATA_HOME WAYLAND_DISPLAY DISPLAY
mkdir -p "$HOME/Dateien" "$arbeit/ziel"
mkdir -m 700 "$XDG_RUNTIME_DIR"
# Die Prüfung liest deutsche Meldungen, egal in welcher Sprache das System läuft
export DM_SPRACHE=de
export GDK_BACKEND=broadway BROADWAY_DISPLAY=:17 GSK_RENDERER=cairo DM_ZEIT=1

python3 -I - "$HOME/Dateien" <<'PY'
import struct, sys, zlib
d = sys.argv[1]
w, h = 640, 480
part = lambda t, b: struct.pack(">I", len(b)) + t + b + struct.pack(">I", zlib.crc32(t + b))
rows = b"".join(b"\0" + b"".join(bytes((x * 255 // w, y * 255 // h, 120)) for x in range(w)) for y in range(h))
open(d + "/bild.png", "wb").write(b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
                                  + part(b"IDAT", zlib.compress(rows)) + part(b"IEND", b""))
text = b"BT /F1 24 Tf 72 720 Td (Wanderkarte Birkental) Tj ET"
objs = [b"<</Type/Catalog/Pages 2 0 R>>", b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>",
        b"<</Length %d>>stream\n%s\nendstream" % (len(text), text), b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>"]
out, at = b"%PDF-1.4\n", []
for i, o in enumerate(objs, 1):
    at.append(len(out))
    out += b"%d 0 obj%s\nendobj\n" % (i, o)
x = len(out)
out += b"xref\n0 6\n0000000000 65535 f \n" + b"".join(b"%010d 00000 n \n" % a for a in at)
open(d + "/karte.pdf", "wb").write(out + b"trailer<</Size 6/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % x)
PY
printf 'Inhalt der gepackten Datei\n' > "$arbeit/gepackt.txt"
(cd "$arbeit" && 7z a -bso0 -bsp0 "$HOME/Dateien/archiv.7z" gepackt.txt)

gtk4-broadwayd :17 >/dev/null 2>&1 &
broadway=$!
sleep 1

# lauf NAME [VARIABLE=WERT …]: Programm mit Prüfhilfen starten, Ausgabe nach $arbeit/NAME.txt
lauf() {
    local name=$1
    shift
    env "$@" DM_SCHNAPPSCHUSS="$arbeit/$name.png" DM_SCHNAPPSCHUSS_MS=6000 timeout 60 "$programm" "$HOME/Dateien" \
        > "$arbeit/$name.txt" 2>&1
}
warten="x,x,x,x,x,x"
lauf bild DM_AKTIONEN="view::icons"
lauf pdf DM_MARKIEREN=karte.pdf DM_AKTIONEN="$warten,quick-look"
lauf archiv DM_MARKIEREN=archiv.7z DM_AKTIONEN="$warten,quick-look"
lauf entpacken DM_MARKIEREN=archiv.7z DM_AKTIONEN="$warten,extract-to" DM_ENTPACKEN_NACH="$arbeit/ziel"
lauf suche DM_AKTIONEN=search-everywhere DM_INDEX_WURZEL="$HOME" DM_INDEX_HOME="$HOME" DM_SUCHFOLGE="@inhalt|Birkental" \
    DM_SUCHFOLGE_MS=1300

fehler=0
# pruefe TEXT BEDINGUNG…
pruefe() {
    local text=$1
    shift
    if "$@"; then echo "ok      $text"; else
        echo "FEHLER  $text"
        fehler=1
    fi
}
hat() { grep -qE "$2" "$arbeit/$1.txt"; }
hat_nicht() { ! hat "$@"; }
leer() { [ -z "$(find "$1" -type f 2>/dev/null)" ]; }
voll() { ! leer "$1"; }
gesperrt="lässt die Sandbox.* nicht zu"
vorschau="$HOME/.cache/thumbnails"
pruefe "kein Vorschaubild als unmöglich gemerkt" leer "$vorschau/fail"
if [ "$soll" = frei ]; then
    pruefe "Vorschaubild erzeugt" hat bild "Vorschaubild .*bild\.png: neu"
    pruefe "Vorschaubild abgelegt" voll "$vorschau"
    pruefe "PDF in der Schnellansicht" hat pdf "karte\.pdf: 1 Seiten"
    pruefe "7z in der Schnellansicht" hat archiv "archiv\.7z: 1 Dateien"
    pruefe "7z entpackt" cmp -s "$arbeit/gepackt.txt" "$arbeit/ziel/gepackt.txt"
    pruefe "Text im PDF gefunden" hat suche "Birkental \| 1 Treffer"
    pruefe "keine Meldung zur Sandbox" hat_nicht suche "$gesperrt"
else
    pruefe "Vorschaubild: Sandbox gemeldet" hat bild "bild\.png: .*$gesperrt"
    pruefe "PDF: Sandbox gemeldet" hat pdf "karte\.pdf: .*$gesperrt"
    pruefe "7z ansehen: Sandbox gemeldet" hat archiv "archiv\.7z: .*$gesperrt"
    pruefe "7z entpacken: Sandbox gemeldet" hat entpacken "archiv\.7z: .*$gesperrt"
    pruefe "7z entpacken: nichts angelegt" leer "$arbeit/ziel"
    pruefe "Suche: PDF ausgelassen und gemeldet" hat suche "ohne PDF .*$gesperrt"
fi
if [ "$fehler" != 0 ] || [ -n "${DM_AUSFUEHRLICH:-}" ]; then
    for f in bild pdf archiv entpacken suche; do
        echo "── $f"
        grep -v "Error creating proxy" "$arbeit/$f.txt" | tail -n 15
    done
fi
[ -n "${DM_BILDER:-}" ] && cp "$arbeit"/*.png "$DM_BILDER"
exit "$fehler"
