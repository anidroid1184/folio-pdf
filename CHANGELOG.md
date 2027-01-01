# Changelog

All notable changes to Folio are written here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Security

- Automatic checks on every change: commit messages, versions, secrets, packages with known vulnerabilities and code analysis.

## [0.2.0] - 2027-01-01

### Added

- Web demo in `demo/`: fix text, sign, highlight, search and reorder pages from a phone or any browser, with the same PDFium version as the desktop app.
- This changelog.

### Changed

- The README is now in English.

### Fixed

- Editing a line that ends in a hyphenated word keeps the original font. It used to fall back to a similar one.

## [0.1.0] - 2027-01-01

### Added

- Desktop app for Ubuntu 24.04 and newer: PDF and EPUB reader, document library with full text search, and PDF editor.
- Text correction with the document's own font, image editing, signatures, highlights, notes, freehand drawing, forms and flattening.
- Page tools: reorder, rotate, delete, extract, insert and merge.
- OCR in Spanish and English, and conversion to Word, EPUB, text, Markdown, HTML, PNG and JPG.
- `.deb` package and one-line installer, built and tested on every push.

[Unreleased]: https://github.com/anidroid1184/folio-pdf/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/anidroid1184/folio-pdf/commits/main
[0.1.0]: https://github.com/anidroid1184/folio-pdf/commit/e49d731
