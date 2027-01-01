# Folio

**Un lugar para leer, corregir, firmar y organizar todos tus PDF y EPUB en Ubuntu.** Hecho en Rust, sin suscripción, sin cuenta y sin subir tus documentos a ninguna parte.

![Editar un título directamente sobre la página](docs/editar.png)

- [Por qué existe](#por-qué-existe)
- [Instalar](#instalar)
- [Qué hace](#qué-hace)
- [Atajos](#atajos)
- [Clonar, compilar y repetir el proyecto](#clonar-compilar-y-repetir-el-proyecto)
- [Cómo está hecho](#cómo-está-hecho)
- [Límites conocidos](#límites-conocidos)
- [Planes](#planes)

## Por qué existe

En Ubuntu es fácil *ver* un PDF, pero para corregir una palabra, mover una imagen, poner una firma o leer un escaneado hay que saltar entre varios programas, pagar una suscripción o subir documentos privados a una página web. Folio junta ese trabajo en una sola ventana, rápida, que funciona sin internet.

## Instalar

Necesitas **Ubuntu 24.04 o más nuevo**, en un computador de 64 bits (x86_64).

```sh
curl -fsSL https://raw.githubusercontent.com/anidroid1184/folio-pdf/main/instalar.sh | sh
```

El instalador baja un paquete `.deb` de unos 8 MB, comprueba que llegó completo y lo instala con `apt`, que pide tu contraseña. El mismo comando sirve para actualizar.

Después búscalo como **Folio** en tus aplicaciones, o desde la terminal:

```sh
folio-pdf documento.pdf
```

Para quitarlo: `sudo apt remove folio-pdf`. Tus documentos no se tocan.

Para abrir Word, Excel o PowerPoint hace falta LibreOffice (`sudo apt install libreoffice`). Muchos Ubuntu ya lo traen.

## Qué hace

### Biblioteca

Elige tus carpetas y Folio muestra las portadas, recuerda en qué página vas y separa lo que estás leyendo, lo que no has abierto, los escaneados sin texto y los archivos repetidos. Con clic derecho puedes marcar favoritos, poner etiquetas, cambiar el nombre, mover o enviar a la papelera. Los archivos se quedan donde están.

![Biblioteca con las portadas de los documentos](docs/biblioteca.png)

La búsqueda también entra **dentro** de los documentos y te lleva a la página exacta.

![Resultados de buscar una palabra dentro de todos los documentos](docs/buscar.png)

### Leer

Índice y miniaturas al lado, una o dos páginas, búsqueda, notas, resaltado y tres fondos: papel, sepia y noche. El modo noche cambia la luz de la página pero conserva los colores.

![Lectura de noche con el índice al lado](docs/noche.png)

Los EPUB se leen con la letra, el tamaño, el ancho y el fondo que prefieras.

![Un EPUB en fondo sepia con las opciones de letra](docs/epub.png)

### Editar

- **Textos:** doble clic sobre un renglón y escribes ahí mismo. Folio usa la letra original del documento; si esa letra no trae los caracteres que necesitas, usa la más parecida y te avisa. También cambias tamaño, color y estilo, o agregas texto nuevo.
- **Imágenes:** arrastrar, cambiar el tamaño, girar, reemplazar, guardar aparte o agregar nuevas.
- **Marcas:** resaltar, subrayar, tachar, dibujar a mano y dejar notas.
- Todo se puede deshacer, y nada cambia en tu archivo hasta que guardas.

### Firmar y llenar formularios

Dibuja tu firma, escríbela con letra manuscrita o usa una foto de tu firma en papel (Folio le quita el fondo). Queda guardada en tu computador para la próxima vez.

![Formulario lleno y firmado](docs/firma.png)

### Organizar páginas

Arrastra para cambiar el orden, gira, borra, extrae a otro PDF, inserta páginas de otro documento o une varios archivos.

![Miniaturas de las páginas para ordenarlas](docs/paginas.png)

### Convertir, reconocer texto y aplanar

![Formatos a los que se puede convertir](docs/convertir.png)

| De | A |
| --- | --- |
| PDF | Word, EPUB, texto, Markdown, página web, PNG, JPG |
| EPUB | PDF, Word, texto, Markdown, página web |
| Word, Excel, PowerPoint, OpenDocument | PDF (con LibreOffice) |
| Imágenes | PDF |

- **OCR:** reconoce el texto de páginas escaneadas, en español e inglés, y lo deja invisible encima. La página se ve igual, pero ya puedes buscar y copiar.
- **Aplanar:** deja notas, marcas y formularios fijos en la página para que nadie los cambie por accidente.

## Atajos

| Tecla | Hace |
| --- | --- |
| `Ctrl+O` / `Ctrl+W` | Abrir / cerrar documento |
| `Ctrl+L` | Ir a la biblioteca |
| `Ctrl+F`, `F3` | Buscar, siguiente resultado |
| `Ctrl+S` / `Ctrl+Mayús+S` | Guardar / guardar como |
| `Ctrl+Z` / `Ctrl+Mayús+Z` | Deshacer / rehacer |
| `Ctrl++`, `Ctrl+-`, `Ctrl+0` | Acercar, alejar, tamaño real |
| `F9` / `F11` | Panel lateral / pantalla completa |
| `Supr` | Borrar lo elegido |

## Clonar, compilar y repetir el proyecto

1. Bibliotecas del sistema, en Ubuntu 24.04 o más nuevo:

   ```sh
   sudo apt install build-essential curl git libgtk-4-dev libadwaita-1-dev libwebkitgtk-6.0-dev \
     tesseract-ocr tesseract-ocr-spa tesseract-ocr-eng libreoffice-writer
   ```

2. [Rust](https://rustup.rs) estable.

3. El proyecto:

   ```sh
   git clone https://github.com/anidroid1184/folio-pdf
   cd folio-pdf
   ./preparar.sh          # baja PDFium, siempre la misma versión, y comprueba su suma
   cargo run --release    # compila y abre Folio
   ```

Otros comandos:

```sh
cargo test                # pruebas del motor con PDF reales
./empaquetar.sh           # arma dist/folio-pdf_amd64.deb
cargo run -p motor --example convertir -- entrada.pdf salida.docx
python3 motor/tests/crear_datos.py    # vuelve a crear los PDF de prueba
```

Si abres un EPUB desde `cargo run` y la página no carga, es porque Ubuntu 24.04 solo deja aislar páginas a programas con permiso. El `.deb` instala ese permiso, así que prueba los EPUB con el paquete.

Cada cambio en `main` corre las pruebas, arma el paquete, lo instala en un Ubuntu limpio y lo publica en la rama [`descargas`](https://github.com/anidroid1184/folio-pdf/tree/descargas).

## Cómo está hecho

```
motor/   Todo lo que sabe de documentos, sin ventana. Se puede usar en otros programas.
  ffi.rs          puente mínimo con PDFium
  pdf.rs          abrir, dibujar, leer texto, buscar, guardar
  editar.rs       textos, imágenes, marcas, páginas, formularios, firmas, aplanar
  ocr.rs          Tesseract
  epub.rs         leer EPUB
  convertir.rs    Word, EPUB, HTML, Markdown, texto, imágenes
  biblioteca.rs   SQLite con búsqueda de texto completo
app/     La ventana, con GTK 4 y libadwaita
  lienzo.rs       dibuja las páginas y recibe clics y arrastres
  obrero.rs       hilo único que usa PDFium, con prioridad para lo que se ve
paquete/ Archivos del .deb
```

Decisiones que explican el resto:

- **PDFium**, el motor de PDF de Chrome, porque permite editar los objetos de una página y su licencia es abierta y permisiva.
- **GTK 4 y libadwaita**, lo mismo que usa el escritorio de Ubuntu: se ve como parte del sistema y el paquete pesa poco.
- **Solo se dibuja lo que se ve.** Abrir un documento largo cuesta casi lo mismo que uno corto.
- **Guardar es seguro:** se escribe un archivo nuevo completo y al final se cambia por el anterior. Un corte de luz no daña el original.
- **Privacidad:** Folio no se conecta a internet. Los EPUB se abren sin permitirles código ni conexiones. El índice vive en `~/.local/share/folio-pdf`.

## Límites conocidos

- El texto se corrige por renglón. Si escribes mucho más, el párrafo no se vuelve a acomodar solo; «Encajar» ajusta el renglón al espacio que tenía.
- La firma es visual, como en papel. No es una firma digital con certificado.
- Al convertir a Word se conservan títulos, párrafos, negritas e imágenes, pero no columnas ni diseños complejos.
- Tapar o borrar un texto no garantiza eliminar toda su información del archivo: no lo uses todavía para censurar datos delicados.
- Solo hay paquete para x86_64.

## Planes

- [ ] Trabajar más el diseño: bienvenida, iconos propios y animaciones al cambiar de modo.
- [ ] Editar párrafos completos, con los renglones acomodándose solos.
- [ ] Firma digital con certificado (.p12).
- [ ] Censura real de información y compresión de PDF pesados.
- [ ] Comparar dos versiones de un documento.
- [ ] Notas y resaltados en EPUB.
- [ ] Conversión a Word que respete columnas y tablas.
- [ ] Paquete para ARM y publicación en Flathub.

## Licencia

[MIT](LICENSE). Folio incluye [PDFium](https://pdfium.googlesource.com/pdfium/) (BSD y Apache 2.0, compilado por [pdfium-binaries](https://github.com/bblanchon/pdfium-binaries)) y las letras [Liberation](https://github.com/liberationfonts/liberation-fonts) y [Caveat](https://github.com/googlefonts/caveat) (SIL OFL). Los documentos de las capturas son inventados.
