#!/usr/bin/env bash
# Baut und prüft das Debian-Paket für ein Release und veröffentlicht es auf Wunsch bei GitHub (nur auf Ansage des Nutzers).
#
#   dev/release.sh                               # nur bauen und prüfen, Ergebnis in target/dist/
#   dev/release.sh --publish --notes notes.md    # dazu Tag vX.Y.Z und GitHub-Release (Text auf Englisch)
#
# Vorher Version erhöhen und pushen: Cargo.toml, CHANGELOG.md, packaging/linux/changelog und die Einträge (samt Adressen der
# Bilder) in packaging/linux/…metainfo.xml.
set -euo pipefail
cd "$(dirname "$0")/.."
PUBLISH=no
NOTES=""
while [ $# -gt 0 ]; do
  case "$1" in
    --publish) PUBLISH=yes; shift ;;
    --notes) NOTES="${2:?--notes braucht eine Datei}"; shift 2 ;;
    *) echo "unbekannte Option: $1" >&2; exit 2 ;;
  esac
done
step() { printf '==> %s\n' "$*"; }
fail() { printf 'Fehler: %s\n' "$*" >&2; exit 1; }

VERSION=$(cargo metadata --format-version 1 --no-deps | python3 -I -c 'import json,sys; print(json.load(sys.stdin)["packages"][0]["version"])')
TAG="v$VERSION"
DEB="openfileman_$VERSION-1_amd64.deb"
DIST=target/dist
META=packaging/linux/io.github.tomcslk.openfileman.metainfo.xml

if [ "$PUBLISH" = yes ]; then
  step "Stand für $TAG prüfen"
  [ -f "$NOTES" ] || fail "--publish braucht --notes DATEI"
  [ -z "$(git status --porcelain)" ] || fail "Es gibt Änderungen, die nicht committet sind"
  git fetch -q origin main
  [ "$(git rev-parse --abbrev-ref HEAD)" = main ] && [ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] \
    || fail "nicht auf dem Stand von origin/main"
  if git ls-remote --exit-code --tags origin "refs/tags/$TAG" >/dev/null; then fail "$TAG gibt es schon"; fi
fi

step "Code, Lizenzen und Beschreibung prüfen"
grep -q "^## \[$VERSION\] - " CHANGELOG.md || fail "CHANGELOG.md hat keinen Abschnitt für $VERSION"
if grep -o 'openfileman/v[0-9.]*/docs' "$META" | grep -qv "/v$VERSION/"; then fail "Bilder in $META zeigen auf eine andere Version"; fi
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --quiet --workspace
cargo deny --locked --workspace check
python3 -I dev/third-party-licenses.py --check
appstreamcli validate --no-net "$META"

step "Paket bauen"
# Eigener Bauordner: andere Schalter als beim täglichen Bau, und target/debian/ bleibt, wie es ist. Ohne das Umschreiben
# der Pfade stünde der persönliche Ordner in den Meldungen im Programm.
export CARGO_TARGET_DIR="$PWD/target/release-bau"
RUSTFLAGS="--remap-path-prefix=$HOME/.cargo=/cargo --remap-path-prefix=$PWD=/openfileman --remap-path-prefix=$HOME=/home" \
  cargo deb --locked -p dm-app >/dev/null
rm -rf "$DIST" && mkdir -p "$DIST"
cp "$CARGO_TARGET_DIR/debian/$DEB" "$DIST/"

step "Paket prüfen"
CHECK=$(mktemp -d)
trap 'rm -rf "$CHECK"' EXIT
dpkg-deb -x "$DIST/$DEB" "$CHECK/paket"
[ "$(dpkg-deb --field "$DIST/$DEB" Version)" = "$VERSION-1" ] || fail "falsche Version im Paket"
[ "$("$CHECK/paket/usr/bin/openfileman" --version)" = "openfileman $VERSION" ] || fail "falsche Version im Programm"
if grep -qaF "$HOME" "$CHECK/paket/usr/bin/openfileman"; then fail "persönlicher Ordner steht im Programm"; fi
for f in etc/apparmor.d/openfileman usr/share/man/man1/openfileman.1.gz usr/share/doc/openfileman/changelog.Debian.gz \
         usr/share/doc/openfileman/copyright usr/share/doc/openfileman/THIRD-PARTY-LICENSES.txt \
         usr/share/applications/io.github.tomcslk.openfileman.desktop usr/share/metainfo/io.github.tomcslk.openfileman.metainfo.xml; do
  [ -e "$CHECK/paket/$f" ] || fail "/$f fehlt im Paket"
done
dev/sandbox-pruefen.sh "$CHECK/paket/usr/bin/openfileman" frei
(cd "$DIST" && sha256sum "$DEB" > SHA256SUMS && cat SHA256SUMS)

if [ "$PUBLISH" = no ]; then
  step "fertig, nichts veröffentlicht"
  exit 0
fi
step "$TAG veröffentlichen"
git tag -a "$TAG" -m "openfileman $VERSION"
git push -q origin "$TAG"
gh release create "$TAG" --verify-tag --title "openfileman $VERSION" --notes-file "$NOTES" "$DIST/$DEB" "$DIST/SHA256SUMS"
gh release download "$TAG" --dir "$CHECK/geladen"
(cd "$CHECK/geladen" && sha256sum -c SHA256SUMS)
step "$TAG ist veröffentlicht"
