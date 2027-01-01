//! La biblioteca: qué documentos hay, de qué tratan y por dónde va la lectura.
//! Todo queda en una base SQLite local; los archivos no se copian ni se mueven solos.

use crate::epub::{self, Libro};
use crate::pdf::{Documento, PideClave, Tono};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const OFICINA: &[&str] = &["docx", "doc", "odt", "rtf", "pptx", "ppt", "odp", "xlsx", "xls", "ods"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ficha {
    pub id: i64,
    pub ruta: PathBuf,
    pub titulo: String,
    pub autor: String,
    pub tipo: String,
    pub paginas: i64,
    pub bytes: i64,
    pub abierto: i64,
    pub avance: f64,
    pub favorito: bool,
    /// Un PDF sin texto: candidato a OCR.
    pub escaneado: bool,
    pub problema: String,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Filtro {
    #[default]
    Todos,
    Leyendo,
    Favoritos,
    SinAbrir,
    Escaneados,
    Repetidos,
    Etiqueta(String),
    Carpeta(PathBuf),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Orden {
    #[default]
    Recientes,
    Nombre,
    Tamano,
}

#[derive(Clone, Debug)]
pub struct Cita {
    pub ficha: Ficha,
    pub pagina: usize,
    pub fragmento: String,
}

pub struct Biblioteca {
    db: Connection,
    portadas: PathBuf,
}

fn ahora() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

const CAMPOS: &str = "id, ruta, titulo, autor, tipo, paginas, bytes, abierto, avance, favorito, escaneado, problema";
fn ficha(r: &Row) -> rusqlite::Result<Ficha> {
    Ok(Ficha {
        id: r.get(0)?, ruta: PathBuf::from(r.get::<_, String>(1)?), titulo: r.get(2)?, autor: r.get(3)?, tipo: r.get(4)?,
        paginas: r.get(5)?, bytes: r.get(6)?, abierto: r.get(7)?, avance: r.get(8)?, favorito: r.get(9)?,
        escaneado: r.get(10)?, problema: r.get(11)?,
    })
}

impl Biblioteca {
    /// `datos` guarda la base y `cache` las portadas, que se pueden borrar sin perder nada.
    pub fn abrir(datos: &Path, cache: &Path) -> Result<Self> {
        std::fs::create_dir_all(datos)?;
        let portadas = cache.join("portadas");
        std::fs::create_dir_all(&portadas)?;
        let db = Connection::open(datos.join("biblioteca.db"))?;
        db.busy_timeout(std::time::Duration::from_secs(10))?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS docs (
                id INTEGER PRIMARY KEY, ruta TEXT UNIQUE NOT NULL, titulo TEXT NOT NULL, autor TEXT NOT NULL DEFAULT '',
                tipo TEXT NOT NULL, paginas INTEGER NOT NULL DEFAULT 0, bytes INTEGER NOT NULL DEFAULT 0,
                modificado INTEGER NOT NULL DEFAULT 0, huella TEXT NOT NULL DEFAULT '', agregado INTEGER NOT NULL DEFAULT 0,
                abierto INTEGER NOT NULL DEFAULT 0, lugar TEXT NOT NULL DEFAULT '', avance REAL NOT NULL DEFAULT 0,
                favorito INTEGER NOT NULL DEFAULT 0, escaneado INTEGER NOT NULL DEFAULT 0, problema TEXT NOT NULL DEFAULT '');
             CREATE TABLE IF NOT EXISTS etiquetas (doc INTEGER NOT NULL REFERENCES docs(id) ON DELETE CASCADE, nombre TEXT NOT NULL COLLATE NOCASE, PRIMARY KEY (doc, nombre));
             CREATE TABLE IF NOT EXISTS carpetas (ruta TEXT PRIMARY KEY);
             CREATE VIRTUAL TABLE IF NOT EXISTS textos USING fts5(texto, doc UNINDEXED, pagina UNINDEXED, tokenize = \"unicode61 remove_diacritics 2\");",
        )?;
        Ok(Self { db, portadas })
    }

    pub fn carpetas(&self) -> Result<Vec<PathBuf>> {
        let mut q = self.db.prepare("SELECT ruta FROM carpetas ORDER BY ruta")?;
        Ok(q.query_map([], |r| Ok(PathBuf::from(r.get::<_, String>(0)?)))?.collect::<Result<_, _>>()?)
    }
    pub fn agregar_carpeta(&self, r: &Path) -> Result<()> {
        self.db.execute("INSERT OR IGNORE INTO carpetas VALUES (?1)", [r.to_string_lossy()])?;
        Ok(())
    }
    /// Deja de seguir una carpeta. Los archivos quedan donde están.
    pub fn quitar_carpeta(&self, r: &Path) -> Result<()> {
        self.db.execute("DELETE FROM carpetas WHERE ruta = ?1", [r.to_string_lossy()])?;
        let quedan = self.carpetas()?;
        for f in self.listar(&Filtro::Carpeta(r.into()), "", Orden::Nombre)? {
            if !quedan.iter().any(|c| f.ruta.starts_with(c)) {
                self.olvidar(f.id)?;
            }
        }
        Ok(())
    }

    pub fn olvidar(&self, id: i64) -> Result<()> {
        self.db.execute("DELETE FROM textos WHERE doc = ?1", [id])?;
        self.db.execute("DELETE FROM docs WHERE id = ?1", [id])?;
        let _ = std::fs::remove_file(self.portada(id));
        Ok(())
    }

    pub fn portada(&self, id: i64) -> PathBuf {
        self.portadas.join(format!("{id}.jpg"))
    }

    pub fn ficha_de(&self, ruta: &Path) -> Result<Option<Ficha>> {
        Ok(self.db.query_row(&format!("SELECT {CAMPOS} FROM docs WHERE ruta = ?1"), [ruta.to_string_lossy()], ficha).optional()?)
    }

    pub fn listar(&self, f: &Filtro, nombre: &str, o: Orden) -> Result<Vec<Ficha>> {
        let (donde, dato) = match f {
            Filtro::Todos => ("1", String::new()),
            Filtro::Leyendo => ("abierto > 0", String::new()),
            Filtro::Favoritos => ("favorito", String::new()),
            Filtro::SinAbrir => ("abierto = 0", String::new()),
            Filtro::Escaneados => ("escaneado", String::new()),
            Filtro::Repetidos => ("huella IN (SELECT huella FROM docs WHERE huella <> '' GROUP BY huella HAVING count(*) > 1)", String::new()),
            Filtro::Etiqueta(e) => ("id IN (SELECT doc FROM etiquetas WHERE nombre = ?1)", e.clone()),
            Filtro::Carpeta(r) => ("substr(ruta, 1, length(?1)) = ?1", format!("{}/", r.to_string_lossy().trim_end_matches('/'))),
        };
        let orden = match (f, o) {
            (Filtro::Repetidos, _) => "huella, agregado",
            (Filtro::Leyendo, Orden::Recientes) => "abierto DESC",
            (_, Orden::Recientes) => "max(abierto, modificado) DESC",
            (_, Orden::Nombre) => "titulo COLLATE NOCASE",
            (_, Orden::Tamano) => "bytes DESC",
        };
        let mut q = self.db.prepare(&format!("SELECT {CAMPOS} FROM docs WHERE {donde} AND (?1 = ?1) ORDER BY {orden}"))?;
        let plano = |s: &str| s.chars().map(crate::pdf::plano).collect::<String>();
        let busca = plano(nombre.trim());
        let v: Vec<Ficha> = q.query_map([dato], ficha)?.collect::<Result<_, _>>()?;
        Ok(v.into_iter().filter(|f| {
            let t = plano(&format!("{} {} {}", f.titulo, f.autor, f.ruta.file_name().unwrap_or_default().to_string_lossy()));
            busca.split(' ').all(|p| t.contains(p))
        }).collect())
    }

    /// Busca dentro de todos los documentos.
    pub fn buscar(&self, frase: &str) -> Result<Vec<Cita>> {
        // Cada palabra va entre comillas para que los signos no se lean como operadores.
        let q: Vec<String> = frase.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()).map(|p| format!("\"{p}\"*")).collect();
        if q.is_empty() {
            return Ok(vec![]);
        }
        let campos = CAMPOS.split(", ").map(|c| format!("d.{c}")).collect::<Vec<_>>().join(", ");
        let mut st = self.db.prepare(&format!(
            "SELECT {campos}, t.pagina, snippet(textos, 0, '\u{1}', '\u{2}', '…', 18) FROM textos t JOIN docs d ON d.id = t.doc WHERE textos MATCH ?1 ORDER BY rank LIMIT 120"
        ))?;
        Ok(st.query_map([q.join(" ")], |r| {
            Ok(Cita { ficha: ficha(r)?, pagina: r.get::<_, i64>(12)? as usize, fragmento: r.get::<_, String>(13)?.split_whitespace().collect::<Vec<_>>().join(" ") })
        })?.collect::<Result<_, _>>()?)
    }

    pub fn etiquetas(&self) -> Result<Vec<(String, i64)>> {
        let mut q = self.db.prepare("SELECT nombre, count(*) FROM etiquetas GROUP BY nombre ORDER BY nombre")?;
        Ok(q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)
    }
    pub fn etiquetas_de(&self, id: i64) -> Result<Vec<String>> {
        let mut q = self.db.prepare("SELECT nombre FROM etiquetas WHERE doc = ?1 ORDER BY nombre")?;
        Ok(q.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?)
    }
    pub fn etiquetar(&self, id: i64, nombres: &[String]) -> Result<()> {
        let t = self.db.unchecked_transaction()?;
        t.execute("DELETE FROM etiquetas WHERE doc = ?1", [id])?;
        for n in nombres.iter().map(|n| n.trim()).filter(|n| !n.is_empty()) {
            t.execute("INSERT OR IGNORE INTO etiquetas VALUES (?1, ?2)", params![id, n])?;
        }
        Ok(t.commit()?)
    }
    pub fn favorito(&self, id: i64, si: bool) -> Result<()> {
        self.db.execute("UPDATE docs SET favorito = ?2 WHERE id = ?1", params![id, si])?;
        Ok(())
    }

    /// Recuerda dónde quedó la lectura.
    pub fn guardar_lugar(&self, ruta: &Path, lugar: &str, avance: f64) -> Result<()> {
        self.db.execute("UPDATE docs SET lugar = ?2, avance = ?3, abierto = ?4 WHERE ruta = ?1", params![ruta.to_string_lossy(), lugar, avance, ahora()])?;
        Ok(())
    }
    pub fn lugar(&self, ruta: &Path) -> Result<String> {
        Ok(self.db.query_row("SELECT lugar FROM docs WHERE ruta = ?1", [ruta.to_string_lossy()], |r| r.get(0)).optional()?.unwrap_or_default())
    }

    /// Mueve o renombra el archivo real y actualiza la ficha. Nunca pisa otro archivo.
    pub fn mover(&self, id: i64, destino: &Path) -> Result<()> {
        let de: String = self.db.query_row("SELECT ruta FROM docs WHERE id = ?1", [id], |r| r.get(0))?;
        ensure!(!destino.exists(), "Ya existe un archivo llamado {}", destino.file_name().unwrap_or_default().to_string_lossy());
        if std::fs::rename(&de, destino).is_err() {
            // Otro disco: se copia completo y solo entonces se quita el original.
            std::fs::copy(&de, destino).context("No se pudo mover el archivo")?;
            std::fs::remove_file(&de)?;
        }
        self.db.execute("DELETE FROM docs WHERE ruta = ?1", [destino.to_string_lossy()])?;
        self.db.execute("UPDATE docs SET ruta = ?2, titulo = CASE WHEN titulo = ?3 THEN ?4 ELSE titulo END WHERE id = ?1",
            params![id, destino.to_string_lossy(), tallo(Path::new(&de)), tallo(destino)])?;
        Ok(())
    }

    // ── Indexar ───────────────────────────────────────────────────────────────

    /// Recorre las carpetas y pone al día la biblioteca. Avisa (hechos, total, nombre).
    pub fn actualizar(&self, mut aviso: impl FnMut(usize, usize, &str)) -> Result<()> {
        let mut hay = vec![];
        for c in self.carpetas()? {
            recorrer(&c, 0, &mut hay);
        }
        let vivos: HashSet<&PathBuf> = hay.iter().map(|h| &h.0).collect();
        let mut q = self.db.prepare("SELECT id, ruta, modificado, bytes FROM docs")?;
        let previos: Vec<(i64, PathBuf, i64, i64)> = q.query_map([], |r| Ok((r.get(0)?, PathBuf::from(r.get::<_, String>(1)?), r.get(2)?, r.get(3)?)))?.collect::<Result<_, _>>()?;
        drop(q);
        let al_dia: HashSet<&PathBuf> = previos.iter().filter(|p| hay.iter().any(|h| h.0 == p.1 && h.1 == p.2 && h.2 == p.3)).map(|p| &p.1).collect();
        let faltan: Vec<&(PathBuf, i64, i64)> = hay.iter().filter(|h| !al_dia.contains(&h.0)).collect();
        let mut perdidos: Vec<(i64, String)> = vec![];
        for (id, r, _, _) in &previos {
            if !vivos.contains(r) && !r.exists() {
                let h: String = self.db.query_row("SELECT huella FROM docs WHERE id = ?1", [id], |r| r.get(0))?;
                perdidos.push((*id, h));
            }
        }
        for (i, (r, m, b)) in faltan.iter().enumerate() {
            aviso(i, faltan.len(), &tallo(r));
            self.indexar(r, *m, *b, &mut perdidos)?;
        }
        for (id, _) in perdidos {
            self.olvidar(id)?;
        }
        aviso(faltan.len(), faltan.len(), "");
        Ok(())
    }

    /// Pone al día un solo archivo, por ejemplo al abrirlo o después de guardarlo.
    pub fn indexar_uno(&self, ruta: &Path) -> Result<()> {
        let (m, b) = datos(ruta)?;
        let igual: bool = self.db.query_row("SELECT count(*) FROM docs WHERE ruta = ?1 AND modificado = ?2 AND bytes = ?3", params![ruta.to_string_lossy(), m, b], |r| r.get::<_, i64>(0))? > 0;
        if igual { Ok(()) } else { self.indexar(ruta, m, b, &mut vec![]) }
    }

    fn indexar(&self, r: &Path, modificado: i64, bytes: i64, perdidos: &mut Vec<(i64, String)>) -> Result<()> {
        let tipo = extension(r);
        let huella = match std::fs::read(r) {
            Ok(d) => format!("{bytes}-{}", crate::convertir::huella(&d)),
            Err(_) => String::new(),
        };
        // Si un archivo desaparece y aparece igual en otro lado, se movió: conserva avance y etiquetas.
        if let Some(k) = perdidos.iter().position(|p| !huella.is_empty() && p.1 == huella) {
            let (id, _) = perdidos.remove(k);
            self.db.execute("UPDATE docs SET ruta = ?2, modificado = ?3 WHERE id = ?1", params![id, r.to_string_lossy(), modificado])?;
            return Ok(());
        }
        // Primero queda anotado como ilegible: si el archivo tumba el proceso, no se vuelve a intentar.
        self.db.execute(
            "INSERT INTO docs (ruta, titulo, tipo, bytes, modificado, huella, agregado, problema) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'No se pudo leer')
             ON CONFLICT(ruta) DO UPDATE SET bytes = ?4, modificado = ?5, huella = ?6, problema = 'No se pudo leer'",
            params![r.to_string_lossy(), tallo(r), tipo, bytes, modificado, huella, ahora()],
        )?;
        let id: i64 = self.db.query_row("SELECT id FROM docs WHERE ruta = ?1", [r.to_string_lossy()], |r| r.get(0))?;
        let l = match leer(r, &tipo) {
            Ok(l) => l,
            Err(e) => {
                let m = if e.is::<PideClave>() { "Con contraseña".into() } else { e.to_string() };
                self.db.execute("UPDATE docs SET problema = ?2 WHERE id = ?1", params![id, m])?;
                return Ok(());
            }
        };
        let t = self.db.unchecked_transaction()?;
        t.execute("DELETE FROM textos WHERE doc = ?1", [id])?;
        for (i, s) in l.textos.iter().enumerate().filter(|s| !s.1.trim().is_empty()) {
            t.execute("INSERT INTO textos (texto, doc, pagina) VALUES (?1, ?2, ?3)", params![s, id, i as i64])?;
        }
        let letras: usize = l.textos.iter().map(|s| s.trim().len()).sum();
        t.execute("UPDATE docs SET titulo = ?2, autor = ?3, paginas = ?4, escaneado = ?5, problema = '' WHERE id = ?1",
            params![id, if util(&l.titulo) { l.titulo } else { tallo(r) }, l.autor, l.textos.len() as i64, tipo == "pdf" && letras < 20 * l.textos.len()])?;
        t.commit()?;
        if let Some(p) = l.portada {
            let _ = std::fs::write(self.portada(id), p);
        }
        Ok(())
    }
}

/// Muchos PDF traen de título basura como "Microsoft Word - final2.doc".
fn util(t: &str) -> bool {
    let m = t.to_lowercase();
    t.trim().len() > 3 && !m.starts_with("microsoft") && !m.contains("untitled") && !m.contains("sin título")
        && ![".doc", ".docx", ".dvi", ".tex", ".indd", ".qxd", ".ppt"].iter().any(|e| m.ends_with(e))
}

struct Lectura {
    titulo: String,
    autor: String,
    textos: Vec<String>,
    portada: Option<Vec<u8>>,
}

fn leer(r: &Path, tipo: &str) -> Result<Lectura> {
    match tipo {
        "pdf" => {
            let d = Documento::abrir(r, None)?;
            let n = d.paginas();
            ensure!(n > 0, "No tiene páginas");
            let (w, _) = d.tamanos()[0];
            Ok(Lectura {
                titulo: d.meta("Title"), autor: d.meta("Author"),
                // Una página dañada no impide leer las demás.
                textos: (0..n).map(|i| d.texto(i).unwrap_or_default()).collect(),
                portada: d.dibujar(0, 320.0 / w, Tono::Papel).and_then(|m| m.jpeg(82)).ok(),
            })
        }
        "epub" => {
            let mut l = Libro::abrir(r)?;
            let portada = l.portada().and_then(|d| reducir(&d).ok());
            Ok(Lectura { titulo: l.titulo.clone(), autor: l.autor.clone(), portada, textos: (0..l.capitulos.len()).map(|i| l.texto(i).unwrap_or_default()).collect() })
        }
        _ => {
            // Los formatos modernos de oficina son un zip con XML: se lee el texto sin abrir LibreOffice.
            let dentro = match tipo { "docx" => "word/document.xml", "odt" | "odp" | "ods" => "content.xml", _ => "" };
            let texto = if dentro.is_empty() { String::new() } else {
                let mut z = zip::ZipArchive::new(std::io::Cursor::new(std::fs::read(r)?)).context("Archivo dañado")?;
                let x = epub::leer(&mut z, dentro)?.replace("</w:p>", " ").replace("</text:p>", " ");
                x.split('<').filter_map(|p| p.split_once('>').map(|p| p.1)).collect()
            };
            Ok(Lectura { titulo: String::new(), autor: String::new(), textos: vec![texto], portada: None })
        }
    }
}

fn reducir(d: &[u8]) -> Result<Vec<u8>> {
    let m = image::load_from_memory(d)?.thumbnail(320, 480).to_rgba8();
    crate::pdf::Mapa { ancho: m.width() as usize, alto: m.height() as usize, rgba: m.into_raw() }.jpeg(82)
}

fn tallo(r: &Path) -> String {
    r.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}
pub fn extension(r: &Path) -> String {
    r.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}
fn datos(r: &Path) -> Result<(i64, i64)> {
    let m = std::fs::metadata(r)?;
    Ok((m.modified()?.duration_since(UNIX_EPOCH)?.as_secs() as i64, m.len() as i64))
}

fn recorrer(dir: &Path, nivel: usize, v: &mut Vec<(PathBuf, i64, i64)>) {
    if nivel > 12 {
        return;
    }
    let Ok(l) = std::fs::read_dir(dir) else { return };
    for e in l.flatten() {
        let (r, Ok(t)) = (e.path(), e.file_type()) else { continue };
        let n = e.file_name();
        let n = n.to_string_lossy();
        if n.starts_with('.') || n.starts_with("~$") || t.is_symlink() {
            continue;
        }
        if t.is_dir() {
            if !matches!(&*n, "node_modules" | "target" | "venv" | "__pycache__" | "snap") {
                recorrer(&r, nivel + 1, v);
            }
        } else {
            let x = extension(&r);
            if (x == "pdf" || x == "epub" || OFICINA.contains(&x.as_str()))
                && let Ok((m, b)) = datos(&r)
            {
                v.push((r, m, b));
            }
        }
    }
}
