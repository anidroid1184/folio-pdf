#!/bin/sh
# Compila Folio y arma dist/folio-pdf_amd64.deb
set -eu
cd "$(dirname "$0")"
./preparar.sh
cargo build --release --locked
V=$(sed -n 's/^version = "\(.*\)"/\1/p' app/Cargo.toml | head -1)
ID=io.github.anidroid1184.Folio
R=dist/raiz; rm -rf "$R"; mkdir -p "$R/DEBIAN"
install -Dm755 target/release/folio-pdf "$R/usr/bin/folio-pdf"
install -Dm644 vendor/pdfium/lib/libpdfium.so "$R/usr/lib/folio-pdf/libpdfium.so"
install -Dm644 paquete/$ID.desktop "$R/usr/share/applications/$ID.desktop"
install -Dm644 paquete/$ID.metainfo.xml "$R/usr/share/metainfo/$ID.metainfo.xml"
install -Dm644 app/recursos/icons/scalable/apps/$ID.svg "$R/usr/share/icons/hicolor/scalable/apps/$ID.svg"
install -Dm644 paquete/apparmor "$R/etc/apparmor.d/folio-pdf"
D="$R/usr/share/doc/folio-pdf"
install -Dm644 LICENSE "$D/copyright"
install -Dm644 vendor/pdfium/LICENSE "$D/pdfium/LICENSE"
cp vendor/pdfium/licenses/* "$D/pdfium/"
install -Dm644 motor/fuentes/LICENCIA-Liberation.txt "$D/fuentes/LICENCIA-Liberation.txt"
install -Dm644 motor/fuentes/OFL-Caveat.txt "$D/fuentes/OFL-Caveat.txt"
find "$R/usr" -type d -exec chmod 755 {} +; find "$D" -type f -exec chmod 644 {} +
echo /etc/apparmor.d/folio-pdf > "$R/DEBIAN/conffiles"
install -m755 paquete/postinst "$R/DEBIAN/postinst"
cat > "$R/DEBIAN/control" <<C
Package: folio-pdf
Version: $V
Architecture: amd64
Maintainer: anidroid1184 <anidroid1184@users.noreply.github.com>
Section: text
Priority: optional
Installed-Size: $(du -sk "$R/usr" | cut -f1)
Depends: libc6 (>= 2.39), libgtk-4-1 (>= 4.14), libadwaita-1-0 (>= 1.5), libwebkitgtk-6.0-4, tesseract-ocr, tesseract-ocr-spa, tesseract-ocr-eng
Suggests: libreoffice-writer
Homepage: https://github.com/anidroid1184/folio-pdf
Description: Lector, editor y biblioteca de PDF y EPUB
 Lee PDF y EPUB, corrige textos, mueve imágenes, firma, llena formularios,
 reconoce texto en páginas escaneadas, convierte a otros formatos y
 organiza todos tus documentos en una biblioteca.
C
dpkg-deb --root-owner-group --build "$R" dist/folio-pdf_amd64.deb
rm -rf "$R"
