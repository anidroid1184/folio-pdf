//! Abrir, dibujar, leer y guardar un PDF.
//!
//! Hacia afuera todo se mide en puntos desde la esquina superior izquierda de la página tal como
//! se ve (con su rotación aplicada). La conversión al sistema interno del PDF ocurre aquí.

use crate::ffi::{self, Api, Escritor, Matriz, Ptr, RectF, api, leer_ancho};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::ffi::{CString, c_int, c_ulong, c_void};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn de_puntos(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        Self { x: x0.min(x1), y: y0.min(y1), w: (x1 - x0).abs(), h: (y1 - y0).abs() }
    }
    pub fn derecha(&self) -> f32 {
        self.x + self.w
    }
    pub fn abajo(&self) -> f32 {
        self.y + self.h
    }
    pub fn contiene(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.derecha() && y >= self.y && y <= self.abajo()
    }
    pub fn unir(&self, o: &Rect) -> Rect {
        if self.w == 0.0 && self.h == 0.0 {
            return *o;
        }
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect { x, y, w: self.derecha().max(o.derecha()) - x, h: self.abajo().max(o.abajo()) - y }
    }
    pub fn crecer(&self, d: f32) -> Rect {
        Rect { x: self.x - d, y: self.y - d, w: self.w + 2.0 * d, h: self.h + 2.0 * d }
    }
}

/// Una letra de la página, en orden de lectura del PDF.
#[derive(Clone, Copy, Debug)]
pub struct Letra {
    pub c: char,
    pub r: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entrada {
    pub titulo: String,
    pub pagina: Option<usize>,
    pub nivel: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Enlace {
    Pagina(usize),
    Web(String),
}

#[derive(Clone, Debug)]
pub struct Hallazgo {
    pub pagina: usize,
    pub zonas: Vec<Rect>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tono {
    #[default]
    Papel,
    Sepia,
    Noche,
}

/// Imagen en memoria: RGBA, 4 bytes por píxel, sin relleno entre filas.
#[derive(Clone, Debug)]
pub struct Mapa {
    pub ancho: usize,
    pub alto: usize,
    pub rgba: Vec<u8>,
}

impl Mapa {
    pub fn png(&self) -> Result<Vec<u8>> {
        let mut v = std::io::Cursor::new(vec![]);
        image::write_buffer_with_format(
            &mut v, &self.rgba, self.ancho as u32, self.alto as u32,
            image::ExtendedColorType::Rgba8, image::ImageFormat::Png,
        )?;
        Ok(v.into_inner())
    }
    pub fn jpeg(&self, calidad: u8) -> Result<Vec<u8>> {
        let rgb: Vec<u8> = self.rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
        let mut v = vec![];
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut v, calidad)
            .encode(&rgb, self.ancho as u32, self.alto as u32, image::ExtendedColorType::Rgb8)?;
        Ok(v)
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct PideClave;
impl std::fmt::Display for PideClave {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("El documento está protegido con contraseña")
    }
}
impl std::error::Error for PideClave {}

/// Tope del historial de deshacer, para que un PDF pesado no se coma la memoria.
const TOPE_HISTORIAL: usize = 400 << 20;

pub struct Documento {
    pub(crate) api: &'static Api,
    pub(crate) doc: Ptr,
    /// Bytes vivos: PDFium los lee mientras el documento esté abierto.
    datos: Arc<Vec<u8>>,
    clave: Option<CString>,
    pub ruta: Option<PathBuf>,
    atras: Vec<Arc<Vec<u8>>>,
    adelante: Vec<Arc<Vec<u8>>>,
    guardado: Arc<Vec<u8>>,
}

pub(crate) struct Pagina {
    api: &'static Api,
    pub p: Ptr,
}
impl Drop for Pagina {
    fn drop(&mut self) {
        unsafe { (self.api.FPDF_ClosePage)(self.p) }
    }
}
pub(crate) struct Texto {
    api: &'static Api,
    pub t: Ptr,
}
impl Drop for Texto {
    fn drop(&mut self) {
        unsafe { (self.api.FPDFText_ClosePage)(self.t) }
    }
}

/// Paso entre el sistema del PDF y el que se ve. Siempre es una afín sin inclinación.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Paso {
    m: [f64; 6],
}
impl Paso {
    pub fn ver(&self, x: f32, y: f32) -> (f32, f32) {
        let (x, y, m) = (x as f64, y as f64, &self.m);
        ((m[0] * x + m[2] * y + m[4]) as f32, (m[1] * x + m[3] * y + m[5]) as f32)
    }
    pub fn pdf(&self, x: f32, y: f32) -> (f32, f32) {
        let m = &self.m;
        let det = m[0] * m[3] - m[1] * m[2];
        let (dx, dy) = (x as f64 - m[4], y as f64 - m[5]);
        (((m[3] * dx - m[2] * dy) / det) as f32, ((m[0] * dy - m[1] * dx) / det) as f32)
    }
    pub fn ver_rect(&self, l: f32, b: f32, r: f32, t: f32) -> Rect {
        let (x0, y0) = self.ver(l, b);
        let (x1, y1) = self.ver(r, t);
        Rect::de_puntos(x0, y0, x1, y1)
    }
    /// (izquierda, abajo, derecha, arriba) en el sistema del PDF.
    pub fn pdf_rect(&self, r: &Rect) -> (f32, f32, f32, f32) {
        let (x0, y0) = self.pdf(r.x, r.y);
        let (x1, y1) = self.pdf(r.derecha(), r.abajo());
        (x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1))
    }
    /// Matriz que coloca el cuadro unidad del PDF (imágenes) sobre `r` tal como se ve.
    pub fn colocar(&self, r: &Rect) -> Matriz {
        let o = self.pdf(r.x, r.abajo());
        let u = self.pdf(r.derecha(), r.abajo());
        let v = self.pdf(r.x, r.y);
        Matriz { a: u.0 - o.0, b: u.1 - o.1, c: v.0 - o.0, d: v.1 - o.1, e: o.0, f: o.1 }
    }
}

impl Documento {
    pub fn abrir(ruta: &Path, clave: Option<&str>) -> Result<Self> {
        let mut d = Self::de_bytes(std::fs::read(ruta)?, clave)?;
        d.ruta = Some(ruta.to_path_buf());
        Ok(d)
    }

    pub fn de_bytes(datos: Vec<u8>, clave: Option<&str>) -> Result<Self> {
        let api = api()?;
        let datos = Arc::new(datos);
        let clave = clave.map(CString::new).transpose()?;
        let doc = Self::cargar(api, &datos, &clave)?;
        Ok(Self {
            api, doc, guardado: datos.clone(), datos, clave,
            ruta: None, atras: vec![], adelante: vec![],
        })
    }

    pub fn nuevo() -> Result<Self> {
        let api = api()?;
        let doc = unsafe { (api.FPDF_CreateNewDocument)() };
        let vacio = Arc::new(vec![]);
        Ok(Self {
            api, doc, datos: vacio.clone(), guardado: vacio, clave: None,
            ruta: None, atras: vec![], adelante: vec![],
        })
    }

    fn cargar(api: &'static Api, datos: &Arc<Vec<u8>>, clave: &Option<CString>) -> Result<Ptr> {
        unsafe {
            let c = clave.as_ref().map_or(std::ptr::null(), |c| c.as_ptr());
            let doc = (api.FPDF_LoadMemDocument64)(datos.as_ptr() as *const c_void, datos.len(), c);
            if doc.is_null() {
                match (api.FPDF_GetLastError)() {
                    4 => return Err(PideClave.into()),
                    3 => bail!("El archivo no es un PDF válido o está dañado"),
                    5 => bail!("El PDF usa un tipo de protección que no se puede abrir"),
                    _ => bail!("No se pudo abrir el PDF"),
                }
            }
            Ok(doc)
        }
    }

    // ── Estado ────────────────────────────────────────────────────────────────

    pub fn paginas(&self) -> usize {
        unsafe { (self.api.FPDF_GetPageCount)(self.doc).max(0) as usize }
    }

    pub fn tamanos(&self) -> Vec<(f32, f32)> {
        (0..self.paginas())
            .map(|i| {
                let mut t = ffi::Tam::default();
                unsafe { (self.api.FPDF_GetPageSizeByIndexF)(self.doc, i as c_int, &mut t) };
                if t.w < 1.0 || t.h < 1.0 { (612.0, 792.0) } else { (t.w, t.h) }
            })
            .collect()
    }

    pub fn meta(&self, clave: &str) -> String {
        let k = CString::new(clave).unwrap();
        leer_ancho(|b, n| unsafe { (self.api.FPDF_GetMetaText)(self.doc, k.as_ptr(), b as *mut c_void, n) })
            .trim()
            .to_string()
    }

    /// Firmas digitales con certificado que ya trae el archivo. Editarlo las invalida.
    pub fn firmas_digitales(&self) -> usize {
        unsafe { (self.api.FPDF_GetSignatureCount)(self.doc).max(0) as usize }
    }

    pub fn cambiado(&self) -> bool {
        !Arc::ptr_eq(&self.datos, &self.guardado)
    }
    pub fn puede_deshacer(&self) -> bool {
        !self.atras.is_empty()
    }
    pub fn puede_rehacer(&self) -> bool {
        !self.adelante.is_empty()
    }
    pub fn bytes(&self) -> Arc<Vec<u8>> {
        self.datos.clone()
    }

    pub fn deshacer(&mut self) -> Result<bool> {
        let Some(b) = self.atras.pop() else { return Ok(false) };
        let previo = self.datos.clone();
        self.poner(b)?;
        self.adelante.push(previo);
        Ok(true)
    }
    pub fn rehacer(&mut self) -> Result<bool> {
        let Some(b) = self.adelante.pop() else { return Ok(false) };
        let previo = self.datos.clone();
        self.poner(b)?;
        self.atras.push(previo);
        Ok(true)
    }

    fn poner(&mut self, datos: Arc<Vec<u8>>) -> Result<()> {
        let doc = Self::cargar(self.api, &datos, &self.clave)?;
        unsafe { (self.api.FPDF_CloseDocument)(self.doc) };
        self.doc = doc;
        self.datos = datos;
        Ok(())
    }

    /// Toda edición pasa por aquí: se aplica, se guarda en memoria y se vuelve a abrir. Así lo que
    /// se ve es siempre lo que quedará en el archivo, y deshacer es volver a los bytes anteriores.
    pub(crate) fn aplicar<T>(&mut self, f: impl FnOnce(&Documento) -> Result<T>) -> Result<T> {
        let r = f(self).and_then(|v| Ok((v, self.serializar()?)));
        match r {
            Ok((v, nuevos)) => {
                let previo = self.datos.clone();
                self.poner(Arc::new(nuevos))?;
                self.adelante.clear();
                if !previo.is_empty() {
                    self.atras.push(previo);
                }
                while self.atras.len() > 1 && self.atras.iter().map(|b| b.len()).sum::<usize>() > TOPE_HISTORIAL {
                    self.atras.remove(0);
                }
                Ok(v)
            }
            Err(e) => {
                if !self.datos.is_empty() {
                    self.poner(self.datos.clone())?;
                }
                Err(e)
            }
        }
    }

    fn serializar(&self) -> Result<Vec<u8>> {
        unsafe extern "C" fn escribir(e: *mut Escritor, d: *const c_void, n: c_ulong) -> c_int {
            unsafe { (*e).salida.extend_from_slice(std::slice::from_raw_parts(d as *const u8, n as usize)) };
            1
        }
        let mut e = Escritor { version: 1, escribir, salida: Vec::with_capacity(self.datos.len()) };
        // Sin incremental (2), para que lo borrado no quede dentro; y solo las letras usadas (8).
        if unsafe { (self.api.FPDF_SaveAsCopy)(self.doc, &mut e, 2 | 8) } == 0 || e.salida.is_empty() {
            bail!("No se pudo guardar el PDF");
        }
        Ok(e.salida)
    }

    /// Guarda sin riesgo: escribe al lado y luego reemplaza, para no dejar un archivo a medias.
    pub fn guardar(&mut self, ruta: &Path) -> Result<()> {
        crate::escribir_seguro(ruta, &self.datos)?;
        self.guardado = self.datos.clone();
        self.ruta = Some(ruta.to_path_buf());
        Ok(())
    }

    // ── Página ────────────────────────────────────────────────────────────────

    pub(crate) fn pagina(&self, i: usize) -> Result<Pagina> {
        let p = unsafe { (self.api.FPDF_LoadPage)(self.doc, i as c_int) };
        if p.is_null() {
            bail!("No se pudo leer la página {}", i + 1);
        }
        Ok(Pagina { api: self.api, p })
    }

    pub(crate) fn envolver(&self, p: Ptr) -> Pagina {
        Pagina { api: self.api, p }
    }

    pub(crate) fn texto_de(&self, p: &Pagina) -> Result<Texto> {
        let t = unsafe { (self.api.FPDFText_LoadPage)(p.p) };
        if t.is_null() {
            bail!("No se pudo leer el texto de la página");
        }
        Ok(Texto { api: self.api, t })
    }

    pub(crate) fn paso(&self, p: &Pagina) -> Paso {
        // PDFium entrega enteros: se pide con mucha escala y puntos lejanos para no perder precisión.
        const E: f64 = 1000.0;
        unsafe {
            let (w, h) = ((self.api.FPDF_GetPageWidthF)(p.p) as f64, (self.api.FPDF_GetPageHeightF)(p.p) as f64);
            let (sw, sh) = ((w * E) as c_int, (h * E) as c_int);
            let d = |x: f64, y: f64| {
                let (mut a, mut b) = (0, 0);
                (self.api.FPDF_PageToDevice)(p.p, 0, 0, sw, sh, 0, x, y, &mut a, &mut b);
                (a as f64 / E, b as f64 / E)
            };
            let (o, x, y) = (d(0.0, 0.0), d(1000.0, 0.0), d(0.0, 1000.0));
            Paso {
                m: [
                    (x.0 - o.0) / 1000.0, (x.1 - o.1) / 1000.0,
                    (y.0 - o.0) / 1000.0, (y.1 - o.1) / 1000.0,
                    o.0, o.1,
                ],
            }
        }
    }

    /// Dibuja la página a `escala` píxeles por punto.
    pub fn dibujar(&self, i: usize, escala: f32, tono: Tono) -> Result<Mapa> {
        let p = self.pagina(i)?;
        unsafe {
            let (w, h) = ((self.api.FPDF_GetPageWidthF)(p.p), (self.api.FPDF_GetPageHeightF)(p.p));
            // Un plano A0 con mucho zoom no debe pedir gigas: se limita a unos 30 megapíxeles.
            let escala = escala.min((30.0e6 / (w * h)).sqrt());
            let (an, al) = (((w * escala).round() as usize).max(1), ((h * escala).round() as usize).max(1));
            let mut rgba = vec![255u8; an * al * 4];
            let b = (self.api.FPDFBitmap_CreateEx)(an as c_int, al as c_int, 4, rgba.as_mut_ptr() as *mut c_void, (an * 4) as c_int);
            if b.is_null() {
                bail!("No hay memoria para dibujar la página");
            }
            // 0x01: con anotaciones. 0x10: RGB en vez de BGR.
            (self.api.FPDF_RenderPageBitmap)(b, p.p, 0, 0, an as c_int, al as c_int, 0, 0x01 | 0x10);
            // PDFium deja los campos de formulario por fuera: se pintan aparte.
            if (self.api.FPDF_GetFormType)(self.doc) != 0 {
                drop(p);
                let _ = self.con_formulario(i, |h, p| {
                    (self.api.FPDF_FFLDraw)(h, b, p.p, 0, 0, an as c_int, al as c_int, 0, 0x01 | 0x10);
                    Ok(())
                });
            }
            (self.api.FPDFBitmap_Destroy)(b);
            tenir(&mut rgba, tono);
            Ok(Mapa { ancho: an, alto: al, rgba })
        }
    }

    pub fn letras(&self, i: usize) -> Result<Vec<Letra>> {
        let p = self.pagina(i)?;
        let t = self.texto_de(&p)?;
        let paso = self.paso(&p);
        let n = unsafe { (self.api.FPDFText_CountChars)(t.t) }.max(0);
        Ok((0..n).map(|k| self.letra(&t, &paso, k)).collect())
    }

    pub(crate) fn letra(&self, t: &Texto, paso: &Paso, k: c_int) -> Letra {
        unsafe {
            let c = char::from_u32((self.api.FPDFText_GetUnicode)(t.t, k)).unwrap_or('\u{fffd}');
            let mut r = RectF::default();
            (self.api.FPDFText_GetLooseCharBox)(t.t, k, &mut r);
            // U+FFFE y U+0002 son la forma en que PDFium marca un guion de corte de línea.
            let c = if c == '\u{fffe}' || c == '\u{2}' { '-' } else { c };
            Letra { c, r: paso.ver_rect(r.left, r.bottom, r.right, r.top) }
        }
    }

    pub fn texto(&self, i: usize) -> Result<String> {
        let s: String = self.letras(i)?.iter().map(|l| l.c).filter(|c| *c != '\r' && *c != '\0').collect();
        Ok(s)
    }

    pub fn buscar(&self, frase: &str, pagina: usize) -> Result<Vec<Hallazgo>> {
        Ok(buscar_en(&self.letras(pagina)?, frase).into_iter().map(|zonas| Hallazgo { pagina, zonas }).collect())
    }

    pub fn indice(&self) -> Vec<Entrada> {
        let mut v = vec![];
        self.rama(null_mut(), 0, &mut v);
        v
    }

    fn rama(&self, padre: Ptr, nivel: usize, v: &mut Vec<Entrada>) {
        // Los topes cubren archivos dañados, donde el índice puede dar vueltas sobre sí mismo.
        if nivel > 8 {
            return;
        }
        let a = self.api;
        unsafe {
            let mut b = (a.FPDFBookmark_GetFirstChild)(self.doc, padre);
            while !b.is_null() && v.len() < 5000 {
                let titulo = leer_ancho(|p, n| (a.FPDFBookmark_GetTitle)(b, p as *mut c_void, n));
                let mut d = (a.FPDFBookmark_GetDest)(self.doc, b);
                if d.is_null() {
                    let ac = (a.FPDFBookmark_GetAction)(b);
                    if !ac.is_null() {
                        d = (a.FPDFAction_GetDest)(self.doc, ac);
                    }
                }
                v.push(Entrada { titulo, pagina: self.destino(d), nivel });
                self.rama(b, nivel + 1, v);
                b = (a.FPDFBookmark_GetNextSibling)(self.doc, b);
            }
        }
    }

    fn destino(&self, d: Ptr) -> Option<usize> {
        if d.is_null() {
            return None;
        }
        usize::try_from(unsafe { (self.api.FPDFDest_GetDestPageIndex)(self.doc, d) }).ok()
    }

    pub fn enlace(&self, i: usize, x: f32, y: f32) -> Option<Enlace> {
        let p = self.pagina(i).ok()?;
        let (px, py) = self.paso(&p).pdf(x, y);
        let a = self.api;
        unsafe {
            let l = (a.FPDFLink_GetLinkAtPoint)(p.p, px as f64, py as f64);
            if l.is_null() {
                return None;
            }
            if let Some(n) = self.destino((a.FPDFLink_GetDest)(self.doc, l)) {
                return Some(Enlace::Pagina(n));
            }
            let ac = (a.FPDFLink_GetAction)(l);
            if ac.is_null() {
                return None;
            }
            if let Some(n) = self.destino((a.FPDFAction_GetDest)(self.doc, ac)) {
                return Some(Enlace::Pagina(n));
            }
            let n = (a.FPDFAction_GetURIPath)(self.doc, ac, null_mut(), 0);
            let mut b = vec![0u8; n as usize];
            (a.FPDFAction_GetURIPath)(self.doc, ac, b.as_mut_ptr() as *mut c_void, n);
            let uri = String::from_utf8_lossy(&b).trim_end_matches('\0').to_string();
            // Solo web y correo: un PDF no debe poder abrir archivos ni programas del computador.
            ["http://", "https://", "mailto:"].iter().any(|e| uri.starts_with(e)).then_some(Enlace::Web(uri))
        }
    }
}

impl Drop for Documento {
    fn drop(&mut self) {
        unsafe { (self.api.FPDF_CloseDocument)(self.doc) }
    }
}

/// Une dos letras para comparar sin tildes ni mayúsculas.
pub fn plano(c: char) -> char {
    match c.to_lowercase().next().unwrap_or(c) {
        'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        c if c.is_whitespace() => ' ',
        c => c,
    }
}

/// Busca sin importar tildes, mayúsculas ni cortes de línea. Devuelve las zonas de cada aparición.
pub fn buscar_en(letras: &[Letra], frase: &str) -> Vec<Vec<Rect>> {
    let meta: Vec<char> = frase.trim().chars().map(plano).collect();
    if meta.is_empty() {
        return vec![];
    }
    // Espacios seguidos (incluido \r\n) cuentan como uno solo.
    let mut t: Vec<(char, usize)> = vec![];
    for (i, l) in letras.iter().enumerate() {
        let c = plano(l.c);
        if c == '\0' || (c == ' ' && t.last().is_none_or(|u| u.0 == ' ')) {
            continue;
        }
        t.push((c, i));
    }
    let mut r = vec![];
    let mut i = 0;
    while i + meta.len() <= t.len() {
        if t[i..i + meta.len()].iter().zip(&meta).all(|(a, b)| a.0 == *b) {
            r.push(zonas(&letras[t[i].1..=t[i + meta.len() - 1].1]));
            i += meta.len();
        } else {
            i += 1;
        }
    }
    r
}

/// Junta las cajas de las letras en una franja por renglón.
pub fn zonas(letras: &[Letra]) -> Vec<Rect> {
    let mut v: Vec<Rect> = vec![];
    for l in letras.iter().filter(|l| !l.c.is_control() && l.r.w > 0.0) {
        match v.last_mut() {
            Some(u) if (u.y + u.h / 2.0 - l.r.y - l.r.h / 2.0).abs() < u.h.max(l.r.h) * 0.5
                && l.r.x > u.x - 2.0 && l.r.x < u.derecha() + u.h * 3.0 => *u = u.unir(&l.r),
            _ => v.push(l.r),
        }
    }
    v
}

fn tenir(px: &mut [u8], tono: Tono) {
    match tono {
        Tono::Papel => {}
        Tono::Sepia => {
            for p in px.as_chunks_mut::<4>().0 {
                p[0] = (p[0] as u32 * 246 / 255) as u8;
                p[1] = (p[1] as u32 * 236 / 255) as u8;
                p[2] = (p[2] as u32 * 214 / 255) as u8;
            }
        }
        // Invierte solo la luz y conserva el matiz: un rojo sigue rojo, el papel queda gris oscuro.
        Tono::Noche => {
            // Una portada que ya es oscura se deja igual: invertida encandilaría.
            let (n, luz) = px.as_chunks::<4>().0.iter().step_by(37).fold((0u64, 0u64), |(n, l), p| (n + 1, l + p[1] as u64));
            if luz < 128 * n {
                return;
            }
            for p in px.as_chunks_mut::<4>().0 {
                let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
                let s = 255 - r.max(g).max(b) - r.min(g).min(b);
                let f = |v: i32| (30 + (v + s).clamp(0, 255) * 200 / 255) as u8;
                (p[0], p[1], p[2]) = (f(r), f(g), f(b));
            }
        }
    }
}

impl Mapa {
    /// Abre una imagen ya derecha y con el lado mayor de máximo `lado` píxeles.
    pub fn abrir(datos: &[u8], lado: u32) -> Result<Mapa> {
        use image::ImageDecoder;
        let mut d = image::ImageReader::new(std::io::Cursor::new(datos)).with_guessed_format()?.into_decoder()?;
        let giro = d.orientation()?;
        let mut m = image::DynamicImage::from_decoder(d)?;
        m.apply_orientation(giro);
        let m = if m.width().max(m.height()) > lado { m.resize(lado, lado, image::imageops::FilterType::Triangle) } else { m }.to_rgba8();
        Ok(Mapa { ancho: m.width() as usize, alto: m.height() as usize, rgba: m.into_raw() })
    }
}
