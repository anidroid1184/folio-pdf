#!/bin/sh
# Instala o actualiza Folio en Ubuntu 24.04 o más nuevo:
#   curl -fsSL https://raw.githubusercontent.com/anidroid1184/folio-pdf/main/instalar.sh | sh
set -eu
BASE=${FOLIO_BASE:-https://raw.githubusercontent.com/anidroid1184/folio-pdf/descargas}
fin() { echo "Folio: $*" >&2; exit 1; }
[ "$(uname -m)" = x86_64 ] || fin "por ahora solo hay versión para computadores x86_64."
command -v apt-get >/dev/null || fin "este instalador es para Ubuntu y derivados."
. /etc/os-release
if [ "${ID:-}" = ubuntu ] && ! dpkg --compare-versions "${VERSION_ID:-0}" ge 24.04; then
  fin "necesita Ubuntu 24.04 o más nuevo; este es ${VERSION_ID}."
fi
S=; [ "$(id -u)" = 0 ] || S=sudo
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT; chmod 755 "$T"; cd "$T"
echo "Bajando Folio…"
curl -fsSLO "$BASE/folio-pdf_amd64.deb"; curl -fsSLO "$BASE/folio-pdf_amd64.deb.sha256"
sha256sum -c --quiet folio-pdf_amd64.deb.sha256 || fin "la descarga llegó dañada; intenta de nuevo."
chmod 644 folio-pdf_amd64.deb
$S apt-get install -y ./folio-pdf_amd64.deb || fin "no se pudo instalar. Corre «sudo apt update» e intenta otra vez."
echo; echo "Listo. Busca «Folio» en tus aplicaciones o escribe: folio-pdf archivo.pdf"
