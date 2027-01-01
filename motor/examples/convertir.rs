//! Convierte desde la terminal: cargo run -p motor --example convertir -- entrada.pdf salida.epub
use motor::{convertir::*, epub::Libro, pdf::Documento};
fn main() -> anyhow::Result<()> {
    let a: Vec<std::path::PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    anyhow::ensure!(a.len() == 2, "Uso: convertir entrada salida");
    let x = motor::biblioteca::extension(&a[1]);
    let f = Formato::TODOS.into_iter().find(|f| f.extension() == x).ok_or_else(|| anyhow::anyhow!("No conozco .{x}"))?;
    if motor::biblioteca::extension(&a[0]) == "epub" {
        de_epub(&mut Libro::abrir(&a[0])?, f, &a[1])?;
    } else {
        let d = Documento::abrir(&a[0], None)?;
        de_pdf(&d, f, &a[1], &(0..d.paginas()).collect::<Vec<_>>())?;
    }
    Ok(())
}
