//! Pasar de un formato a otro. PDF y EPUB se leen como una lista de bloques (títulos, párrafos,
//! imágenes) y de ahí salen texto, Markdown, HTML, Word y EPUB.

use crate::editar::{Estilo, Tipo};
use crate::epub::Libro;
use crate::pdf::{Documento, Rect, Tono};
use anyhow::{Context, Result, bail, ensure};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;

#[derive(Clone, Debug, PartialEq)]
pub struct Tramo {
    pub texto: String,
    pub negrita: bool,
    pub cursiva: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Bloque {
    Titulo(u8, String),
    Parrafo(Vec<Tramo>),
    Punto(Vec<Tramo>),
    /// Datos de la imagen y su ancho respecto a la página (0 a 1).
    Imagen(Vec<u8>, f32),
    Pagina,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Formato {
    Texto,
    Markdown,
    Html,
    Word,
    Epub,
    Pdf,
    Png,
    Jpg,
}

impl Formato {
    pub const TODOS: [Formato; 8] = [Self::Word, Self::Epub, Self::Texto, Self::Markdown, Self::Html, Self::Png, Self::Jpg, Self::Pdf];
    pub fn extension(self) -> &'static str {
        ["txt", "md", "html", "docx", "epub", "pdf", "png", "jpg"][self as usize]
    }
    pub fn nombre(self) -> &'static str {
        ["Texto sin formato", "Markdown", "Página web", "Word", "EPUB", "PDF", "Imágenes PNG", "Imágenes JPG"][self as usize]
    }
}

// ── De PDF a bloques ──────────────────────────────────────────────────────────

pub fn bloques_de_pdf(d: &Documento, paginas: &[usize], con_imagenes: bool) -> Result<Vec<Bloque>> {
    let mut por_pagina = vec![];
    let mut tamanos: HashMap<i32, usize> = HashMap::new();
    for i in paginas {
        let l = d.lineas(*i)?;
        for x in &l {
            *tamanos.entry((x.tam * 2.0).round() as i32).or_default() += x.tramos.iter().map(|t| t.0.len()).sum::<usize>();
        }
        por_pagina.push(l);
    }
    // El tamaño con más letras es el del cuerpo; lo que sobresale es un título.
    let cuerpo = tamanos.iter().max_by_key(|t| t.1).map_or(12.0, |t| *t.0 as f32 / 2.0);
    let mut grandes: Vec<i32> = tamanos.keys().copied().filter(|t| *t as f32 / 2.0 > cuerpo * 1.14).collect();
    grandes.sort_by(|a, b| b.cmp(a));

    let mut v = vec![];
    let altos = d.tamanos();
    for (i, lineas) in paginas.iter().zip(por_pagina) {
        if !v.is_empty() {
            v.push(Bloque::Pagina);
        }
        let (w, h) = altos[*i];
        let mut pagina: Vec<(Rect, Bloque)> = vec![];
        let mut previa: Option<(Rect, f32, bool)> = None;
        for l in lineas {
            let s: String = l.tramos.iter().map(|t| t.0.as_str()).collect();
            let s = s.trim();
            // Números de página sueltos en los márgenes
            if s.is_empty() || (s.len() < 6 && s.chars().all(|c| c.is_ascii_digit()) && (l.zona.y < h * 0.08 || l.zona.y > h * 0.9)) {
                continue;
            }
            let negrita = l.tramos.iter().all(|t| t.1.negrita || t.0.trim().is_empty());
            let nivel = grandes.iter().position(|t| *t == (l.tam * 2.0).round() as i32).map(|n| (n + 1).min(3) as u8)
                .or((negrita && s.len() < 90 && !s.ends_with(['.', ',', ';'])).then_some(3));
            let sigue = previa.is_some_and(|(r, tam, corta)| {
                let baja = l.zona.y - r.y;
                (l.tam - tam).abs() < tam * 0.12 && baja > 0.0 && baja < tam * 1.9
                    && l.zona.x < r.derecha() && l.zona.derecha() > r.x
                    && !corta && l.zona.x - r.x < tam * 0.8
            });
            let corta = s.ends_with(['.', ':', '!', '?']) && l.zona.w < w * 0.32;
            previa = Some((l.zona, l.tam, corta));
            if let Some(n) = nivel {
                match pagina.last_mut() {
                    Some((r, Bloque::Titulo(m, t))) if sigue && *m == n => {
                        t.push(' ');
                        t.push_str(s);
                        *r = r.unir(&l.zona);
                    }
                    _ => pagina.push((l.zona, Bloque::Titulo(n, s.into()))),
                }
                continue;
            }
            let vineta = s.starts_with(['•', '◦', '▪', '●', '–']);
            let mut tramos: Vec<Tramo> = l.tramos.into_iter().map(|(t, e): (String, Estilo)| Tramo { texto: t, negrita: e.negrita, cursiva: e.cursiva }).collect();
            if vineta {
                tramos[0].texto = tramos[0].texto.trim_start_matches(|c: char| !c.is_alphanumeric()).into();
                pagina.push((l.zona, Bloque::Punto(tramos)));
                continue;
            }
            match pagina.last_mut() {
                Some((r, Bloque::Parrafo(p) | Bloque::Punto(p))) if sigue => {
                    pegar(p, tramos);
                    *r = r.unir(&l.zona);
                }
                _ => pagina.push((l.zona, Bloque::Parrafo(tramos))),
            }
        }
        if con_imagenes {
            for e in d.elementos(*i)?.iter().filter(|e| e.tipo == Tipo::Imagen && e.zona.w > 30.0 && e.zona.h > 30.0) {
                // Con OCR, la imagen de fondo es la página misma: sobra.
                if !pagina.is_empty() && e.zona.w > w * 0.9 && e.zona.h > h * 0.9 {
                    continue;
                }
                let Ok(m) = d.sacar_imagen(*i, e) else { continue };
                let opaca = m.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
                let datos = if opaca && m.ancho * m.alto > 40_000 { m.jpeg(88)? } else { m.png()? };
                let en = pagina.iter().position(|(r, _)| r.y > e.zona.y + e.zona.h / 2.0 && r.x < e.zona.derecha() && r.derecha() > e.zona.x).unwrap_or(pagina.len());
                pagina.insert(en, (e.zona, Bloque::Imagen(datos, (e.zona.w / w).clamp(0.05, 1.0))));
            }
        }
        v.extend(pagina.into_iter().map(|p| p.1));
    }
    for b in &mut v {
        if let Bloque::Parrafo(p) | Bloque::Punto(p) = b {
            limpiar(p);
        }
    }
    Ok(v)
}

fn pegar(p: &mut Vec<Tramo>, nuevos: Vec<Tramo>) {
    let minuscula = nuevos.first().and_then(|t| t.texto.trim_start().chars().next()).is_some_and(|c| c.is_lowercase());
    if let Some(u) = p.last_mut() {
        let fin = u.texto.trim_end().to_string();
        let corte = fin.strip_suffix('-').filter(|r| minuscula && r.chars().last().is_some_and(|c| c.is_alphabetic()));
        u.texto = match corte {
            Some(r) => r.into(),
            None => fin + " ",
        };
    }
    p.extend(nuevos);
}

fn limpiar(p: &mut Vec<Tramo>) {
    let mut r: Vec<Tramo> = vec![];
    for mut t in p.drain(..) {
        t.texto = t.texto.split_inclusive(char::is_whitespace).map(|w| w.replace(char::is_whitespace, " ")).filter(|w| !w.is_empty()).collect();
        while t.texto.contains("  ") {
            t.texto = t.texto.replace("  ", " ");
        }
        match r.last_mut() {
            Some(u) if (u.negrita, u.cursiva) == (t.negrita, t.cursiva) => u.texto += &t.texto,
            _ => r.push(t),
        }
    }
    *p = r;
}

// ── De HTML a bloques ─────────────────────────────────────────────────────────

/// Cambia las entidades de HTML por su letra, dejando las cinco de XML.
pub fn entidades(s: &str) -> String {
    let mut r = String::with_capacity(s.len());
    let mut resto = s;
    while let Some(i) = resto.find('&') {
        r.push_str(&resto[..i]);
        resto = &resto[i..];
        let fin = resto.char_indices().take(12).find(|c| c.1 == ';').map(|c| c.0);
        let c = fin.and_then(|f| {
            let n = &resto[1..f];
            if matches!(n, "amp" | "lt" | "gt" | "quot" | "apos") {
                return None;
            }
            if let Some(x) = n.strip_prefix('#') {
                let v = x.strip_prefix(['x', 'X']).map_or_else(|| x.parse().ok(), |h| u32::from_str_radix(h, 16).ok())?;
                return (v != 38 && v != 60).then(|| char::from_u32(v)).flatten();
            }
            const T: &[(&str, char)] = &[
                ("nbsp", '\u{a0}'), ("aacute", 'á'), ("eacute", 'é'), ("iacute", 'í'), ("oacute", 'ó'), ("uacute", 'ú'),
                ("Aacute", 'Á'), ("Eacute", 'É'), ("Iacute", 'Í'), ("Oacute", 'Ó'), ("Uacute", 'Ú'), ("ntilde", 'ñ'), ("Ntilde", 'Ñ'),
                ("uuml", 'ü'), ("Uuml", 'Ü'), ("iquest", '¿'), ("iexcl", '¡'), ("laquo", '«'), ("raquo", '»'), ("mdash", '—'), ("ndash", '–'),
                ("hellip", '…'), ("ldquo", '“'), ("rdquo", '”'), ("lsquo", '‘'), ("rsquo", '’'), ("copy", '©'), ("deg", '°'), ("euro", '€'),
                ("middot", '·'), ("bull", '•'), ("shy", '\u{ad}'), ("times", '×'), ("ordm", 'º'), ("ordf", 'ª'), ("ccedil", 'ç'), ("egrave", 'è'), ("agrave", 'à'),
            ];
            T.iter().find(|t| t.0 == n).map(|t| t.1)
        });
        match (c, fin) {
            (Some(c), Some(f)) => {
                r.push(c);
                resto = &resto[f + 1..];
            }
            _ => {
                r.push('&');
                resto = &resto[1..];
            }
        }
    }
    r + resto
}

fn atributo(tag: &str, n: &str) -> Option<String> {
    let i = tag.find(&format!(" {n}="))? + n.len() + 2;
    let c = tag[i..].chars().next()?;
    (c == '"' || c == '\'').then(|| tag[i + 1..].split(c).next().unwrap_or("").to_string())
}

/// Lector tolerante: a diferencia de un XML estricto, no se rinde con páginas mal escritas.
pub fn de_html(h: &str, imagen: &mut dyn FnMut(&str) -> Option<Vec<u8>>) -> Vec<Bloque> {
    let h = entidades(h);
    let cuerpo = h.find("<body").map_or(&h[..], |i| &h[i..]);
    let mut v: Vec<Bloque> = vec![];
    let mut p: Vec<Tramo> = vec![];
    let (mut neg, mut cur, mut titulo, mut punto) = (0i32, 0i32, 0u8, false);
    fn cerrar(v: &mut Vec<Bloque>, p: &mut Vec<Tramo>, titulo: u8, punto: bool) {
        limpiar(p);
        if let Some(t) = p.first_mut() {
            t.texto = t.texto.trim_start().into();
        }
        if p.iter().any(|t| !t.texto.trim().is_empty()) {
            let t = std::mem::take(p);
            v.push(match (titulo, punto) {
                (0, false) => Bloque::Parrafo(t),
                (0, true) => Bloque::Punto(t),
                (n, _) => Bloque::Titulo(n, t.iter().map(|t| t.texto.as_str()).collect::<String>().trim().into()),
            });
        }
        p.clear();
    }
    let mut resto = cuerpo;
    while !resto.is_empty() {
        let i = resto.find('<').unwrap_or(resto.len());
        if i > 0 {
            let t = resto[..i].replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&");
            p.push(Tramo { texto: t, negrita: neg > 0, cursiva: cur > 0 });
            resto = &resto[i..];
            continue;
        }
        if resto.starts_with("<!--") {
            resto = resto.find("-->").map_or("", |j| &resto[j + 3..]);
            continue;
        }
        let j = resto.find('>').unwrap_or(resto.len() - 1);
        let tag = &resto[1..j];
        resto = &resto[j + 1..];
        let (fin, t) = tag.strip_prefix('/').map_or((false, tag), |t| (true, t));
        let n = t.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_ascii_lowercase();
        let d = if fin { -1 } else { 1 };
        match n.as_str() {
            "script" | "style" if !fin && !tag.ends_with('/') => {
                resto = resto.find(&format!("</{n}")).map_or("", |j| &resto[j..]);
            }
            "b" | "strong" => neg = (neg + d).max(0),
            "i" | "em" => cur = (cur + d).max(0),
            "br" => p.push(Tramo { texto: " ".into(), negrita: false, cursiva: false }),
            "img" | "image" => {
                cerrar(&mut v, &mut p, titulo, punto);
                if let Some(b) = atributo(tag, "src").or_else(|| atributo(tag, "xlink:href")).and_then(|s| imagen(&s)) {
                    v.push(Bloque::Imagen(b, 0.8));
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "div" | "li" | "blockquote" | "section" | "article"
            | "tr" | "table" | "ul" | "ol" | "pre" | "figure" | "figcaption" | "dt" | "dd" | "hr" | "body" => {
                cerrar(&mut v, &mut p, titulo, punto);
                titulo = if n.len() == 2 && n.starts_with('h') && n != "hr" && !fin { (n.as_bytes()[1] - b'0').min(3) } else { 0 };
                punto = if n == "li" { !fin } else { punto && n == "p" };
            }
            "td" | "th" if fin => p.push(Tramo { texto: "  ".into(), negrita: false, cursiva: false }),
            _ => {}
        }
    }
    cerrar(&mut v, &mut p, titulo, punto);
    v
}

// ── De bloques a cada formato ─────────────────────────────────────────────────

fn plano(p: &[Tramo]) -> String {
    p.iter().map(|t| t.texto.as_str()).collect::<String>().trim().to_string()
}

pub fn a_txt(v: &[Bloque]) -> String {
    let mut s = String::new();
    for b in v {
        let _ = match b {
            Bloque::Titulo(_, t) => write!(s, "{t}\n\n"),
            Bloque::Parrafo(p) => write!(s, "{}\n\n", plano(p)),
            Bloque::Punto(p) => writeln!(s, "• {}", plano(p)),
            _ => Ok(()),
        };
    }
    s.trim_end().to_string() + "\n"
}

fn con_marcas(p: &[Tramo], f: impl Fn(&Tramo, &str) -> String) -> String {
    p.iter().map(|t| {
        // Los espacios quedan fuera de la marca: «**hola **» no es Markdown válido.
        let m = t.texto.trim();
        if m.is_empty() {
            return t.texto.clone();
        }
        let i = t.texto.find(m).unwrap();
        format!("{}{}{}", &t.texto[..i], f(t, m), &t.texto[i + m.len()..])
    }).collect::<String>().trim().to_string()
}

/// Devuelve el texto y las imágenes que van al lado, con su nombre.
fn a_md(v: &[Bloque], carpeta: &str) -> (String, Vec<(String, Vec<u8>)>) {
    let (mut s, mut im) = (String::new(), vec![]);
    let fmt = |p: &[Tramo]| con_marcas(p, |t, m| {
        let x = match (t.negrita, t.cursiva) { (true, true) => "***", (true, _) => "**", (_, true) => "*", _ => "" };
        format!("{x}{}{x}", m.replace('*', "\\*"))
    });
    for b in v {
        let _ = match b {
            Bloque::Titulo(n, t) => write!(s, "{} {t}\n\n", "#".repeat(*n as usize)),
            Bloque::Parrafo(p) => write!(s, "{}\n\n", fmt(p)),
            Bloque::Punto(p) => writeln!(s, "- {}", fmt(p)),
            Bloque::Imagen(d, _) => {
                let n = format!("imagen-{}.{}", im.len() + 1, ext(d));
                let r = write!(s, "![](<{carpeta}/{n}>)\n\n");
                im.push((n, d.clone()));
                r
            }
            Bloque::Pagina => Ok(()),
        };
    }
    (s.trim_end().to_string() + "\n", im)
}

fn ext(d: &[u8]) -> &'static str {
    match image::guess_format(d) {
        Ok(image::ImageFormat::Jpeg) => "jpg",
        Ok(image::ImageFormat::Gif) => "gif",
        Ok(image::ImageFormat::WebP) => "webp",
        _ => "png",
    }
}
fn mime(d: &[u8]) -> &'static str {
    match ext(d) { "jpg" => "image/jpeg", "gif" => "image/gif", "webp" => "image/webp", _ => "image/png" }
}

pub fn escapar(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect::<String>()
        .replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn cuerpo_html(v: &[Bloque], mut imagen: impl FnMut(&[u8]) -> String) -> String {
    let fmt = |p: &[Tramo]| con_marcas(p, |t, m| {
        let mut x = escapar(m);
        if t.cursiva { x = format!("<em>{x}</em>") }
        if t.negrita { x = format!("<strong>{x}</strong>") }
        x
    });
    let (mut s, mut lista) = (String::new(), false);
    for b in v {
        let punto = matches!(b, Bloque::Punto(_));
        if punto != lista {
            s += if punto { "<ul>\n" } else { "</ul>\n" };
            lista = punto;
        }
        let _ = match b {
            Bloque::Titulo(n, t) => writeln!(s, "<h{n}>{}</h{n}>", escapar(t)),
            Bloque::Parrafo(p) => writeln!(s, "<p>{}</p>", fmt(p)),
            Bloque::Punto(p) => writeln!(s, "<li>{}</li>", fmt(p)),
            Bloque::Imagen(d, k) => writeln!(s, "<p><img src=\"{}\" alt=\"\" style=\"width:{:.0}%\"/></p>", imagen(d), k * 100.0),
            Bloque::Pagina => Ok(()),
        };
    }
    if lista {
        s += "</ul>\n";
    }
    s
}

fn base64(d: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    d.chunks(3).flat_map(|c| {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        (0..4).map(move |i| if i > c.len() { '=' } else { A[(n >> (18 - 6 * i) & 63) as usize] as char })
    }).collect()
}

/// Página web en un solo archivo, con las imágenes adentro.
pub fn a_html(v: &[Bloque], titulo: &str) -> String {
    format!(
        "<!DOCTYPE html>\n<html lang=\"es\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{}</title>\n<style>body{{max-width:42rem;margin:3rem auto;padding:0 1.2rem;font:1.1rem/1.65 Georgia,serif;color:#222}}h1,h2,h3{{line-height:1.25}}img{{max-width:100%}}</style>\n</head>\n<body>\n{}</body>\n</html>\n",
        escapar(titulo),
        cuerpo_html(v, |d| format!("data:{};base64,{}", mime(d), base64(d)))
    )
}

struct Paquete(zip::ZipWriter<Cursor<Vec<u8>>>);
impl Paquete {
    fn nuevo() -> Self {
        Self(zip::ZipWriter::new(Cursor::new(vec![])))
    }
    fn meter(&mut self, n: &str, d: &[u8], comprimir: bool) -> Result<()> {
        let m = if comprimir { zip::CompressionMethod::Deflated } else { zip::CompressionMethod::Stored };
        self.0.start_file(n, SimpleFileOptions::default().compression_method(m))?;
        Ok(self.0.write_all(d)?)
    }
    fn cerrar(self) -> Result<Vec<u8>> {
        Ok(self.0.finish()?.into_inner())
    }
}

/// EPUB 3: un capítulo por cada título principal, para que el teléfono arme bien el índice.
pub fn a_epub(v: &[Bloque], titulo: &str, autor: &str) -> Result<Vec<u8>> {
    // El nivel que más se repite entre los altos: un título de portada solo no reparte capítulos.
    let niveles: Vec<u8> = v.iter().filter_map(|b| if let Bloque::Titulo(n, _) = b { Some(*n) } else { None }).collect();
    let corte = (1..=3).find(|n| niveles.iter().filter(|x| *x == n).count() > 1).or(niveles.iter().copied().min()).unwrap_or(1);
    let mut caps: Vec<(String, Vec<Bloque>)> = vec![];
    for b in v.iter().filter(|b| **b != Bloque::Pagina) {
        match b {
            Bloque::Titulo(n, t) if *n <= corte => caps.push((t.clone(), vec![b.clone()])),
            _ => {
                if caps.is_empty() {
                    caps.push((titulo.into(), vec![]));
                }
                caps.last_mut().unwrap().1.push(b.clone());
            }
        }
    }
    ensure!(!caps.is_empty(), "No hay texto para convertir. Si es un escaneado, pásale OCR primero");
    let mut z = Paquete::nuevo();
    z.meter("mimetype", b"application/epub+zip", false)?;
    z.meter("META-INF/container.xml", br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="libro.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#, true)?;
    let (mut items, mut orden, mut nav) = (String::new(), String::new(), String::new());
    let mut ims: Vec<Vec<u8>> = vec![];
    for (i, (t, bl)) in caps.iter().enumerate() {
        let c = cuerpo_html(bl, |d| {
            ims.push(d.to_vec());
            format!("imagen-{}.{}", ims.len(), ext(d))
        });
        z.meter(&format!("cap-{i}.xhtml"), format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"es\"><head><title>{}</title><style>img{{max-width:100%}}</style></head><body>\n{c}</body></html>", escapar(t)).as_bytes(), true)?;
        let _ = write!(items, "<item id=\"c{i}\" href=\"cap-{i}.xhtml\" media-type=\"application/xhtml+xml\"/>");
        let _ = write!(orden, "<itemref idref=\"c{i}\"/>");
        let _ = write!(nav, "<li><a href=\"cap-{i}.xhtml\">{}</a></li>", escapar(t));
    }
    for (i, d) in ims.iter().enumerate() {
        let n = format!("imagen-{}.{}", i + 1, ext(d));
        z.meter(&n, d, false)?;
        let _ = write!(items, "<item id=\"i{i}\" href=\"{n}\" media-type=\"{}\"/>", mime(d));
    }
    z.meter("indice.xhtml", format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><head><title>Índice</title></head><body><nav epub:type=\"toc\"><ol>{nav}</ol></nav></body></html>").as_bytes(), true)?;
    let quien = if autor.is_empty() { String::new() } else { format!("<dc:creator>{}</dc:creator>", escapar(autor)) };
    z.meter("libro.opf", format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"id\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"id\">folio-{}</dc:identifier><dc:title>{}</dc:title>{quien}<dc:language>es</dc:language><meta property=\"dcterms:modified\">2027-01-01T00:00:00Z</meta></metadata><manifest><item id=\"nav\" href=\"indice.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>{items}</manifest><spine>{orden}</spine></package>", huella(titulo.as_bytes()), escapar(titulo)).as_bytes(), true)?;
    z.cerrar()
}

pub fn huella(d: &[u8]) -> String {
    use std::hash::{DefaultHasher, Hasher};
    let mut h = DefaultHasher::new();
    h.write(d);
    format!("{:016x}", h.finish())
}

/// Documento de Word con títulos reales, negritas, listas e imágenes.
pub fn a_docx(v: &[Bloque], titulo: &str, autor: &str) -> Result<Vec<u8>> {
    let (mut c, mut rels, mut ims) = (String::new(), String::new(), vec![]);
    let tramo = |t: &Tramo| format!(
        "<w:r><w:rPr>{}{}</w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>",
        if t.negrita { "<w:b/>" } else { "" }, if t.cursiva { "<w:i/>" } else { "" }, escapar(&t.texto)
    );
    let mut salto = false;
    for b in v {
        let antes = if std::mem::take(&mut salto) { "<w:pageBreakBefore/>" } else { "" };
        let _ = match b {
            Bloque::Titulo(n, t) => write!(c, "<w:p><w:pPr><w:pStyle w:val=\"Titulo{n}\"/>{antes}</w:pPr><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>", escapar(t)),
            Bloque::Parrafo(p) => write!(c, "<w:p><w:pPr>{antes}</w:pPr>{}</w:p>", p.iter().map(tramo).collect::<String>()),
            Bloque::Punto(p) => write!(c, "<w:p><w:pPr>{antes}<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr></w:pPr>{}</w:p>", p.iter().map(tramo).collect::<String>()),
            Bloque::Pagina => { salto = true; Ok(()) }
            Bloque::Imagen(d, k) => {
                let Ok((w, h)) = crate::editar::medidas(d) else { continue };
                ims.push(d);
                let n = ims.len();
                // 6,5 pulgadas útiles de ancho y 8,5 de alto; 914400 unidades por pulgada
                let an = (k * 1.2).min(1.0) * 6.5;
                let an = an.min(8.5 * w / h);
                let (cx, cy) = ((an * 914400.0) as u64, (an * h / w * 914400.0) as u64);
                let _ = write!(rels, "<Relationship Id=\"im{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/imagen{n}.{}\"/>", ext(d));
                write!(c, "<w:p><w:pPr>{antes}</w:pPr><w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{n}\" name=\"Imagen {n}\"/><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"{n}\" name=\"Imagen {n}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"im{n}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>")
            }
        };
    }
    const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
    const X: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
    let estilos: String = [(1, 36), (2, 28), (3, 24)].iter().map(|(n, t)| format!(
        "<w:style w:type=\"paragraph\" w:styleId=\"Titulo{n}\"><w:name w:val=\"heading {n}\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before=\"280\" w:after=\"100\"/><w:outlineLvl w:val=\"{}\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"{t}\"/></w:rPr></w:style>", n - 1)).collect();
    let mut z = Paquete::nuevo();
    let mut meter = |n: &str, s: String| z.meter(n, (X.to_string() + &s).as_bytes(), true);
    meter("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpg\" ContentType=\"image/jpeg\"/><Default Extension=\"gif\" ContentType=\"image/gif\"/><Default Extension=\"webp\" ContentType=\"image/webp\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/><Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/><Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/></Types>".into())?;
    meter("_rels/.rels", "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"r1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/><Relationship Id=\"r2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/></Relationships>".into())?;
    meter("docProps/core.xml", format!("<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>{}</dc:title><dc:creator>{}</dc:creator></cp:coreProperties>", escapar(titulo), escapar(autor)))?;
    meter("word/_rels/document.xml.rels", format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"s1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/><Relationship Id=\"n1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering\" Target=\"numbering.xml\"/>{rels}</Relationships>"))?;
    meter("word/styles.xml", format!("<w:styles {W}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Liberation Serif\" w:hAnsi=\"Liberation Serif\" w:cs=\"Liberation Serif\"/><w:sz w:val=\"22\"/><w:lang w:val=\"es\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"140\" w:line=\"276\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>{estilos}</w:styles>"))?;
    meter("word/numbering.xml", format!("<w:numbering {W}><w:abstractNum w:abstractNumId=\"0\"><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"•\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"500\" w:hanging=\"260\"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num></w:numbering>"))?;
    meter("word/document.xml", format!("<w:document {W} xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><w:body>{c}<w:sectPr><w:pgSz w:w=\"12240\" w:h=\"15840\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"))?;
    for (i, d) in ims.iter().enumerate() {
        z.meter(&format!("word/media/imagen{}.{}", i + 1, ext(d)), d, false)?;
    }
    z.cerrar()
}

// ── Todo junto ────────────────────────────────────────────────────────────────

fn escribir(v: &[Bloque], f: Formato, destino: &Path, titulo: &str, autor: &str) -> Result<()> {
    let datos = match f {
        Formato::Texto => a_txt(v).into_bytes(),
        Formato::Html => a_html(v, titulo).into_bytes(),
        Formato::Word => a_docx(v, titulo, autor)?,
        Formato::Epub => a_epub(v, titulo, autor)?,
        Formato::Markdown => {
            let carpeta = destino.with_extension("").file_name().unwrap_or_default().to_string_lossy().into_owned() + "-imagenes";
            let (s, im) = a_md(v, &carpeta);
            if !im.is_empty() {
                let dir = destino.with_file_name(&carpeta);
                std::fs::create_dir_all(&dir)?;
                for (n, d) in im {
                    std::fs::write(dir.join(n), d)?;
                }
            }
            s.into_bytes()
        }
        _ => bail!("Ese formato no sale de texto"),
    };
    crate::escribir_seguro(destino, &datos)
}

/// Convierte un PDF. Con imágenes crea un archivo por página: nombre-1.png, nombre-2.png…
/// Devuelve el primer archivo creado.
pub fn de_pdf(d: &Documento, f: Formato, destino: &Path, paginas: &[usize]) -> Result<PathBuf> {
    if matches!(f, Formato::Png | Formato::Jpg) {
        let base = destino.with_extension("").to_string_lossy().into_owned();
        let mut primero = None;
        for i in paginas {
            let m = d.dibujar(*i, 200.0 / 72.0, Tono::Papel)?;
            let r = if paginas.len() == 1 { destino.to_path_buf() } else { PathBuf::from(format!("{base}-{}.{}", i + 1, f.extension())) };
            crate::escribir_seguro(&r, &if f == Formato::Png { m.png()? } else { m.jpeg(90)? })?;
            primero.get_or_insert(r);
        }
        return primero.context("No hay páginas");
    }
    if f == Formato::Pdf {
        crate::escribir_seguro(destino, &d.bytes())?;
        return Ok(destino.into());
    }
    let v = bloques_de_pdf(d, paginas, f != Formato::Texto)?;
    ensure!(
        v.iter().any(|b| matches!(b, Bloque::Titulo(..) | Bloque::Parrafo(_) | Bloque::Punto(_))),
        "Este PDF no tiene texto: parece escaneado. Pásale OCR primero"
    );
    escribir(&v, f, destino, &titulo_de(d), &d.meta("Author"))?;
    Ok(destino.into())
}

pub fn titulo_de(d: &Documento) -> String {
    let t = d.meta("Title");
    if t.is_empty() {
        d.ruta.as_ref().and_then(|r| r.file_stem()).map_or("Documento".into(), |s| s.to_string_lossy().into_owned())
    } else {
        t
    }
}

pub fn de_epub(l: &mut Libro, f: Formato, destino: &Path) -> Result<PathBuf> {
    let mut v = vec![];
    for i in 0..l.capitulos.len() {
        if i > 0 {
            v.push(Bloque::Pagina);
        }
        v.extend(l.bloques(i)?);
    }
    if f == Formato::Pdf {
        // De EPUB a PDF se pasa por Word: LibreOffice reparte el texto en páginas.
        let tmp = temporal()?;
        let docx = tmp.0.join("libro.docx");
        std::fs::write(&docx, a_docx(&v, &l.titulo, &l.autor)?)?;
        crate::escribir_seguro(destino, &std::fs::read(oficina_a_pdf(&docx, &tmp.0)?)?)?;
    } else {
        escribir(&v, f, destino, &l.titulo, &l.autor)?;
    }
    Ok(destino.into())
}

/// Carpeta propia que se borra al terminar.
pub struct Temporal(pub PathBuf);
impl Drop for Temporal {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
pub fn temporal() -> Result<Temporal> {
    use std::os::unix::fs::DirBuilderExt;
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    let d = std::env::temp_dir().join(format!("folio-{}-{t}", std::process::id()));
    std::fs::DirBuilder::new().mode(0o700).create(&d)?;
    Ok(Temporal(d))
}

/// Word, LibreOffice, hojas de cálculo, presentaciones, HTML o texto a PDF, con LibreOffice.
pub fn oficina_a_pdf(archivo: &Path, salida: &Path) -> Result<PathBuf> {
    // Perfil aparte: funciona aunque LibreOffice ya esté abierto.
    let perfil = temporal()?;
    let s = std::process::Command::new("soffice")
        .arg(format!("-env:UserInstallation=file://{}", perfil.0.display()))
        .args(["--headless", "--norestore", "--convert-to", "pdf", "--outdir"]).arg(salida).arg(archivo)
        .output().context("Para abrir este archivo falta LibreOffice. Instálalo con: sudo apt install libreoffice")?;
    let r = salida.join(archivo.file_stem().context("Archivo sin nombre")?).with_extension("pdf");
    ensure!(r.exists(), "LibreOffice no pudo convertir el archivo. {}", String::from_utf8_lossy(&s.stderr).lines().next().unwrap_or(""));
    Ok(r)
}
