#!/bin/sh
# Baja PDFium (el motor de PDF de Chrome) ya compilado, en la versión exacta que usa Folio.
set -eu
cd "$(dirname "$0")"
V=8244
SUMA=ad5d71bf468039425f6022ddcb1e4e30059dba4f5b72c65a22cd1f9b4d9aff44
[ -f vendor/pdfium/lib/libpdfium.so ] && grep -q "BUILD=$V" vendor/pdfium/VERSION && { echo "PDFium $V ya está listo."; exit 0; }
[ "$(uname -m)" = x86_64 ] || { echo "Por ahora solo hay versión para x86_64." >&2; exit 1; }
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
echo "Bajando PDFium ${V}…"
curl -fsSL -o "$T/p.tgz" "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F$V/pdfium-linux-x64.tgz"
echo "$SUMA  $T/p.tgz" | sha256sum -c --quiet
rm -rf vendor/pdfium; mkdir -p vendor/pdfium
tar -xzf "$T/p.tgz" -C vendor/pdfium
echo "PDFium $V listo en vendor/pdfium."
