//! Leer libros EPUB: capítulos en orden, índice, portada y recursos.

use crate::convertir::{Bloque, de_html, entidades};
use anyhow::{Context, Result, ensure};
use roxmltree::{Document, Node, ParsingOptions};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::Path;
use zip::ZipArchive;

/// Ningún recurso sano de un libro pasa de esto; protege de archivos comprimidos maliciosos.
const TOPE: u64 = 200 << 20;

#[derive(Clone, Debug, PartialEq)]
pub struct Capitulo {
    /// Ruta dentro del EPUB.
    pub ruta: String,
    pub titulo: String,
}

pub struct Libro {
    zip: ZipArchive<Cursor<Vec<u8>>>,
    pub titulo: String,
    pub autor: String,
    pub capitulos: Vec<Capitulo>,
    /// (título, ruta con posible #ancla, nivel)
    pub indice: Vec<(String, String, usize)>,
    portada: Option<String>,
}

fn xml(s: &str) -> Result<Document<'_>> {
    Ok(Document::parse_with_options(s, ParsingOptions { allow_dtd: true, ..Default::default() })?)
}
fn hijo<'a>(n: Node<'a, 'a>, t: &str) -> Option<Node<'a, 'a>> {
    n.descendants().find(|x| x.tag_name().name() == t)
}

/// Resuelve `href` respecto al archivo `base`, sin salir nunca del libro.
pub fn unir_ruta(base: &str, href: &str) -> String {
    let href = descodificar(href);
    let mut v: Vec<&str> = if href.starts_with('/') { vec![] } else { base.split('/').collect() };
    v.pop();
    for p in href.split('/') {
        match p {
            "" | "." => {}
            ".." => drop(v.pop()),
            p => v.push(p),
        }
    }
    v.join("/")
}

pub fn descodificar(s: &str) -> String {
    let b = s.as_bytes();
    let mut v = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        match hex {
            Some(h) => (v.push(h), i += 3).1,
            None => (v.push(b[i]), i += 1).1,
        }
    }
    String::from_utf8_lossy(&v).into_owned()
}

impl Libro {
    pub fn abrir(ruta: &Path) -> Result<Self> {
        let mut zip = ZipArchive::new(Cursor::new(std::fs::read(ruta)?)).context("El archivo no es un EPUB válido")?;
        ensure!(zip.index_for_name("META-INF/encryption.xml").is_none() || !protegido(&mut zip), "Este libro tiene protección DRM y no se puede abrir");
        let cont = leer(&mut zip, "META-INF/container.xml").context("El EPUB no dice dónde está su contenido")?;
        let opf = hijo(xml(&cont)?.root(), "rootfile").and_then(|n| n.attribute("full-path")).context("EPUB sin contenido")?.to_string();
        let pkg = leer(&mut zip, &opf)?;
        let d = xml(&pkg)?;
        let txt = |t: &str| hijo(d.root(), t).and_then(|n| n.text()).unwrap_or("").trim().to_string();
        let mut items: HashMap<&str, (String, &str)> = HashMap::new();
        let (mut nav, mut ncx, mut portada) = (None, None, None);
        for n in d.descendants().filter(|n| n.tag_name().name() == "item") {
            let (Some(id), Some(h)) = (n.attribute("id"), n.attribute("href")) else { continue };
            let (r, mime) = (unir_ruta(&opf, h), n.attribute("media-type").unwrap_or(""));
            let p = n.attribute("properties").unwrap_or("");
            if p.split(' ').any(|p| p == "nav") {
                nav = Some(r.clone());
            }
            if mime == "application/x-dtbncx+xml" {
                ncx = Some(r.clone());
            }
            if p.contains("cover-image") || (portada.is_none() && mime.starts_with("image/") && id.to_lowercase().contains("cover")) {
                portada = Some(r.clone());
            }
            items.insert(id, (r, mime));
        }
        if let Some(c) = d.descendants().find(|n| n.attribute("name") == Some("cover")).and_then(|n| n.attribute("content"))
            && let Some((r, m)) = items.get(c)
            && m.starts_with("image/")
        {
            portada = Some(r.clone());
        }
        let capitulos: Vec<Capitulo> = d.descendants().filter(|n| n.tag_name().name() == "itemref")
            .filter_map(|n| items.get(n.attribute("idref")?))
            .filter(|(r, _)| zip.index_for_name(r).is_some())
            .map(|(r, _)| Capitulo { ruta: r.clone(), titulo: String::new() }).collect();
        ensure!(!capitulos.is_empty(), "El libro no tiene capítulos");
        let (titulo, autor) = (txt("title"), txt("creator"));
        let mut l = Self { zip, titulo, autor, capitulos, indice: vec![], portada };
        // Un índice dañado no impide leer: se arma uno con los capítulos.
        l.indice = nav.and_then(|r| l.leer_nav(&r).ok()).filter(|v| !v.is_empty())
            .or_else(|| ncx.and_then(|r| l.leer_ncx(&r).ok()).filter(|v| !v.is_empty()))
            .unwrap_or_else(|| l.capitulos.iter().enumerate().map(|(i, c)| (format!("Parte {}", i + 1), c.ruta.clone(), 0)).collect());
        for c in &mut l.capitulos {
            if let Some(i) = l.indice.iter().find(|i| i.1.split('#').next() == Some(&c.ruta)) {
                c.titulo = i.0.clone();
            }
        }
        if l.titulo.is_empty() {
            l.titulo = ruta.file_stem().unwrap_or_default().to_string_lossy().into();
        }
        Ok(l)
    }

    fn leer_nav(&mut self, r: &str) -> Result<Vec<(String, String, usize)>> {
        let s = entidades(&leer(&mut self.zip, r)?);
        let d = xml(&s)?;
        let nav = d.descendants().filter(|n| n.tag_name().name() == "nav")
            .max_by_key(|n| n.attributes().any(|a| a.name() == "type" && a.value() == "toc")).context("sin índice")?;
        Ok(nav.descendants().filter(|n| n.tag_name().name() == "a").filter_map(|n| {
            let t = n.descendants().filter_map(|x| x.is_text().then(|| x.text()).flatten()).collect::<String>();
            let nivel = n.ancestors().filter(|x| x.tag_name().name() == "ol").count().saturating_sub(1);
            Some((juntar(&t), con_ancla(r, n.attribute("href")?), nivel))
        }).collect())
    }

    fn leer_ncx(&mut self, r: &str) -> Result<Vec<(String, String, usize)>> {
        let s = leer(&mut self.zip, r)?;
        let d = xml(&s)?;
        Ok(d.descendants().filter(|n| n.tag_name().name() == "navPoint").filter_map(|n| {
            let nivel = n.ancestors().filter(|x| x.tag_name().name() == "navPoint").count() - 1;
            Some((juntar(hijo(n, "text")?.text()?), con_ancla(r, hijo(n, "content")?.attribute("src")?), nivel))
        }).collect())
    }

    pub fn recurso(&mut self, ruta: &str) -> Result<Vec<u8>> {
        bytes(&mut self.zip, ruta)
    }
    pub fn portada(&mut self) -> Option<Vec<u8>> {
        let r = self.portada.clone()?;
        self.recurso(&r).ok()
    }
    pub fn capitulo_de(&self, ruta: &str) -> Option<usize> {
        let r = ruta.split('#').next()?;
        self.capitulos.iter().position(|c| c.ruta == r)
    }
    pub fn bloques(&mut self, i: usize) -> Result<Vec<Bloque>> {
        let r = self.capitulos[i].ruta.clone();
        let h = leer(&mut self.zip, &r)?;
        Ok(de_html(&h, &mut |src| self.recurso(&unir_ruta(&r, src)).ok()))
    }
    pub fn texto(&mut self, i: usize) -> Result<String> {
        let r = self.capitulos[i].ruta.clone();
        let h = leer(&mut self.zip, &r)?;
        Ok(crate::convertir::a_txt(&de_html(&h, &mut |_| None)))
    }
}

fn con_ancla(base: &str, h: &str) -> String {
    match h.split_once('#') {
        Some((r, a)) => format!("{}#{a}", if r.is_empty() { base.to_string() } else { unir_ruta(base, r) }),
        None => unir_ruta(base, h),
    }
}
fn juntar(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
/// Las letras "ofuscadas" no son DRM; cualquier otro cifrado sí.
fn protegido(z: &mut ZipArchive<Cursor<Vec<u8>>>) -> bool {
    leer(z, "META-INF/encryption.xml").is_ok_and(|s| {
        s.matches("EncryptionMethod").count() > 0
            && s.split("Algorithm=\"").skip(1).any(|a| !a.starts_with("http://www.idpf.org/2008/embedding") && !a.starts_with("http://ns.adobe.com/pdf/enc#RC"))
    })
}
pub(crate) fn bytes(z: &mut ZipArchive<Cursor<Vec<u8>>>, ruta: &str) -> Result<Vec<u8>> {
    let mut v = vec![];
    z.by_name(ruta).with_context(|| format!("Falta {ruta} en el archivo"))?.take(TOPE).read_to_end(&mut v)?;
    Ok(v)
}
pub(crate) fn leer(z: &mut ZipArchive<Cursor<Vec<u8>>>, ruta: &str) -> Result<String> {
    Ok(String::from_utf8_lossy(&bytes(z, ruta)?).trim_start_matches('\u{feff}').to_string())
}
