# Folio

**One place to read, fix, sign and organize your PDF and EPUB files on Ubuntu.** Written in Rust. No subscription, no account, and your documents never leave your computer.

![Editing a title right on the page](docs/editar.png)

- [Why it exists](#why-it-exists)
- [Install](#install)
- [Web demo](#web-demo)
- [What it does](#what-it-does)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Clone, build and reproduce](#clone-build-and-reproduce)
- [How it works](#how-it-works)
- [Known limits](#known-limits)
- [Roadmap](#roadmap)
- [Versions and contributing](#versions-and-contributing)

## Why it exists

*Viewing* a PDF on Ubuntu is easy. Fixing a word, moving an image, adding a signature or reading a scan means jumping between programs, paying a subscription or uploading private documents to a website. Folio puts that work in a single fast window that works offline.

The interface is in Spanish for now. An English version is on the [roadmap](#roadmap).

## Install

You need **Ubuntu 24.04 or newer** on a 64-bit computer (x86_64).

```sh
curl -fsSL https://raw.githubusercontent.com/anidroid1184/folio-pdf/main/instalar.sh | sh
```

The installer downloads a `.deb` of about 8 MB, verifies its checksum and installs it with `apt`, which asks for your password. Run the same command to update.

Then look for **Folio** in your applications, or open a file from the terminal:

```sh
folio-pdf document.pdf
```

To remove it, run `sudo apt remove folio-pdf`. Your documents stay untouched.

Opening Word, Excel or PowerPoint files needs LibreOffice (`sudo apt install libreoffice`). Many Ubuntu installs already have it.

## Web demo

[`demo/`](demo) is a smaller version of Folio that runs in any browser, phones included. It uses the same PDFium version, so the changes you make are real and you can download the result. Files are processed on your device.

<img src="docs/demo.png" alt="The web demo on a phone: fixing a title, typing a signature and highlighting a line" width="840">

| | Web demo | Ubuntu app |
| --- | :---: | :---: |
| Fix, move, add and delete text | ✓ | ✓ |
| Signatures and images | ✓ | ✓ |
| Highlight and search | ✓ | ✓ |
| Rotate, reorder, delete and add pages | ✓ | ✓ |
| Paper, sepia and night backgrounds | ✓ | ✓ |
| Library, EPUB and Word files | | ✓ |
| OCR, conversion, forms, notes, drawing, flattening | | ✓ |

Run it locally from the root of the repository:

```sh
python3 -m http.server 8000    # then open http://localhost:8000/demo/
```

## What it does

### Library

Pick your folders and Folio shows the covers, remembers your page and separates what you are reading, what you have not opened, scans without text and duplicate files. Right-click to mark favorites, add tags, rename, move or send to the trash. Files stay where they are.

![Library with document covers](docs/biblioteca.png)

Search also looks **inside** your documents and takes you to the exact page.

![Results for a word found inside all documents](docs/buscar.png)

### Read

Outline and thumbnails on the side, one or two pages, search, notes, highlights and three backgrounds: paper, sepia and night. Night mode changes the light of the page but keeps its colors.

![Reading at night with the outline on the side](docs/noche.png)

EPUB books open with the font, size, width and background you prefer.

![An EPUB on a sepia background with the font options](docs/epub.png)

### Edit

- **Text:** double-click a line and type right there. Folio uses the document's own font. If that font lacks the characters you need, Folio uses the closest one and tells you. You can also change size, color and style, or add new text.
- **Images:** drag, resize, rotate, replace, save or add new ones.
- **Marks:** highlight, underline, strike through, draw freehand and leave notes.
- Everything can be undone, and your file does not change until you save.

### Sign and fill in forms

Draw your signature, type it in a handwritten font or use a photo of your signature on paper (Folio removes the background). It stays on your computer for next time.

![A form, filled in and signed](docs/firma.png)

### Organize pages

Drag to reorder, rotate, delete, extract to another PDF, insert pages from another document or merge several files.

![Page thumbnails ready to be sorted](docs/paginas.png)

### Convert, recognize text and flatten

![Formats available for conversion](docs/convertir.png)

| From | To |
| --- | --- |
| PDF | Word, EPUB, text, Markdown, web page, PNG, JPG |
| EPUB | PDF, Word, text, Markdown, web page |
| Word, Excel, PowerPoint, OpenDocument | PDF (through LibreOffice) |
| Images | PDF |

- **OCR** recognizes text in scanned pages, in Spanish and English, and places it invisibly on top. The page looks the same, but now you can search and copy.
- **Flatten** fixes notes, marks and forms to the page so nobody changes them by accident.

## Keyboard shortcuts

| Key | Action |
| --- | --- |
| `Ctrl+O` / `Ctrl+W` | Open / close document |
| `Ctrl+L` | Go to the library |
| `Ctrl+F`, `F3` | Search, next result |
| `Ctrl+S` / `Ctrl+Shift+S` | Save / save as |
| `Ctrl+Z` / `Ctrl+Shift+Z` | Undo / redo |
| `Ctrl++`, `Ctrl+-`, `Ctrl+0` | Zoom in, zoom out, actual size |
| `F9` / `F11` | Side panel / full screen |
| `Delete` | Delete the selection |

## Clone, build and reproduce

1. System libraries, on Ubuntu 24.04 or newer:

   ```sh
   sudo apt install build-essential curl git libgtk-4-dev libadwaita-1-dev libwebkitgtk-6.0-dev \
     tesseract-ocr tesseract-ocr-spa tesseract-ocr-eng libreoffice-writer
   ```

2. Stable [Rust](https://rustup.rs).

3. The project:

   ```sh
   git clone https://github.com/anidroid1184/folio-pdf
   cd folio-pdf
   ./preparar.sh          # downloads a pinned PDFium build and verifies its checksum
   cargo run --release    # builds and opens Folio
   ```

Other commands:

```sh
cargo test                # engine tests against real PDF files
./empaquetar.sh           # builds dist/folio-pdf_amd64.deb
cargo run -p motor --example convertir -- input.pdf output.docx
python3 motor/tests/crear_datos.py    # regenerates the test PDFs
```

If an EPUB does not load under `cargo run`, that is because Ubuntu 24.04 only lets authorized programs sandbox web content. The `.deb` installs that permission, so test EPUB files with the package.

Every push to `main` runs the tests, builds the package, installs it on a clean Ubuntu and publishes it to the [`descargas`](https://github.com/anidroid1184/folio-pdf/tree/descargas) branch.

## How it works

Code, comments and file names are in Spanish.

```
motor/   Everything about documents, with no UI. Other programs can use it.
  ffi.rs          minimal bridge to PDFium
  pdf.rs          open, render, read text, search, save
  editar.rs       text, images, marks, pages, forms, signatures, flattening
  ocr.rs          Tesseract
  epub.rs         EPUB reading
  convertir.rs    Word, EPUB, HTML, Markdown, text, images
  biblioteca.rs   SQLite with full text search
app/     The window, built with GTK 4 and libadwaita
  lienzo.rs       draws the pages and handles clicks and drags
  obrero.rs       the only thread that uses PDFium; visible pages go first
demo/    Web version: PDFium compiled to WebAssembly and plain JavaScript, no build step
paquete/ Files that go into the .deb
```

The decisions behind it:

- **PDFium**, Chrome's PDF engine, because it can edit the objects on a page and has a permissive license.
- **GTK 4 and libadwaita**, the same toolkit as the Ubuntu desktop: it looks native and keeps the package small.
- **Only what you see is rendered,** so a long document opens about as fast as a short one.
- **Saving is safe:** a complete new file is written first and then replaces the old one. A power cut does not damage the original.
- **Privacy:** Folio does not connect to the internet. EPUB files open without scripts or network access. The index lives in `~/.local/share/folio-pdf`.

## Known limits

- Text is edited line by line. If you write much more, the paragraph does not reflow. "Encajar" (fit) squeezes the line into its original space.
- The signature is visual, like on paper. It is not a certificate-based digital signature.
- Word conversion keeps headings, paragraphs, bold text and images, but not columns or complex layouts.
- Covering or deleting text does not guarantee that all its information is gone from the file. Do not use Folio to redact sensitive data yet.
- There is only an x86_64 package.

## Roadmap

- [ ] More design work: welcome screen, custom icons and transitions between modes.
- [ ] Interface in English.
- [ ] Edit whole paragraphs, with lines that reflow.
- [ ] Certificate-based digital signatures (.p12).
- [ ] Real redaction and compression of heavy PDFs.
- [ ] Compare two versions of a document.
- [ ] Notes and highlights in EPUB.
- [ ] Word conversion that respects columns and tables.
- [ ] ARM package and Flathub release.

## Versions and contributing

Every change goes through a pull request with automatic checks: commit messages, versions, secrets, vulnerable packages and code analysis. [CONTRIBUTING.md](CONTRIBUTING.md) explains the rules and [SECURITY.md](SECURITY.md) how to report a vulnerability.

Versions follow [Semantic Versioning](https://semver.org/), and [CHANGELOG.md](CHANGELOG.md) lists what changed in each one. Each feature or fix goes in its own commit, with a [Conventional Commits](https://www.conventionalcommits.org/) message such as `feat(demo): ...` or `fix(engine): ...`. Run `cargo test` before you push.

## License

[MIT](LICENSE). Folio includes [PDFium](https://pdfium.googlesource.com/pdfium/) (BSD and Apache 2.0, built by [pdfium-binaries](https://github.com/bblanchon/pdfium-binaries)) and the [Liberation](https://github.com/liberationfonts/liberation-fonts) and [Caveat](https://github.com/googlefonts/caveat) fonts (SIL OFL). The documents in the screenshots are fictional.
