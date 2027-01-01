//! Motor de documentos de Folio, sin interfaz.
pub mod biblioteca;
pub mod convertir;
pub mod editar;
pub mod epub;
mod ffi;
pub mod ocr;
pub mod pdf;

use anyhow::{Context, Result};
use std::path::Path;

/// Escribe en un archivo vecino y lo cambia de nombre al final: nunca queda un archivo a medias.
pub fn escribir_seguro(ruta: &Path, datos: &[u8]) -> Result<()> {
    use std::io::Write;
    // Si es un enlace simbólico, se escribe en el archivo real y el enlace se conserva.
    let real = std::fs::canonicalize(ruta).unwrap_or_else(|_| ruta.to_path_buf());
    let dir = real.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let nombre = real.file_name().context("Falta el nombre del archivo")?.to_string_lossy();
    let tmp = dir.join(format!(".{nombre}.{}.tmp", std::process::id()));
    let hecho = (|| -> Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(datos)?;
        f.sync_all()?;
        if let Ok(m) = std::fs::metadata(&real) {
            std::fs::set_permissions(&tmp, m.permissions())?;
        }
        Ok(std::fs::rename(&tmp, &real)?)
    })();
    if hecho.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    hecho.with_context(|| format!("No se pudo guardar en {}", ruta.display()))
}
