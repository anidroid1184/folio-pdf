//! Cambiar un PDF: renglones de texto, imágenes, firmas, marcas, campos y páginas.

use crate::ffi::{Cuad, InfoFormulario, Lector, Matriz, Ptr, PuntoF, RectF, ancho, leer_ancho};
use crate::pdf::{Documento, Letra, Mapa, Pagina, Paso, Rect, Texto, Tono};
use anyhow::{Context, Result, bail, ensure};
use std::collections::{HashMap, HashSet};
use std::ffi::{CString, c_int, c_uint, c_ulong, c_void};
use std::ptr::null_mut;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tipo {
    Renglon,
    Imagen,
    Grafico,
    Resaltado,
    Subrayado,
    Tachado,
    Trazo,
    Nota,
    OtraMarca,
}

impl Tipo {
    pub fn es_marca(self) -> bool {
        !matches!(self, Tipo::Renglon | Tipo::Imagen | Tipo::Grafico)
    }
}

/// Algo que se puede tocar en la página. Sirve hasta la siguiente edición; luego se vuelve a pedir.
#[derive(Clone, Debug, PartialEq)]
pub struct Elemento {
    pub tipo: Tipo,
    pub zona: Rect,
    /// Posiciones en la lista de objetos de la página, o de la anotación si es una marca.
    pub objetos: Vec<usize>,
    pub texto: String,
    pub tam: f32,
    pub color: [u8; 3],
    pub fuente: String,
    /// Falso si el texto vive dentro de un gráfico agrupado, que PDFium no deja reescribir.
    pub editable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Familia {
    #[default]
    Sans,
    Serif,
    Mono,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Estilo {
    pub familia: Familia,
    pub negrita: bool,
    pub cursiva: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Cambio {
    pub texto: Option<String>,
    pub tam: Option<f32>,
    pub color: Option<[u8; 3]>,
    /// Cambiar de letra. Sin esto se conserva la del documento mientras tenga los caracteres.
    pub estilo: Option<Estilo>,
    /// Si el texto queda más largo que antes, estrecharlo para que ocupe el mismo ancho.
    pub encajar: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TipoCampo {
    Texto,
    Casilla,
    Opcion,
    Lista,
}

#[derive(Clone, Debug)]
pub struct Campo {
    pub tipo: TipoCampo,
    pub zona: Rect,
    pub nombre: String,
    pub valor: String,
    pub marcado: bool,
    pub opciones: Vec<String>,
    pub varias_lineas: bool,
    pub solo_lectura: bool,
}

pub(crate) fn fuente_propia(e: Estilo) -> &'static [u8] {
    macro_rules! f { ($n:literal) => { include_bytes!(concat!("../fuentes/Liberation", $n, ".ttf")) as &[u8] } }
    match (e.familia, e.negrita, e.cursiva) {
        (Familia::Sans, false, false) => f!("Sans-Regular"),
        (Familia::Sans, true, false) => f!("Sans-Bold"),
        (Familia::Sans, false, true) => f!("Sans-Italic"),
        (Familia::Sans, true, true) => f!("Sans-BoldItalic"),
        (Familia::Serif, false, false) => f!("Serif-Regular"),
        (Familia::Serif, true, false) => f!("Serif-Bold"),
        (Familia::Serif, false, true) => f!("Serif-Italic"),
        (Familia::Serif, true, true) => f!("Serif-BoldItalic"),
        (Familia::Mono, false, false) => f!("Mono-Regular"),
        (Familia::Mono, true, false) => f!("Mono-Bold"),
        (Familia::Mono, false, true) => f!("Mono-Italic"),
        (Familia::Mono, true, true) => f!("Mono-BoldItalic"),
    }
}
const CAVEAT: &[u8] = include_bytes!("../fuentes/Caveat.ttf");

/// Renglón tal como está en la página: cada letra con el objeto que la dibuja (nulo si es un
/// espacio que PDFium dedujo).
struct Renglon {
    letras: Vec<(Letra, Ptr)>,
    objs: Vec<Ptr>,
}

impl Documento {
    fn objetos(&self, p: &Pagina) -> Vec<Ptr> {
        let n = unsafe { (self.api.FPDFPage_CountObjects)(p.p) };
        (0..n).map(|i| unsafe { (self.api.FPDFPage_GetObject)(p.p, i) }).collect()
    }

    fn renglones(&self, t: &Texto, paso: &Paso) -> Vec<Renglon> {
        let n = unsafe { (self.api.FPDFText_CountChars)(t.t) };
        let mut v: Vec<Renglon> = vec![];
        let mut actual = Renglon { letras: vec![], objs: vec![] };
        let mut ultima: Option<Rect> = None;
        for k in 0..n {
            let l = self.letra(t, paso, k);
            // Un guion de corte une dos renglones sin salto: se nota porque el texto baja y se devuelve.
            let baja = ultima.is_some_and(|u| l.r.w > 0.0 && l.r.x < u.x && l.r.y > u.y + 0.6 * u.h);
            if baja {
                v.push(std::mem::replace(&mut actual, Renglon { letras: vec![], objs: vec![] }));
                ultima = None;
            }
            if matches!(l.c, '\r' | '\n') {
                v.push(std::mem::replace(&mut actual, Renglon { letras: vec![], objs: vec![] }));
                ultima = None;
                continue;
            }
            let o = unsafe {
                if (self.api.FPDFText_IsGenerated)(t.t, k) == 1 { null_mut() } else { (self.api.FPDFText_GetTextObject)(t.t, k) }
            };
            // Un hueco grande entre objetos distintos separa columnas de una tabla.
            if !o.is_null() {
                if let Some(u) = ultima
                    && actual.objs.last() != Some(&o)
                    && l.r.x - u.derecha() > 1.5 * u.h.max(l.r.h)
                {
                    v.push(std::mem::replace(&mut actual, Renglon { letras: vec![], objs: vec![] }));
                }
                if !actual.objs.contains(&o) {
                    actual.objs.push(o);
                }
                if l.c != ' ' {
                    ultima = Some(l.r);
                }
            }
            actual.letras.push((l, o));
        }
        v.push(actual);
        // Un mismo objeto repartido en dos renglones se trata como uno solo.
        let mut r: Vec<Renglon> = vec![];
        for mut g in v {
            while g.letras.last().is_some_and(|l| l.1.is_null()) {
                g.letras.pop();
            }
            while g.letras.first().is_some_and(|l| l.1.is_null()) {
                g.letras.remove(0);
            }
            if g.objs.is_empty() {
                continue;
            }
            match r.last_mut() {
                Some(u) if u.objs.iter().any(|o| g.objs.contains(o)) => {
                    u.letras.append(&mut g.letras);
                    for o in g.objs {
                        if !u.objs.contains(&o) {
                            u.objs.push(o);
                        }
                    }
                }
                _ => r.push(g),
            }
        }
        r
    }

    /// Todo lo que se puede seleccionar en la página, del fondo hacia el frente.
    pub fn elementos(&self, i: usize) -> Result<Vec<Elemento>> {
        let a = self.api;
        let p = self.pagina(i)?;
        let paso = self.paso(&p);
        let objs = self.objetos(&p);
        let lugar: HashMap<Ptr, usize> = objs.iter().enumerate().map(|(i, o)| (*o, i)).collect();
        let mut v = vec![];
        for (k, o) in objs.iter().enumerate() {
            let tipo = match unsafe { (a.FPDFPageObj_GetType)(*o) } {
                3 => Tipo::Imagen,
                5 => Tipo::Grafico,
                _ => continue,
            };
            let zona = self.zona(*o, &paso);
            if zona.w < 2.0 || zona.h < 2.0 {
                continue;
            }
            v.push(Elemento {
                tipo, zona, objetos: vec![k], texto: String::new(), tam: 0.0,
                color: [0; 3], fuente: String::new(), editable: true,
            });
        }
        let t = self.texto_de(&p)?;
        for g in self.renglones(&t, &paso) {
            let o = g.objs[0];
            if unsafe { (a.FPDFTextObj_GetTextRenderMode)(o) } == 3 {
                continue; // capa invisible de OCR
            }
            let objetos: Vec<usize> = g.objs.iter().filter_map(|o| lugar.get(o).copied()).collect();
            let texto: String = g.letras.iter().map(|l| l.0.c).collect();
            if texto.trim().is_empty() {
                continue;
            }
            let zona = g.letras.iter().filter(|l| !l.1.is_null()).fold(Rect::default(), |z, l| z.unir(&l.0.r));
            v.push(Elemento {
                tipo: Tipo::Renglon, zona, editable: objetos.len() == g.objs.len(), objetos, texto,
                tam: self.tam_visible(o), color: self.color(o), fuente: self.nombre_fuente(o),
            });
        }
        drop(t);
        for k in 0..unsafe { (a.FPDFPage_GetAnnotCount)(p.p) } {
            unsafe {
                let n = (a.FPDFPage_GetAnnot)(p.p, k);
                if n.is_null() {
                    continue;
                }
                let tipo = match (a.FPDFAnnot_GetSubtype)(n) {
                    1 => Some(Tipo::Nota),
                    9 => Some(Tipo::Resaltado),
                    10 => Some(Tipo::Subrayado),
                    12 => Some(Tipo::Tachado),
                    15 => Some(Tipo::Trazo),
                    2 | 16 | 20 => None, // enlaces, globos de notas y campos de formulario
                    _ => Some(Tipo::OtraMarca),
                };
                if let Some(tipo) = tipo {
                    let mut r = RectF::default();
                    (a.FPDFAnnot_GetRect)(n, &mut r);
                    let c = CString::new("Contents").unwrap();
                    let texto = leer_ancho(|b, l| (a.FPDFAnnot_GetStringValue)(n, c.as_ptr(), b, l));
                    let (mut cr, mut cg, mut cb, mut ca) = (0, 0, 0, 0);
                    (a.FPDFAnnot_GetColor)(n, 0, &mut cr, &mut cg, &mut cb, &mut ca);
                    v.push(Elemento {
                        tipo, zona: paso.ver_rect(r.left, r.bottom, r.right, r.top), objetos: vec![k as usize],
                        texto, tam: 0.0, color: [cr as u8, cg as u8, cb as u8], fuente: String::new(), editable: true,
                    });
                }
                (a.FPDFPage_CloseAnnot)(n);
            }
        }
        Ok(v)
    }

    fn limites(&self, o: Ptr) -> [f32; 4] {
        let (mut l, mut b, mut r, mut t) = (0.0, 0.0, 0.0, 0.0);
        unsafe { (self.api.FPDFPageObj_GetBounds)(o, &mut l, &mut b, &mut r, &mut t) };
        [l, b, r, t]
    }
    fn zona(&self, o: Ptr, paso: &Paso) -> Rect {
        let [l, b, r, t] = self.limites(o);
        paso.ver_rect(l, b, r, t)
    }
    fn matriz(&self, o: Ptr) -> Matriz {
        let mut m = Matriz::default();
        unsafe { (self.api.FPDFPageObj_GetMatrix)(o, &mut m) };
        m
    }
    fn tam_visible(&self, o: Ptr) -> f32 {
        let (m, mut s) = (self.matriz(o), 0.0);
        unsafe { (self.api.FPDFTextObj_GetFontSize)(o, &mut s) };
        s * m.c.hypot(m.d)
    }
    fn color(&self, o: Ptr) -> [u8; 3] {
        let (mut r, mut g, mut b, mut a) = (0, 0, 0, 0);
        unsafe { (self.api.FPDFPageObj_GetFillColor)(o, &mut r, &mut g, &mut b, &mut a) };
        [r as u8, g as u8, b as u8]
    }
    fn nombre_fuente(&self, o: Ptr) -> String {
        unsafe {
            let f = (self.api.FPDFTextObj_GetFont)(o);
            if f.is_null() {
                return String::new();
            }
            let mut b = vec![0u8; 200];
            let n = (self.api.FPDFFont_GetBaseFontName)(f, b.as_mut_ptr() as *mut _, 200).min(200);
            let s = String::from_utf8_lossy(&b[..n.saturating_sub(1)]).to_string();
            // "ABCDEF+Garamond": el prefijo indica que solo trae las letras usadas.
            match s.split_once('+') {
                Some((pre, resto)) if pre.len() == 6 => resto.to_string(),
                _ => s,
            }
        }
    }

    /// La letra propia que más se parece a la de un objeto.
    fn estilo_parecido(&self, o: Ptr) -> Estilo {
        let n = self.nombre_fuente(o).to_lowercase();
        let (fl, peso) = unsafe {
            let f = (self.api.FPDFTextObj_GetFont)(o);
            if f.is_null() { (0, 400) } else { ((self.api.FPDFFont_GetFlags)(f), (self.api.FPDFFont_GetWeight)(f)) }
        };
        let tiene = |v: &[&str]| v.iter().any(|x| n.contains(x));
        let familia = if fl & 1 != 0 || tiene(&["mono", "courier", "consol", "code"]) {
            Familia::Mono
        } else if tiene(&["sans", "sanl", "arial", "helvet", "calibri", "roboto", "inter", "verdana", "ubuntu"]) {
            Familia::Sans
        } else if fl & 2 != 0 || tiene(&["times", "serif", "rom", "garamond", "georgia", "cambria", "palat", "book", "cmr", "lmroman", "minion"]) {
            Familia::Serif
        } else {
            Familia::Sans
        };
        Estilo {
            familia,
            negrita: peso >= 600 || tiene(&["bold", "black", "heavy", "cmbx"]),
            cursiva: fl & 64 != 0 || tiene(&["italic", "oblique", "cmti"]),
        }
    }

    fn cargar_fuente(&self, datos: &[u8]) -> Result<Ptr> {
        let f = unsafe { (self.api.FPDFText_LoadFont)(self.doc, datos.as_ptr(), datos.len() as u32, 2, 1) };
        ensure!(!f.is_null(), "No se pudo cargar la letra");
        Ok(f)
    }

    fn objeto_texto(&self, fuente: Ptr, tam: f32, m: &Matriz, color: [u8; 3], s: &str) -> Result<Ptr> {
        let a = self.api;
        unsafe {
            let o = (a.FPDFPageObj_CreateTextObj)(self.doc, fuente, tam);
            ensure!(!o.is_null(), "No se pudo crear el texto");
            ensure!((a.FPDFText_SetText)(o, ancho(s).as_ptr()) != 0, "No se pudo escribir el texto");
            (a.FPDFPageObj_SetMatrix)(o, m);
            (a.FPDFPageObj_SetFillColor)(o, color[0] as c_uint, color[1] as c_uint, color[2] as c_uint, 255);
            Ok(o)
        }
    }

    fn quitar(&self, p: &Pagina, o: Ptr) -> Result<()> {
        unsafe {
            ensure!((self.api.FPDFPage_RemoveObject)(p.p, o) != 0, "No se pudo quitar el elemento");
            (self.api.FPDFPageObj_Destroy)(o);
        }
        Ok(())
    }

    fn mover_objeto(&self, o: Ptr, m: [f64; 6]) {
        unsafe {
            (self.api.FPDFPageObj_Transform)(o, m[0], m[1], m[2], m[3], m[4], m[5]);
            // El recorte viaja con el objeto; si no, al moverlo quedaría cortado.
            (self.api.FPDFPageObj_TransformClipPath)(o, m[0], m[1], m[2], m[3], m[4], m[5]);
        }
    }

    fn escribir_pagina(&self, p: &Pagina) -> Result<()> {
        ensure!(unsafe { (self.api.FPDFPage_GenerateContent)(p.p) } != 0, "No se pudo reescribir la página");
        Ok(())
    }

    /// Edita una página: la función cambia los objetos y aquí se vuelve a escribir su contenido.
    fn en_pagina<T>(&mut self, i: usize, f: impl FnOnce(&Documento, &Pagina, &Paso) -> Result<T>) -> Result<T> {
        self.aplicar(|d| {
            let p = d.pagina(i)?;
            let r = f(d, &p, &d.paso(&p))?;
            d.escribir_pagina(&p)?;
            Ok(r)
        })
    }

    // ── Texto ─────────────────────────────────────────────────────────────────

    /// Corrige un renglón. Toca solo los trozos que cambian, conserva la letra original si trae
    /// los caracteres nuevos y corre lo que sigue en el renglón. Devuelve si tuvo que usar una
    /// letra parecida.
    pub fn editar_renglon(&mut self, i: usize, e: &Elemento, cambio: &Cambio) -> Result<bool> {
        ensure!(e.tipo == Tipo::Renglon && e.editable, "Este texto está dentro de un gráfico y no se puede editar");
        self.en_pagina(i, |d, p, paso| {
            let todos = d.objetos(p);
            let objs: Vec<Ptr> = e.objetos.iter().filter_map(|k| todos.get(*k).copied()).collect();
            let t = d.texto_de(p)?;
            let renglones = d.renglones(&t, paso);
            let g = renglones.iter().find(|g| g.objs == objs).context("El texto cambió; vuelve a seleccionarlo")?;
            let viejo: Vec<char> = g.letras.iter().map(|l| l.0.c).collect();
            let nuevo: Vec<char> = match &cambio.texto {
                Some(s) => s.chars().filter(|c| !c.is_control()).collect(),
                None => viejo.clone(),
            };
            if nuevo.iter().all(|c| c.is_whitespace()) {
                for o in &objs {
                    d.quitar(p, *o)?;
                }
                return Ok(false);
            }
            let mut vivos = objs.clone();
            let mut prestada = false;
            if nuevo != viejo || cambio.estilo.is_some() {
                let (ini, fin, trozo) = if cambio.estilo.is_some() {
                    (0, viejo.len(), nuevo.iter().collect::<String>())
                } else {
                    d.tramo(g, &viejo, &nuevo)
                };
                prestada = d.reescribir(p, &renglones, g, ini, fin, &trozo, cambio.estilo, &mut vivos)?;
            }
            if let Some(c) = cambio.color {
                for o in &vivos {
                    unsafe { (d.api.FPDFPageObj_SetFillColor)(*o, c[0] as c_uint, c[1] as c_uint, c[2] as c_uint, 255) };
                }
            }
            if let Some(tam) = cambio.tam {
                let k = (tam / d.tam_visible(vivos[0]).max(0.1)) as f64;
                let m = d.matriz(vivos[0]);
                let (x, y) = (m.e as f64, m.f as f64);
                for o in &vivos {
                    d.mover_objeto(*o, [k, 0.0, 0.0, k, x - k * x, y - k * y]);
                }
            }
            if cambio.encajar {
                let z = vivos.iter().fold(Rect::default(), |z, o| z.unir(&d.zona(*o, paso)));
                let m = d.matriz(vivos[0]);
                let largo = m.a.hypot(m.b).max(1e-6);
                let (ux, uy) = ((m.a / largo) as f64, (m.b / largo) as f64);
                // En una página girada el renglón puede correr hacia arriba: se compara el lado largo.
                let k = (e.zona.w.max(e.zona.h) / z.w.max(z.h)) as f64;
                if k < 1.0 {
                    let q = k - 1.0;
                    let (a, b, c, f) = (1.0 + q * ux * ux, q * ux * uy, q * ux * uy, 1.0 + q * uy * uy);
                    let (x, y) = (m.e as f64, m.f as f64);
                    for o in &vivos {
                        d.mover_objeto(*o, [a, b, c, f, x - a * x - c * y, y - b * x - f * y]);
                    }
                }
            }
            Ok(prestada)
        })
    }

    /// Qué parte del renglón hay que reescribir: la que cambió, estirada a objetos completos.
    fn tramo(&self, g: &Renglon, viejo: &[char], nuevo: &[char]) -> (usize, usize, String) {
        let pre = viejo.iter().zip(nuevo).take_while(|(a, b)| a == b).count();
        let max = viejo.len().min(nuevo.len()) - pre;
        let suf = viejo.iter().rev().zip(nuevo.iter().rev()).take(max).take_while(|(a, b)| a == b).count();
        let (q, qn) = (viejo.len() - suf, nuevo.len() - suf);
        let mut tocados: HashSet<Ptr> = g.letras[pre..q].iter().map(|l| l.1).filter(|o| !o.is_null()).collect();
        if tocados.is_empty() {
            let antes = g.letras[..pre].iter().rev().map(|l| l.1).find(|o| !o.is_null());
            let luego = g.letras[pre..].iter().map(|l| l.1).find(|o| !o.is_null());
            tocados.extend(antes.or(luego));
        }
        let ini = g.letras.iter().position(|l| tocados.contains(&l.1)).unwrap_or(0).min(pre);
        let fin = g.letras.iter().rposition(|l| tocados.contains(&l.1)).map_or(q, |x| (x + 1).max(q));
        let s = viejo[ini..pre].iter().chain(&nuevo[pre..qn]).chain(&viejo[q..fin]).collect();
        (ini, fin, s)
    }

    #[allow(clippy::too_many_arguments)]
    fn reescribir(
        &self, p: &Pagina, pagina: &[Renglon], g: &Renglon, ini: usize, fin: usize, s: &str,
        estilo: Option<Estilo>, vivos: &mut Vec<Ptr>,
    ) -> Result<bool> {
        let a = self.api;
        let mut cambian: Vec<Ptr> = vec![];
        for l in &g.letras[ini..fin] {
            if !l.1.is_null() && !cambian.contains(&l.1) {
                cambian.push(l.1);
            }
        }
        let primero = *cambian.first().context("No hay texto que cambiar")?;
        let m = self.matriz(primero);
        let largo = m.a.hypot(m.b).max(1e-6);
        let (dx, dy) = (m.a / largo, m.b / largo);
        // Avance de un objeto sobre la dirección en que corre el renglón.
        let extremo = |o: Ptr, lejos: bool| {
            let [l, b, r, t] = self.limites(o);
            let v = [l * dx + b * dy, r * dx + b * dy, l * dx + t * dy, r * dx + t * dy];
            v.into_iter().reduce(if lejos { f32::max } else { f32::min }).unwrap()
        };
        let izq = cambian.iter().map(|o| extremo(*o, false)).fold(f32::MAX, f32::min);
        let der = cambian.iter().map(|o| extremo(*o, true)).fold(f32::MIN, f32::max);
        let mut tam = 0.0;
        unsafe { (a.FPDFTextObj_GetFontSize)(primero, &mut tam) };
        let color = self.color(primero);
        let fuente = unsafe { (a.FPDFTextObj_GetFont)(primero) };
        let parecido = self.estilo_parecido(primero);

        // ¿La letra original tiene todo lo que pide el texto nuevo? Si ya lo dibujó en la página, sí.
        let mut dibuja: HashSet<char> = HashSet::new();
        for (l, o) in pagina.iter().flat_map(|g| &g.letras) {
            if !o.is_null() && unsafe { (a.FPDFTextObj_GetFont)(*o) } == fuente {
                dibuja.insert(l.c);
            }
        }
        let alcanza = estilo.is_none() && s.chars().all(|c| c.is_whitespace() || dibuja.contains(&c));
        let con_espacio = !s.contains(' ') || dibuja.contains(&' ');
        let lugar = self.objetos(p).iter().position(|o| *o == primero).unwrap_or(0);

        let mut nuevos: Vec<Ptr> = vec![];
        let mut prestada = false;
        if alcanza {
            // Cuánto estira el documento su texto (justificado): se mide con el texto viejo.
            let viejo: String = g.letras[ini..fin].iter().map(|l| l.0.c).collect();
            let prueba = self.objeto_texto(fuente, tam, &m, color, &viejo)?;
            let natural = extremo(prueba, true) - extremo(prueba, false);
            unsafe { (a.FPDFPageObj_Destroy)(prueba) };
            let k = ((der - izq) / natural.max(0.1)).clamp(0.85, 1.25);
            let k = if con_espacio { k } else { 1.0 };
            let me = Matriz { a: m.a * k, b: m.b * k, ..m };
            if con_espacio {
                nuevos.push(self.objeto_texto(fuente, tam, &me, color, s)?);
            } else {
                // La letra no trae el espacio (pasa con LaTeX): cada palabra va por su lado.
                let (mut x, mut y) = (m.e, m.f);
                for w in s.split_whitespace() {
                    let o = self.objeto_texto(fuente, tam, &Matriz { e: x, f: y, ..me }, color, w)?;
                    let paso = extremo(o, true) - (x * dx + y * dy) + 0.28 * tam * largo;
                    (x, y) = (x + paso * dx, y + paso * dy);
                    nuevos.push(o);
                }
            }
        }
        for o in &nuevos {
            unsafe { (a.FPDFPage_InsertObjectAtIndex)(p.p, *o, lugar) };
        }
        // Comprobación de verdad: lo que PDFium lee del texto nuevo debe ser lo que se pidió.
        if alcanza {
            let t = self.texto_de(p)?;
            let mut leido: HashMap<Ptr, String> = HashMap::new();
            for k in 0..unsafe { (a.FPDFText_CountChars)(t.t) } {
                let o = unsafe { (a.FPDFText_GetTextObject)(t.t, k) };
                let c = char::from_u32(unsafe { (a.FPDFText_GetUnicode)(t.t, k) }).unwrap_or('?');
                let c = if matches!(c, '\u{fffe}' | '\u{2}') { '-' } else { c }; // guion de corte, como en `letra`
                if nuevos.contains(&o) && !c.is_whitespace() {
                    leido.entry(o).or_default().push(c);
                }
            }
            let todo: String = nuevos.iter().filter_map(|o| leido.get(o).cloned()).collect();
            if todo != s.split_whitespace().collect::<String>() {
                drop(t);
                for o in nuevos.drain(..) {
                    self.quitar(p, o)?;
                }
            }
        }
        if nuevos.is_empty() {
            prestada = estilo.is_none();
            let f = self.cargar_fuente(fuente_propia(estilo.unwrap_or(parecido)))?;
            let o = self.objeto_texto(f, tam, &m, color, s)?;
            unsafe {
                (a.FPDFPage_InsertObjectAtIndex)(p.p, o, lugar);
                (a.FPDFFont_Close)(f);
            }
            nuevos.push(o);
        }
        let corre = nuevos.iter().map(|o| extremo(*o, true)).fold(f32::MIN, f32::max) - der;
        for (_, o) in &g.letras[fin..] {
            if !o.is_null() && !cambian.contains(o) {
                cambian.push(*o); // se corre una sola vez
                self.mover_objeto(*o, [1.0, 0.0, 0.0, 1.0, (corre * dx) as f64, (corre * dy) as f64]);
            }
        }
        let quitados: HashSet<Ptr> = g.letras[ini..fin].iter().map(|l| l.1).filter(|o| !o.is_null()).collect();
        for o in &quitados {
            self.quitar(p, *o)?;
        }
        vivos.retain(|o| !quitados.contains(o));
        vivos.splice(0..0, nuevos);
        Ok(prestada)
    }

    /// Escribe texto nuevo con su esquina superior izquierda en (x, y).
    pub fn agregar_texto(&mut self, i: usize, x: f32, y: f32, s: &str, tam: f32, color: [u8; 3], e: Estilo) -> Result<()> {
        ensure!(!s.trim().is_empty(), "Escribe algo primero");
        self.en_pagina(i, |d, p, paso| {
            let f = d.cargar_fuente(fuente_propia(e))?;
            for (n, linea) in s.lines().enumerate().filter(|l| !l.1.trim().is_empty()) {
                let m = base(paso, x, y + tam * (0.905 + 1.2 * n as f32));
                let o = d.objeto_texto(f, tam, &m, color, linea)?;
                unsafe { (d.api.FPDFPage_InsertObject)(p.p, o) };
            }
            unsafe { (d.api.FPDFFont_Close)(f) };
            Ok(())
        })
    }

    // ── Mover, borrar, imágenes ───────────────────────────────────────────────

    /// Lleva un elemento de su zona actual a `a` (mueve y cambia de tamaño).
    pub fn colocar(&mut self, i: usize, e: &Elemento, destino: Rect) -> Result<()> {
        ensure!(e.editable, "Este elemento está dentro de un gráfico y no se puede mover");
        if e.tipo.es_marca() {
            ensure!(e.tipo == Tipo::Nota, "Las marcas van pegadas al texto; bórrala y vuelve a marcar");
            return self.aplicar(|d| {
                let p = d.pagina(i)?;
                let (left, bottom, right, top) = d.paso(&p).pdf_rect(&destino);
                unsafe {
                    let n = (d.api.FPDFPage_GetAnnot)(p.p, e.objetos[0] as c_int);
                    (d.api.FPDFAnnot_SetRect)(n, &RectF { left, top, right, bottom });
                    (d.api.FPDFPage_CloseAnnot)(n);
                }
                Ok(())
            });
        }
        self.en_pagina(i, |d, p, paso| {
            let (l0, b0, r0, t0) = paso.pdf_rect(&e.zona);
            let (l1, b1, r1, t1) = paso.pdf_rect(&destino);
            let sx = ((r1 - l1) / (r0 - l0).max(0.01)) as f64;
            let sy = ((t1 - b1) / (t0 - b0).max(0.01)) as f64;
            let m = [sx, 0.0, 0.0, sy, l1 as f64 - sx * l0 as f64, b1 as f64 - sy * b0 as f64];
            let todos = d.objetos(p);
            for k in &e.objetos {
                d.mover_objeto(*todos.get(*k).context("El elemento cambió; vuelve a seleccionarlo")?, m);
            }
            Ok(())
        })
    }

    /// Gira una imagen o un gráfico un cuarto de vuelta hacia la derecha, sobre su centro.
    pub fn girar_elemento(&mut self, i: usize, e: &Elemento) -> Result<()> {
        self.en_pagina(i, |d, p, paso| {
            let (l, b, r, t) = paso.pdf_rect(&e.zona);
            let (cx, cy) = (((l + r) / 2.0) as f64, ((b + t) / 2.0) as f64);
            let todos = d.objetos(p);
            for k in &e.objetos {
                let o = *todos.get(*k).context("El elemento cambió; vuelve a seleccionarlo")?;
                d.mover_objeto(o, [0.0, -1.0, 1.0, 0.0, cx - cy, cy + cx]);
            }
            Ok(())
        })
    }

    pub fn borrar(&mut self, i: usize, e: &Elemento) -> Result<()> {
        if e.tipo.es_marca() {
            return self.aplicar(|d| {
                let p = d.pagina(i)?;
                ensure!(unsafe { (d.api.FPDFPage_RemoveAnnot)(p.p, e.objetos[0] as c_int) } != 0, "No se pudo borrar la marca");
                Ok(())
            });
        }
        ensure!(e.editable, "Este texto está dentro de un gráfico; borra el gráfico completo");
        self.en_pagina(i, |d, p, _| {
            let todos = d.objetos(p);
            for k in &e.objetos {
                d.quitar(p, *todos.get(*k).context("El elemento cambió; vuelve a seleccionarlo")?)?;
            }
            Ok(())
        })
    }

    fn poner_imagen(&self, o: Ptr, datos: &[u8]) -> Result<()> {
        let a = self.api;
        let formato = image::guess_format(datos).context("Ese archivo no es una imagen PNG, JPG o WebP")?;
        use image::{DynamicImage, ImageDecoder};
        let mut dec = image::ImageReader::with_format(std::io::Cursor::new(datos), formato).into_decoder()?;
        let giro = dec.orientation()?;
        // Una foto JPG derecha se guarda tal cual: no pierde calidad ni engorda el PDF.
        if formato == image::ImageFormat::Jpeg && giro == image::metadata::Orientation::NoTransforms {
            unsafe extern "C" fn leer(param: *mut c_void, pos: c_ulong, buf: *mut u8, n: c_ulong) -> c_int {
                let d = unsafe { &*(param as *const &[u8]) };
                let (p, n) = (pos as usize, n as usize);
                if p.checked_add(n).is_none_or(|f| f > d.len()) {
                    return 0;
                }
                unsafe { std::ptr::copy_nonoverlapping(d[p..].as_ptr(), buf, n) };
                1
            }
            let mut r = datos;
            let mut l = Lector { largo: datos.len() as c_ulong, leer, param: &mut r as *mut &[u8] as *mut c_void };
            if unsafe { (a.FPDFImageObj_LoadJpegFileInline)(null_mut(), 0, o, &mut l) } != 0 {
                return Ok(());
            }
        }
        let mut im = DynamicImage::from_decoder(dec)?;
        im.apply_orientation(giro);
        let alfa = im.color().has_alpha();
        let im = im.to_rgba8();
        let (w, h) = (im.width() as c_int, im.height() as c_int);
        let mut px = im.into_raw();
        px.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
        unsafe {
            let b = (a.FPDFBitmap_CreateEx)(w, h, if alfa { 4 } else { 3 }, px.as_mut_ptr() as *mut c_void, w * 4);
            ensure!(!b.is_null(), "La imagen es demasiado grande");
            let bien = (a.FPDFImageObj_SetBitmap)(null_mut(), 0, o, b);
            (a.FPDFBitmap_Destroy)(b);
            ensure!(bien != 0, "No se pudo poner la imagen");
        }
        Ok(())
    }

    pub fn agregar_imagen(&mut self, i: usize, datos: &[u8], zona: Rect) -> Result<()> {
        self.en_pagina(i, |d, p, paso| {
            let o = unsafe { (d.api.FPDFPageObj_NewImageObj)(d.doc) };
            d.poner_imagen(o, datos)?;
            unsafe {
                (d.api.FPDFPageObj_SetMatrix)(o, &paso.colocar(&zona));
                (d.api.FPDFPage_InsertObject)(p.p, o);
            }
            Ok(())
        })
    }

    pub fn cambiar_imagen(&mut self, i: usize, e: &Elemento, datos: &[u8]) -> Result<()> {
        ensure!(e.tipo == Tipo::Imagen, "Selecciona una imagen");
        self.en_pagina(i, |d, p, _| {
            d.poner_imagen(*d.objetos(p).get(e.objetos[0]).context("La imagen cambió; vuelve a seleccionarla")?, datos)
        })
    }

    /// La imagen con su transparencia, a su resolución original.
    pub fn sacar_imagen(&self, i: usize, e: &Elemento) -> Result<Mapa> {
        let p = self.pagina(i)?;
        let o = *self.objetos(&p).get(e.objetos[0]).context("La imagen cambió; vuelve a seleccionarla")?;
        unsafe {
            let (mut w, mut h) = (0, 0);
            (self.api.FPDFImageObj_GetImagePixelSize)(o, &mut w, &mut h);
            // GetRenderedBitmap aplica la matriz, así que primero se lleva a su tamaño en píxeles.
            let m = self.matriz(o);
            (self.api.FPDFPageObj_SetMatrix)(o, &Matriz { a: w as f32, d: h as f32, ..Default::default() });
            let mut b = (self.api.FPDFImageObj_GetRenderedBitmap)(self.doc, p.p, o);
            if b.is_null() {
                b = (self.api.FPDFImageObj_GetBitmap)(o);
            }
            (self.api.FPDFPageObj_SetMatrix)(o, &m);
            ensure!(!b.is_null(), "No se pudo leer la imagen");
            let r = self.mapa(b);
            (self.api.FPDFBitmap_Destroy)(b);
            r
        }
    }

    unsafe fn mapa(&self, b: Ptr) -> Result<Mapa> {
        let a = self.api;
        unsafe {
            let (w, h) = ((a.FPDFBitmap_GetWidth)(b) as usize, (a.FPDFBitmap_GetHeight)(b) as usize);
            let (paso, fmt) = ((a.FPDFBitmap_GetStride)(b) as usize, (a.FPDFBitmap_GetFormat)(b));
            let bpp = match fmt { 1 => 1, 2 => 3, 3..=5 => 4, _ => bail!("Formato de imagen desconocido") };
            let px = std::slice::from_raw_parts((a.FPDFBitmap_GetBuffer)(b), paso * h);
            let mut rgba = Vec::with_capacity(w * h * 4);
            for y in 0..h {
                for c in px[y * paso..y * paso + w * bpp].chunks_exact(bpp) {
                    rgba.extend_from_slice(&match fmt {
                        1 => [c[0], c[0], c[0], 255],
                        4 | 5 => [c[2], c[1], c[0], c[3]],
                        _ => [c[2], c[1], c[0], 255],
                    });
                }
            }
            Ok(Mapa { ancho: w, alto: h, rgba })
        }
    }

    // ── Marcas ────────────────────────────────────────────────────────────────

    /// Resalta, subraya o tacha las franjas dadas.
    pub fn marcar(&mut self, i: usize, tipo: Tipo, franjas: &[Rect], color: [u8; 3]) -> Result<()> {
        let sub = match tipo { Tipo::Resaltado => 9, Tipo::Subrayado => 10, Tipo::Tachado => 12, _ => bail!("Marca no válida") };
        ensure!(!franjas.is_empty(), "Selecciona texto primero");
        self.aplicar(|d| {
            let (p, a) = (d.pagina(i)?, d.api);
            let paso = d.paso(&p);
            let n = d.nueva_marca(&p, sub, color, franjas.iter().fold(Rect::default(), |z, r| z.unir(r)))?;
            for f in franjas {
                // Orden que esperan los lectores: arriba-izq, arriba-der, abajo-izq, abajo-der.
                let (q1, q2) = (paso.pdf(f.x, f.y), paso.pdf(f.derecha(), f.y));
                let (q3, q4) = (paso.pdf(f.x, f.abajo()), paso.pdf(f.derecha(), f.abajo()));
                let c = Cuad { x1: q1.0, y1: q1.1, x2: q2.0, y2: q2.1, x3: q3.0, y3: q3.1, x4: q4.0, y4: q4.1 };
                unsafe { (a.FPDFAnnot_AppendAttachmentPoints)(n, &c) };
            }
            unsafe { (a.FPDFPage_CloseAnnot)(n) };
            Ok(())
        })
    }

    pub fn anotar(&mut self, i: usize, x: f32, y: f32, texto: &str) -> Result<()> {
        self.aplicar(|d| {
            let p = d.pagina(i)?;
            let n = d.nueva_marca(&p, 1, [255, 200, 60], Rect::new(x, y, 20.0, 20.0))?;
            d.contenido(n, texto);
            unsafe { (d.api.FPDFPage_CloseAnnot)(n) };
            Ok(())
        })
    }

    pub fn cambiar_nota(&mut self, i: usize, e: &Elemento, texto: &str) -> Result<()> {
        ensure!(e.tipo.es_marca(), "Selecciona una nota");
        self.aplicar(|d| {
            let p = d.pagina(i)?;
            let n = unsafe { (d.api.FPDFPage_GetAnnot)(p.p, e.objetos[0] as c_int) };
            ensure!(!n.is_null(), "La nota cambió; vuelve a seleccionarla");
            d.contenido(n, texto);
            unsafe { (d.api.FPDFPage_CloseAnnot)(n) };
            Ok(())
        })
    }

    fn contenido(&self, n: Ptr, texto: &str) {
        let k = CString::new("Contents").unwrap();
        unsafe { (self.api.FPDFAnnot_SetStringValue)(n, k.as_ptr(), ancho(texto).as_ptr()) };
    }

    fn nueva_marca(&self, p: &Pagina, sub: c_int, c: [u8; 3], zona: Rect) -> Result<Ptr> {
        let (left, bottom, right, top) = self.paso(p).pdf_rect(&zona);
        unsafe {
            let n = (self.api.FPDFPage_CreateAnnot)(p.p, sub);
            ensure!(!n.is_null(), "No se pudo crear la marca");
            (self.api.FPDFAnnot_SetColor)(n, 0, c[0] as c_uint, c[1] as c_uint, c[2] as c_uint, 255);
            (self.api.FPDFAnnot_SetRect)(n, &RectF { left, top, right, bottom });
            (self.api.FPDFAnnot_SetFlags)(n, 4); // que se imprima
            Ok(n)
        }
    }

    /// Trazos a mano alzada.
    pub fn dibujar_trazos(&mut self, i: usize, trazos: &[Vec<(f32, f32)>], color: [u8; 3], grueso: f32) -> Result<()> {
        self.aplicar(|d| {
            let p = d.pagina(i)?;
            let paso = d.paso(&p);
            let mut z = Rect::default();
            for (x, y) in trazos.iter().flatten() {
                z = z.unir(&Rect::new(*x, *y, 0.01, 0.01));
            }
            let n = d.nueva_marca(&p, 15, color, z.crecer(grueso))?;
            unsafe {
                (d.api.FPDFAnnot_SetBorder)(n, 0.0, 0.0, grueso);
                for t in trazos.iter().filter(|t| t.len() > 1) {
                    let v: Vec<PuntoF> = t.iter().map(|(x, y)| { let q = paso.pdf(*x, *y); PuntoF { x: q.0, y: q.1 } }).collect();
                    (d.api.FPDFAnnot_AddInkStroke)(n, v.as_ptr(), v.len());
                }
                (d.api.FPDFPage_CloseAnnot)(n);
            }
            Ok(())
        })
    }

    /// Aplana: marcas y campos pasan a ser parte fija de la página y ya no se pueden cambiar.
    pub fn aplanar(&mut self) -> Result<()> {
        self.aplicar(|d| {
            for i in 0..d.paginas() {
                let p = d.pagina(i)?;
                if d.fijar_marcas(&p)? {
                    d.escribir_pagina(&p)?;
                }
                drop(p);
                let p = d.pagina(i)?;
                ensure!(unsafe { (d.api.FPDFPage_Flatten)(p.p, 0) } != 0, "No se pudo aplanar la página {}", i + 1);
            }
            Ok(())
        })
    }

    /// PDFium solo aplana marcas que traen su propio dibujo; las demás se dibujan aquí.
    fn fijar_marcas(&self, p: &Pagina) -> Result<bool> {
        let a = self.api;
        let mut hubo = false;
        unsafe {
            for k in (0..(a.FPDFPage_GetAnnotCount)(p.p)).rev() {
                let n = (a.FPDFPage_GetAnnot)(p.p, k);
                if n.is_null() {
                    continue;
                }
                let sub = (a.FPDFAnnot_GetSubtype)(n);
                let suyo = matches!(sub, 9 | 10 | 12 | 15) && (a.FPDFAnnot_GetAP)(n, 0, null_mut(), 0) <= 2;
                if suyo {
                    let (mut r, mut g, mut b, mut al) = (0, 0, 0, 255);
                    (a.FPDFAnnot_GetColor)(n, 0, &mut r, &mut g, &mut b, &mut al);
                    let pintar = |pts: &[(f32, f32)], relleno: bool, grueso: f32| {
                        let o = (a.FPDFPageObj_CreateNewPath)(pts[0].0, pts[0].1);
                        for q in &pts[1..] {
                            (a.FPDFPath_LineTo)(o, q.0, q.1);
                        }
                        (a.FPDFPath_SetDrawMode)(o, relleno as c_int * 2, !relleno as c_int);
                        (a.FPDFPageObj_SetFillColor)(o, r, g, b, 255);
                        (a.FPDFPageObj_SetStrokeColor)(o, r, g, b, 255);
                        (a.FPDFPageObj_SetStrokeWidth)(o, grueso);
                        (a.FPDFPageObj_SetLineCap)(o, 1);
                        (a.FPDFPageObj_SetLineJoin)(o, 1);
                        if relleno {
                            (a.FPDFPageObj_SetBlendMode)(o, c"Multiply".as_ptr());
                        }
                        (a.FPDFPage_InsertObject)(p.p, o);
                    };
                    for q in 0..(a.FPDFAnnot_CountAttachmentPoints)(n) {
                        let mut c = Cuad::default();
                        (a.FPDFAnnot_GetAttachmentPoints)(n, q, &mut c);
                        let medio = |t: f32| ((c.x3 + (c.x1 - c.x3) * t, c.y3 + (c.y1 - c.y3) * t), (c.x4 + (c.x2 - c.x4) * t, c.y4 + (c.y2 - c.y4) * t));
                        match sub {
                            9 => pintar(&[(c.x1, c.y1), (c.x2, c.y2), (c.x4, c.y4), (c.x3, c.y3)], true, 0.0),
                            _ => { let (u, v) = medio(if sub == 10 { 0.08 } else { 0.45 }); pintar(&[u, v], false, 1.0) }
                        }
                    }
                    let mut borde = 2.0f32;
                    let mut z = RectF::default();
                    (a.FPDFAnnot_GetRect)(n, &mut z);
                    for t in 0..(a.FPDFAnnot_GetInkListCount)(n) {
                        let c = (a.FPDFAnnot_GetInkListPath)(n, t, null_mut(), 0);
                        let mut v = vec![PuntoF::default(); c as usize];
                        (a.FPDFAnnot_GetInkListPath)(n, t, v.as_mut_ptr(), c);
                        // Folio deja la caja a un grosor de distancia del trazo.
                        borde = borde.min(v.iter().map(|q| q.x - z.left).fold(f32::MAX, f32::min).max(0.5));
                        if v.len() > 1 {
                            pintar(&v.iter().map(|q| (q.x, q.y)).collect::<Vec<_>>(), false, borde);
                        }
                    }
                }
                (a.FPDFPage_CloseAnnot)(n);
                if suyo {
                    (a.FPDFPage_RemoveAnnot)(p.p, k);
                    hubo = true;
                }
            }
        }
        Ok(hubo)
    }

    // ── Páginas ───────────────────────────────────────────────────────────────

    pub fn rotar_paginas(&mut self, cuales: &[usize], cuartos: i32) -> Result<()> {
        self.aplicar(|d| {
            for i in cuales {
                let p = d.pagina(*i)?;
                unsafe {
                    let r = (d.api.FPDFPage_GetRotation)(p.p);
                    (d.api.FPDFPage_SetRotation)(p.p, (r + cuartos).rem_euclid(4));
                }
            }
            Ok(())
        })
    }

    pub fn borrar_paginas(&mut self, cuales: &[usize]) -> Result<()> {
        let s: std::collections::BTreeSet<usize> = cuales.iter().copied().collect();
        ensure!(s.len() < self.paginas(), "Un PDF necesita al menos una página");
        self.aplicar(|d| {
            for i in s.iter().rev() {
                unsafe { (d.api.FPDFPage_Delete)(d.doc, *i as c_int) };
            }
            Ok(())
        })
    }

    /// Lleva las páginas elegidas, en orden, a quedar antes de la página `antes_de` actual.
    pub fn mover_paginas(&mut self, cuales: &[usize], antes_de: usize) -> Result<()> {
        let mut v: Vec<c_int> = cuales.iter().map(|i| *i as c_int).collect();
        v.sort();
        v.dedup();
        // PDFium cuenta el destino sin las páginas que se mueven.
        let destino = antes_de - v.iter().filter(|i| (**i as usize) < antes_de).count();
        self.aplicar(|d| {
            ensure!(
                unsafe { (d.api.FPDF_MovePages)(d.doc, v.as_ptr(), v.len() as c_ulong, destino as c_int) } != 0,
                "No se pudieron mover las páginas"
            );
            Ok(())
        })
    }

    pub fn pagina_en_blanco(&mut self, en: usize) -> Result<()> {
        let (w, h) = self.tamanos().get(en.saturating_sub(1)).copied().unwrap_or((612.0, 792.0));
        self.aplicar(|d| {
            let p = unsafe { (d.api.FPDFPage_New)(d.doc, en as c_int, w as f64, h as f64) };
            ensure!(!p.is_null(), "No se pudo crear la página");
            unsafe { (d.api.FPDF_ClosePage)(p) };
            Ok(())
        })
    }

    /// Mete páginas de otro PDF (todas si `cuales` es `None`).
    pub fn insertar(&mut self, otro: &Documento, cuales: Option<&[usize]>, en: usize) -> Result<()> {
        let v: Vec<c_int> = cuales.map(|c| c.iter().map(|i| *i as c_int).collect())
            .unwrap_or_else(|| (0..otro.paginas() as c_int).collect());
        self.aplicar(|d| {
            ensure!(
                unsafe { (d.api.FPDF_ImportPagesByIndex)(d.doc, otro.doc, v.as_ptr(), v.len() as c_ulong, en as c_int) } != 0,
                "No se pudieron copiar las páginas"
            );
            Ok(())
        })
    }

    pub fn extraer(&self, cuales: &[usize]) -> Result<Documento> {
        let mut d = Documento::nuevo()?;
        d.insertar(self, Some(cuales), 0)?;
        Ok(d)
    }

    /// Un PDF nuevo con una imagen por página, a 150 puntos por pulgada y nunca mayor que carta.
    pub fn de_imagenes(imagenes: &[Vec<u8>]) -> Result<Documento> {
        let mut d = Documento::nuevo()?;
        d.aplicar(|d| {
            for (i, datos) in imagenes.iter().enumerate() {
                let (w, h) = medidas(datos)?;
                let k = (72.0 / 150.0f32).min(612.0 / w.min(h)).min(792.0 / w.max(h));
                let (w, h) = (w * k, h * k);
                let p = unsafe { (d.api.FPDFPage_New)(d.doc, i as c_int, w as f64, h as f64) };
                ensure!(!p.is_null(), "No se pudo crear la página");
                let p = d.envolver(p);
                let o = unsafe { (d.api.FPDFPageObj_NewImageObj)(d.doc) };
                d.poner_imagen(o, datos)?;
                unsafe {
                    (d.api.FPDFPageObj_SetMatrix)(o, &Matriz { a: w, d: h, ..Default::default() });
                    (d.api.FPDFPage_InsertObject)(p.p, o);
                }
                d.escribir_pagina(&p)?;
            }
            Ok(())
        })?;
        Ok(d)
    }

    // ── Capa de texto (OCR) ───────────────────────────────────────────────────

    /// Pone texto invisible sobre la página escaneada para poder buscar, seleccionar y copiar.
    pub fn capa_texto(&mut self, paginas: &[(usize, Vec<(String, Rect)>)]) -> Result<()> {
        self.aplicar(|d| {
            let f = unsafe { (d.api.FPDFText_LoadStandardFont)(d.doc, c"Helvetica".as_ptr()) };
            ensure!(!f.is_null(), "No se pudo crear la capa de texto");
            for (i, palabras) in paginas {
                let p = d.pagina(*i)?;
                let paso = d.paso(&p);
                for (s, r) in palabras {
                    let tam = (r.h * 1.05).max(2.0);
                    let mut m = base(&paso, r.x, r.abajo() - 0.18 * r.h);
                    let o = d.objeto_texto(f, tam, &m, [0; 3], s)?;
                    let z = d.zona(o, &paso);
                    let k = if z.w > 0.1 { r.w / z.w } else { 1.0 };
                    (m.a, m.b) = (m.a * k, m.b * k);
                    unsafe {
                        (d.api.FPDFPageObj_SetMatrix)(o, &m);
                        (d.api.FPDFTextObj_SetTextRenderMode)(o, 3);
                        (d.api.FPDFPage_InsertObject)(p.p, o);
                    }
                }
                d.escribir_pagina(&p)?;
            }
            unsafe { (d.api.FPDFFont_Close)(f) };
            Ok(())
        })
    }

    // ── Formularios ───────────────────────────────────────────────────────────

    pub(crate) fn con_formulario<T>(&self, i: usize, f: impl FnOnce(Ptr, &Pagina) -> Result<T>) -> Result<T> {
        let a = self.api;
        let p = self.pagina(i)?;
        PAGINA.set(p.p);
        let mut info = formulario();
        unsafe {
            let h = (a.FPDFDOC_InitFormFillEnvironment)(self.doc, &mut info);
            ensure!(!h.is_null(), "No se pudo abrir el formulario");
            (a.FORM_OnAfterLoadPage)(p.p, h);
            let r = f(h, &p);
            (a.FORM_ForceToKillFocus)(h);
            (a.FORM_OnBeforeClosePage)(p.p, h);
            drop(p);
            (a.FPDFDOC_ExitFormFillEnvironment)(h);
            r
        }
    }

    pub fn campos(&self, i: usize) -> Result<Vec<Campo>> {
        let a = self.api;
        if unsafe { (a.FPDF_GetFormType)(self.doc) } == 0 {
            return Ok(vec![]);
        }
        self.con_formulario(i, |h, p| unsafe {
            let paso = self.paso(p);
            let mut v = vec![];
            for k in 0..(a.FPDFPage_GetAnnotCount)(p.p) {
                let n = (a.FPDFPage_GetAnnot)(p.p, k);
                if n.is_null() {
                    continue;
                }
                let tipo = match (a.FPDFAnnot_GetFormFieldType)(h, n) {
                    2 => Some(TipoCampo::Casilla),
                    3 => Some(TipoCampo::Opcion),
                    4 | 5 => Some(TipoCampo::Lista),
                    6 => Some(TipoCampo::Texto),
                    _ => None,
                };
                if let Some(tipo) = tipo {
                    let mut r = RectF::default();
                    (a.FPDFAnnot_GetRect)(n, &mut r);
                    let fl = (a.FPDFAnnot_GetFormFieldFlags)(h, n);
                    let alterno = leer_ancho(|b, l| (a.FPDFAnnot_GetFormFieldAlternateName)(h, n, b, l));
                    let nombre = if alterno.is_empty() { leer_ancho(|b, l| (a.FPDFAnnot_GetFormFieldName)(h, n, b, l)) } else { alterno };
                    v.push(Campo {
                        tipo, nombre, zona: paso.ver_rect(r.left, r.bottom, r.right, r.top),
                        valor: leer_ancho(|b, l| (a.FPDFAnnot_GetFormFieldValue)(h, n, b, l)),
                        marcado: (a.FPDFAnnot_IsChecked)(h, n) == 1,
                        opciones: (0..(a.FPDFAnnot_GetOptionCount)(h, n).max(0))
                            .map(|o| leer_ancho(|b, l| (a.FPDFAnnot_GetOptionLabel)(h, n, o, b, l))).collect(),
                        varias_lineas: tipo == TipoCampo::Texto && fl & (1 << 12) != 0,
                        solo_lectura: fl & 1 != 0,
                    });
                }
                (a.FPDFPage_CloseAnnot)(n);
            }
            Ok(v)
        })
    }

    /// Llena un campo como lo haría una persona: clic, escribir y salir. `valor` es el texto, la
    /// opción de una lista o, en casillas, cualquier cosa (se alternan).
    pub fn llenar(&mut self, i: usize, c: &Campo, valor: &str) -> Result<()> {
        ensure!(!c.solo_lectura, "Ese campo es de solo lectura");
        self.aplicar(|d| {
            d.con_formulario(i, |h, p| unsafe {
                let a = d.api;
                let (x, y) = d.paso(p).pdf(c.zona.x + c.zona.w / 2.0, c.zona.y + c.zona.h / 2.0);
                let (x, y) = (x as f64, y as f64);
                (a.FORM_OnMouseMove)(h, p.p, 0, x, y);
                (a.FORM_OnLButtonDown)(h, p.p, 0, x, y);
                (a.FORM_OnLButtonUp)(h, p.p, 0, x, y);
                match c.tipo {
                    TipoCampo::Texto => {
                        (a.FORM_SelectAllText)(h, p.p);
                        (a.FORM_ReplaceSelection)(h, p.p, ancho(valor).as_ptr());
                    }
                    TipoCampo::Lista => {
                        let k = c.opciones.iter().position(|o| o == valor).context("Esa opción no existe")?;
                        (a.FORM_SetIndexSelected)(h, p.p, k as c_int, 1);
                    }
                    _ => {}
                }
                Ok(())
            })
        })
    }
}

/// Matriz para escribir texto derecho, tal como se ve, con la línea base en (x, y).
fn base(paso: &Paso, x: f32, y: f32) -> Matriz {
    let (o, u, v) = (paso.pdf(x, y), paso.pdf(x + 1.0, y), paso.pdf(x, y - 1.0));
    Matriz { a: u.0 - o.0, b: u.1 - o.1, c: v.0 - o.0, d: v.1 - o.1, e: o.0, f: o.1 }
}

/// Ancho y alto de una imagen ya derecha según su orientación EXIF.
pub fn medidas(datos: &[u8]) -> Result<(f32, f32)> {
    use image::ImageDecoder;
    let mut d = image::ImageReader::new(std::io::Cursor::new(datos)).with_guessed_format()?
        .into_decoder().context("Ese archivo no es una imagen PNG, JPG o WebP")?;
    let (w, h) = d.dimensions();
    use image::metadata::Orientation::*;
    Ok(match d.orientation()? {
        Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH => (h as f32, w as f32),
        _ => (w as f32, h as f32),
    })
}

/// Convierte un nombre en una firma manuscrita, en PNG transparente y recortado.
pub fn firma_de_texto(nombre: &str, color: [u8; 3]) -> Result<Vec<u8>> {
    ensure!(!nombre.trim().is_empty(), "Escribe tu nombre");
    let mut d = Documento::nuevo()?;
    d.aplicar(|d| {
        let p = d.envolver(unsafe { (d.api.FPDFPage_New)(d.doc, 0, 60.0 + 40.0 * nombre.chars().count() as f64, 160.0) });
        let f = d.cargar_fuente(CAVEAT)?;
        let m = Matriz { a: 1.0, d: 1.0, e: 30.0, f: 60.0, ..Default::default() };
        unsafe { (d.api.FPDFPage_InsertObject)(p.p, d.objeto_texto(f, 72.0, &m, [0; 3], nombre.trim())?) };
        d.escribir_pagina(&p)
    })?;
    firma_de_imagen(&d.dibujar(0, 4.0, Tono::Papel)?, Some(color))
}

/// Quita el papel blanco de una foto de la firma y la recorta. Con `color`, la tiñe de tinta.
pub fn firma_de_imagen(m: &Mapa, color: Option<[u8; 3]>) -> Result<Vec<u8>> {
    let mut px = m.rgba.clone();
    // El papel de una foto nunca es blanco puro: se toma como fondo la luz más común.
    let luz = |p: &[u8]| (p[0] as u32 * 3 + p[1] as u32 * 6 + p[2] as u32) / 10;
    let mut h = [0u32; 256];
    px.as_chunks::<4>().0.iter().filter(|p| p[3] > 128).for_each(|p| h[luz(p) as usize] += 1);
    let fondo = (100..256).max_by_key(|i| h[*i]).unwrap_or(255) as f32;
    let (claro, oscuro) = (fondo * 0.88, fondo * 0.5);
    let (mut x0, mut y0, mut x1, mut y1) = (m.ancho, m.alto, 0, 0);
    for (i, p) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let a = ((claro - luz(p) as f32) / (claro - oscuro)).clamp(0.0, 1.0) * p[3] as f32;
        p[3] = a as u8;
        if let Some(c) = color {
            p[..3].copy_from_slice(&c);
        }
        if a > 40.0 {
            let (x, y) = (i % m.ancho, i / m.ancho);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
    }
    ensure!(x1 > x0 && y1 > y0, "No se ve ninguna firma en la imagen");
    let (w, al) = (x1 - x0 + 1, y1 - y0 + 1);
    let mut rgba = Vec::with_capacity(w * al * 4);
    for y in y0..=y1 {
        rgba.extend_from_slice(&px[(y * m.ancho + x0) * 4..(y * m.ancho + x1 + 1) * 4]);
    }
    Mapa { ancho: w, alto: al, rgba }.png()
}

thread_local!(static PAGINA: std::cell::Cell<Ptr> = const { std::cell::Cell::new(null_mut()) });

fn formulario() -> InfoFormulario {
    use crate::ffi::Hora;
    use std::ffi::c_char;
    unsafe extern "C" fn invalidar(_: Ptr, _: Ptr, _: f64, _: f64, _: f64, _: f64) {}
    unsafe extern "C" fn cursor(_: Ptr, _: c_int) {}
    unsafe extern "C" fn reloj(_: Ptr, _: c_int, _: Ptr) -> c_int { 1 }
    unsafe extern "C" fn parar(_: Ptr, _: c_int) {}
    unsafe extern "C" fn hora(_: Ptr) -> Hora { Hora([0; 8]) }
    unsafe extern "C" fn pagina(_: Ptr, _: Ptr, _: c_int) -> Ptr { PAGINA.get() }
    unsafe extern "C" fn actual(_: Ptr, _: Ptr) -> Ptr { PAGINA.get() }
    unsafe extern "C" fn giro(_: Ptr, _: Ptr) -> c_int { 0 }
    unsafe extern "C" fn accion(_: Ptr, _: *const c_char) {}
    let n = null_mut();
    InfoFormulario {
        version: 1, release: n, invalidate: invalidar, output_rect: n, set_cursor: cursor,
        set_timer: reloj, kill_timer: parar, local_time: hora, on_change: n, get_page: pagina,
        get_current_page: actual, get_rotation: giro, named_action: accion, text_focus: n,
        do_uri: n, do_goto: n, resto: [n; 24],
    }
}

/// Un renglón con su formato, para convertir a otros formatos.
pub(crate) struct Linea {
    pub zona: Rect,
    pub tam: f32,
    pub tramos: Vec<(String, Estilo)>,
}

impl Documento {
    pub(crate) fn lineas(&self, i: usize) -> Result<Vec<Linea>> {
        let p = self.pagina(i)?;
        let paso = self.paso(&p);
        let t = self.texto_de(&p)?;
        Ok(self.renglones(&t, &paso).iter().map(|g| {
            let mut tramos: Vec<(String, Estilo)> = vec![];
            let mut estilos: HashMap<Ptr, Estilo> = HashMap::new();
            let mut e = Estilo::default();
            for (l, o) in &g.letras {
                if !o.is_null() {
                    e = *estilos.entry(*o).or_insert_with(|| self.estilo_parecido(*o));
                }
                match tramos.last_mut() {
                    Some(u) if u.1 == e => u.0.push(l.c),
                    _ => tramos.push((l.c.into(), e)),
                }
            }
            Linea {
                zona: g.letras.iter().filter(|l| !l.1.is_null()).fold(Rect::default(), |z, l| z.unir(&l.0.r)),
                tam: self.tam_visible(g.objs[0]),
                tramos,
            }
        }).collect())
    }
}
