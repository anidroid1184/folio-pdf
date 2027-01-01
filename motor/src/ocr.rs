//! Reconocer texto en páginas escaneadas con Tesseract, el OCR libre de referencia.
//! Tesseract corre como programa aparte: varias páginas a la vez y sin bloquear PDFium.

use crate::pdf::{Mapa, Rect};
use anyhow::{Context, Result, bail};
use std::io::Write;
use std::process::{Command, Stdio};

/// Resolución con la que mejor trabaja Tesseract.
pub const PUNTOS: f32 = 300.0;

pub fn idiomas() -> Vec<String> {
    Command::new("tesseract").arg("--list-langs").output().ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().skip(1)
            .map(str::trim).filter(|l| !l.is_empty() && *l != "osd").map(String::from).collect())
        .unwrap_or_default()
}

/// Lee una página dibujada a `PUNTOS` y devuelve cada palabra con su zona en puntos.
pub fn leer(m: &Mapa, idioma: &str) -> Result<Vec<(String, Rect)>> {
    let mut pgm = format!("P5\n{} {}\n255\n", m.ancho, m.alto).into_bytes();
    pgm.extend(m.rgba.as_chunks::<4>().0.iter().map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as u8));
    let mut h = Command::new("tesseract")
        .args(["stdin", "stdout", "-l", idioma, "--dpi", "300", "--psm", "3", "tsv"])
        .env("OMP_THREAD_LIMIT", "1") // el reparto va por páginas, que rinde más
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().context("Falta Tesseract. Instálalo con: sudo apt install tesseract-ocr tesseract-ocr-spa")?;
    let mut entrada = h.stdin.take().unwrap();
    let hilo = std::thread::spawn(move || entrada.write_all(&pgm));
    let s = h.wait_with_output()?;
    let _ = hilo.join();
    if !s.status.success() {
        bail!("Tesseract falló: {}", String::from_utf8_lossy(&s.stderr).lines().next().unwrap_or("sin detalle"));
    }
    Ok(palabras(&String::from_utf8_lossy(&s.stdout), 72.0 / PUNTOS))
}

fn palabras(tsv: &str, k: f32) -> Vec<(String, Rect)> {
    // El alto de cada palabra se toma de su renglón: así el texto invisible queda parejo.
    let mut renglon = Rect::default();
    let mut v = vec![];
    for l in tsv.lines().skip(1) {
        let c: Vec<&str> = l.splitn(12, '\t').collect();
        if c.len() < 11 {
            continue;
        }
        let n = |i: usize| c[i].parse::<f32>().unwrap_or(0.0) * k;
        let r = Rect::new(n(6), n(7), n(8), n(9));
        match c[0] {
            "4" => renglon = r,
            "5" if c.len() == 12 => {
                let s = c[11].trim();
                if s.is_empty() || c[10].parse::<f32>().unwrap_or(0.0) < 25.0 {
                    continue;
                }
                let alto = if renglon.h > 0.0 && renglon.h < r.h * 2.5 { (renglon.y, renglon.h) } else { (r.y, r.h) };
                v.push((s.to_string(), Rect::new(r.x, alto.0, r.w, alto.1)));
            }
            _ => {}
        }
    }
    v
}
