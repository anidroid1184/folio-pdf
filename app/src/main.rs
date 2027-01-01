//! Folio: leer, editar y organizar PDF y EPUB en Ubuntu.
mod dialogos;
mod doc_vista;
mod firmas;
mod libro_vista;
mod lienzo;
mod obrero;
mod paginas;
mod ventana;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::path::PathBuf;

pub const ID: &str = "io.github.anidroid1184.Folio";

pub fn datos() -> PathBuf {
    glib::user_data_dir().join("folio-pdf")
}
pub fn cache() -> PathBuf {
    glib::user_cache_dir().join("folio-pdf")
}

/// Corre aparte para que un archivo dañado no tumbe la ventana. Escribe «hechos total nombre».
fn indexar() -> anyhow::Result<()> {
    use std::io::Write;
    let b = motor::biblioteca::Biblioteca::abrir(&datos(), &cache())?;
    b.actualizar(|i, n, t| {
        println!("{i}\t{n}\t{}", t.replace(['\n', '\t'], " "));
        let _ = std::io::stdout().flush();
    })
}

fn main() -> glib::ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--indexar") {
        return match indexar() {
            Ok(()) => glib::ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                glib::ExitCode::FAILURE
            }
        };
    }
    gio::resources_register_include!("folio.gresource").expect("recursos");
    glib::set_application_name("Folio");
    let app = adw::Application::builder().application_id(ID).resource_base_path("/io/github/anidroid1184/Folio").flags(gio::ApplicationFlags::HANDLES_OPEN).build();
    app.connect_startup(|app| {
        let css = gtk::CssProvider::new();
        css.load_from_string(include_str!("estilo.css"));
        gtk::style_context_add_provider_for_display(&gdk::Display::default().expect("pantalla"), &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        for (a, t) in [
            ("win.abrir", &["<Ctrl>o"][..]), ("win.cerrar", &["<Ctrl>w"]), ("win.pantalla", &["F11"]), ("win.biblioteca", &["<Ctrl>l"]),
            ("doc.guardar", &["<Ctrl>s"]), ("doc.guardar-como", &["<Ctrl><Shift>s"]), ("doc.imprimir", &["<Ctrl>p"]), ("doc.buscar", &["<Ctrl>f"]), ("doc.siguiente", &["<Ctrl>g", "F3"]),
            ("doc.deshacer", &["<Ctrl>z"]), ("doc.rehacer", &["<Ctrl><Shift>z", "<Ctrl>y"]), ("doc.panel", &["F9"]),
            ("doc.acercar", &["<Ctrl>plus", "<Ctrl>equal", "<Ctrl>KP_Add"]), ("doc.alejar", &["<Ctrl>minus", "<Ctrl>KP_Subtract"]), ("doc.cien", &["<Ctrl>0"]),
        ] {
            app.set_accels_for_action(a, t);
        }
    });
    app.connect_activate(|app| {
        ventana::Ventana::obtener(app).win.present();
    });
    app.connect_open(|app, archivos, _| {
        let v = ventana::Ventana::obtener(app);
        v.win.present();
        for f in archivos {
            if let Some(r) = f.path() {
                v.abrir(r, None, None);
            }
        }
    });
    app.run()
}
