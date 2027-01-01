//! Preguntas, notas, OCR, conversiones y unir archivos.

use crate::doc_vista::DocVista;
use crate::obrero::{doc, pedir};
use crate::ventana::Ventana;
use adw::prelude::*;
use anyhow::{Result, anyhow};
use gtk::{gio, glib};
use motor::convertir::{self, Formato};
use motor::editar::Elemento;
use motor::ocr;
use motor::pdf::{Documento, Tono};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub async fn confirmar(w: &adw::ApplicationWindow, titulo: &str, cuerpo: &str, si: &str, peligro: bool) -> bool {
    let d = adw::AlertDialog::new(Some(titulo), Some(cuerpo));
    d.add_responses(&[("no", "Cancelar"), ("si", si)]);
    d.set_response_appearance("si", if peligro { adw::ResponseAppearance::Destructive } else { adw::ResponseAppearance::Suggested });
    d.set_default_response(Some("si"));
    d.set_close_response("no");
    d.choose_future(Some(w)).await == "si"
}

pub async fn pedir_texto(w: &adw::ApplicationWindow, titulo: &str, cuerpo: &str, valor: &str, si: &str, secreto: bool) -> Option<String> {
    let e = gtk::Entry::builder().text(valor).activates_default(true).visibility(!secreto).build();
    let d = adw::AlertDialog::new(Some(titulo), Some(cuerpo));
    d.set_extra_child(Some(&e));
    d.add_responses(&[("no", "Cancelar"), ("si", si)]);
    d.set_response_appearance("si", adw::ResponseAppearance::Suggested);
    d.set_default_response(Some("si"));
    d.set_close_response("no");
    d.set_focus(Some(&e));
    (d.choose_future(Some(w)).await == "si").then(|| e.text().into())
}

fn filtro(nombre: &str, ext: &[&str]) -> gio::ListStore {
    let f = gtk::FileFilter::new();
    f.set_name(Some(nombre));
    ext.iter().for_each(|e| f.add_suffix(e));
    let l = gio::ListStore::new::<gtk::FileFilter>();
    l.append(&f);
    l
}
pub async fn elegir_documentos(w: &adw::ApplicationWindow) -> Option<Vec<PathBuf>> {
    let mut e = vec!["pdf", "epub"];
    e.extend(motor::biblioteca::OFICINA);
    varios(w, "Abrir", &filtro("Documentos", &e)).await
}
async fn varios(w: &adw::ApplicationWindow, t: &str, f: &gio::ListStore) -> Option<Vec<PathBuf>> {
    let l = gtk::FileDialog::builder().title(t).filters(f).build().open_multiple_future(Some(w)).await.ok()?;
    let v: Vec<PathBuf> = (0..l.n_items()).filter_map(|i| l.item(i).and_downcast::<gio::File>()?.path()).collect();
    (!v.is_empty()).then_some(v)
}
pub async fn elegir_imagen(w: &adw::ApplicationWindow) -> Option<PathBuf> {
    gtk::FileDialog::builder().title("Elegir imagen").filters(&filtro("Imágenes", &["png", "jpg", "jpeg", "webp"])).build().open_future(Some(w)).await.ok()?.path()
}
/// `cerca` es el nombre propuesto; si trae carpeta, el diálogo abre ahí y si no, en Documentos.
pub async fn guardar_en(w: &adw::ApplicationWindow, cerca: &Path) -> Option<PathBuf> {
    let d = gtk::FileDialog::builder().title("Guardar como").initial_name(cerca.file_name()?.to_string_lossy()).build();
    let c = cerca.parent().filter(|c| c.is_dir()).map(Path::to_path_buf).or_else(|| gtk::glib::user_special_dir(gtk::glib::UserDirectory::Documents));
    d.set_initial_folder(c.map(gio::File::for_path).as_ref());
    d.save_future(Some(w)).await.ok()?.path()
}

// ── Nota ──────────────────────────────────────────────────────────────────────

pub fn nota(y: &Rc<DocVista>, pagina: usize, x: f32, py: f32, e: Option<Elemento>) {
    let t = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).top_margin(10).bottom_margin(10).left_margin(10).right_margin(10).build();
    let antes = e.as_ref().map(|e| e.texto.clone()).unwrap_or_default();
    t.buffer().set_text(&antes);
    let c = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).build();
    c.append(&gtk::ScrolledWindow::builder().child(&t).width_request(270).height_request(120).css_classes(["card"]).build());
    let fila = gtk::Box::builder().spacing(6).halign(gtk::Align::End).build();
    let p = gtk::Popover::builder().child(&c).build();
    if let Some(e) = e.clone() {
        let b = gtk::Button::builder().label("Borrar").css_classes(["flat"]).build();
        b.connect_clicked(glib::clone!(#[weak] p, #[weak] y, move |_| {
            p.popdown();
            let e = e.clone();
            y.lienzo.editar(move |d| d.borrar(pagina, &e));
        }));
        fila.append(&b);
    }
    let b = gtk::Button::builder().label("Guardar nota").css_classes(["suggested-action"]).build();
    b.connect_clicked(glib::clone!(#[weak] p, #[weak] y, #[weak] t, move |_| {
        p.popdown();
        let (a, z) = t.buffer().bounds();
        let s = t.buffer().text(&a, &z, false).to_string();
        if s.trim().is_empty() || s == antes {
            return;
        }
        let e = e.clone();
        y.lienzo.editar(move |d| match &e {
            Some(e) => d.cambiar_nota(pagina, e, &s),
            None => d.anotar(pagina, x, py, &s),
        });
    }));
    fila.append(&b);
    c.append(&fila);
    p.set_parent(&y.lienzo);
    p.set_pointing_to(Some(&y.lienzo.zona_en_lienzo(pagina, x, py)));
    p.connect_closed(|p| { let p = p.clone(); glib::idle_add_local_once(move || p.unparent()); });
    p.popup();
    t.grab_focus();
}

// ── OCR ───────────────────────────────────────────────────────────────────────

fn panel(titulo: &str, hijo: &impl IsA<gtk::Widget>, ancho: i32) -> adw::Dialog {
    let v = adw::ToolbarView::builder().content(hijo).build();
    v.add_top_bar(&adw::HeaderBar::new());
    adw::Dialog::builder().title(titulo).child(&v).content_width(ancho).build()
}
fn columna() -> gtk::Box {
    gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(16).margin_start(20).margin_end(20).margin_top(4).margin_bottom(20).build()
}

pub fn ocr(y: &Rc<DocVista>) {
    let hay = ocr::idiomas();
    if hay.is_empty() {
        return y.ventana().avisar("Falta Tesseract. Instálalo con: sudo apt install tesseract-ocr tesseract-ocr-spa");
    }
    let c = columna();
    c.append(&gtk::Label::builder().label("Lee el texto de las páginas escaneadas y lo deja invisible encima, para poder buscarlo, seleccionarlo y copiarlo. La página se ve igual.").wrap(true).xalign(0.0).css_classes(["dim-label"]).build());
    let g = adw::PreferencesGroup::new();
    let idiomas = [("spa", "Español"), ("eng", "Inglés"), ("por", "Portugués"), ("fra", "Francés"), ("deu", "Alemán"), ("ita", "Italiano")];
    let mut filas: Vec<(String, adw::SwitchRow)> = vec![];
    for h in &hay {
        let n = idiomas.iter().find(|i| i.0 == h).map_or(h.clone(), |i| i.1.into());
        let f = adw::SwitchRow::builder().title(n).active(h == "spa" || (hay.len() == 1)).build();
        g.add(&f);
        filas.push((h.clone(), f));
    }
    let solo = adw::SwitchRow::builder().title("Solo páginas sin texto").subtitle("Evita duplicar el texto que ya existe").active(true).build();
    g.add(&solo);
    c.append(&g);
    let barra = gtk::ProgressBar::builder().show_text(true).visible(false).build();
    c.append(&barra);
    let b = gtk::Button::builder().label("Reconocer texto").css_classes(["suggested-action", "pill"]).halign(gtk::Align::Center).build();
    c.append(&b);
    let d = panel("Reconocer texto (OCR)", &c, 440);
    let parar = Rc::new(Cell::new(false));
    d.connect_closed(glib::clone!(#[strong] parar, move |_| parar.set(true)));
    d.present(Some(&y.ventana().win));
    b.connect_clicked(glib::clone!(#[strong] y, #[weak] d, #[weak] barra, move |b| {
        let l: Vec<String> = filas.iter().filter(|f| f.1.is_active()).map(|f| f.0.clone()).collect();
        if l.is_empty() {
            return y.ventana().avisar("Elige al menos un idioma");
        }
        b.set_sensitive(false);
        barra.set_visible(true);
        let (y, parar, solo) = (y.clone(), parar.clone(), solo.is_active());
        glib::spawn_future_local(async move {
            let r = correr_ocr(&y, l.join("+"), solo, parar.clone(), &barra).await;
            d.close();
            match r {
                Ok(0) => y.ventana().avisar("No encontré páginas escaneadas sin texto"),
                Ok(n) => y.ventana().avisar(&format!("Listo: {n} palabras reconocidas. Falta guardar el documento")),
                Err(e) => y.ventana().avisar(&e.to_string()),
            }
        });
    }));
}

async fn correr_ocr(y: &Rc<DocVista>, idioma: String, solo: bool, parar: Rc<Cell<bool>>, barra: &gtk::ProgressBar) -> Result<usize> {
    let id = y.id;
    let paginas: Vec<usize> = pedir(move |ds| {
        let d = doc(ds, id)?;
        Ok((0..d.paginas()).filter(|i| !solo || d.texto(*i).is_ok_and(|t| t.trim().len() < 20)).collect())
    }).await?;
    let n = paginas.len();
    let pendientes = Rc::new(RefCell::new(paginas.into_iter()));
    let listas = Rc::new(RefCell::new(vec![]));
    let fallo = Rc::new(RefCell::new(None));
    // Deja un núcleo libre para que el computador no se sienta pegado.
    let hilos = std::thread::available_parallelism().map_or(2, |n| n.get().saturating_sub(1).clamp(1, 8));
    let (tx, rx) = async_channel::bounded::<()>(hilos);
    for _ in 0..hilos {
        let (pendientes, listas, fallo, parar, idioma, barra, tx) = (pendientes.clone(), listas.clone(), fallo.clone(), parar.clone(), idioma.clone(), barra.clone(), tx.clone());
        glib::spawn_future_local(async move {
            let _fin = tx;
            loop {
                let Some(i) = pendientes.borrow_mut().next() else { break };
                if parar.get() || fallo.borrow().is_some() {
                    break;
                }
                let idioma = idioma.clone();
                let r = async {
                    let m = crate::obrero::despacio(move |ds| doc(ds, id)?.dibujar(i, ocr::PUNTOS / 72.0, Tono::Papel)).await?;
                    gio::spawn_blocking(move || ocr::leer(&m, &idioma)).await.map_err(|_| anyhow!("El OCR falló"))?
                }.await;
                match r {
                    Ok(p) => {
                        listas.borrow_mut().push((i, p));
                        let k = listas.borrow().len();
                        barra.set_fraction(k as f64 / n as f64);
                        barra.set_text(Some(&format!("{k} de {n} páginas")));
                    }
                    Err(e) => { fallo.replace(Some(e)); }
                }
            }
        });
    }
    drop(tx);
    let _ = rx.recv().await; // se cierra cuando terminan todos
    if let Some(e) = fallo.take() {
        return Err(e);
    }
    anyhow::ensure!(!parar.get(), "OCR cancelado");
    let v = listas.take();
    let palabras = v.iter().map(|p| p.1.len()).sum();
    if palabras > 0 {
        y.lienzo.editar_ya(move |d| d.capa_texto(&v)).await?;
    }
    Ok(palabras)
}

// ── Convertir ─────────────────────────────────────────────────────────────────

/// Lee «1-3, 7» y devuelve las páginas contando desde cero.
pub fn rango(s: &str, n: usize) -> Option<Vec<usize>> {
    if s.trim().is_empty() {
        return Some((0..n).collect());
    }
    let mut v = vec![];
    for p in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (a, b) = match p.split_once('-') {
            Some((a, b)) => (a.trim().parse().ok()?, b.trim().parse().ok()?),
            None => { let x: usize = p.parse().ok()?; (x, x) }
        };
        if a == 0 || b > n || a > b {
            return None;
        }
        v.extend(a - 1..b);
    }
    Some(v)
}

pub fn lista_formatos(formatos: &[Formato], al_elegir: impl Fn(Formato) + 'static) -> gtk::ListBox {
    let l = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
    for f in formatos {
        let que = match f {
            Formato::Word => "Para seguir editando en LibreOffice o Word",
            Formato::Epub => "Para leer cómodo en el celular o un lector de libros",
            Formato::Texto => "Solo las palabras",
            Formato::Markdown => "Con títulos, negritas e imágenes",
            Formato::Html => "Un solo archivo que abre cualquier navegador",
            Formato::Png => "Una imagen por página, sin pérdida",
            Formato::Jpg => "Una imagen por página, más liviana",
            Formato::Pdf => "Para compartir o imprimir",
        };
        let r = adw::ActionRow::builder().title(f.nombre()).subtitle(que).activatable(true).build();
        r.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        l.append(&r);
    }
    let f = formatos.to_vec();
    l.connect_row_activated(move |_, r| al_elegir(f[r.index() as usize]));
    l
}

pub fn convertir(y: &Rc<DocVista>) {
    let c = columna();
    let g = adw::PreferencesGroup::new();
    let pags = adw::EntryRow::builder().title("Páginas (vacío: todas; ejemplo: 1-3, 7)").build();
    g.add(&pags);
    let d = panel("Convertir a otro formato", &gtk::ScrolledWindow::builder().child(&c).propagate_natural_height(true).build(), 460);
    let l = lista_formatos(&Formato::TODOS[..7], glib::clone!(#[strong] y, #[weak] d, #[weak] pags, move |f| {
        let Some(p) = rango(&pags.text(), y.lienzo.paginas()) else { return pags.add_css_class("error") };
        d.close();
        let y = y.clone();
        glib::spawn_future_local(async move {
            let v = y.ventana();
            let n = y.ruta.borrow().with_extension(f.extension());
            let Some(r) = guardar_en(&v.win, &n).await else { return };
            v.avisar("Convirtiendo…");
            let id = y.id;
            match pedir(move |ds| convertir::de_pdf(doc(ds, id)?, f, &r, &p)).await {
                Ok(r) => v.avisar(&format!("Listo: {}", r.file_name().unwrap_or_default().to_string_lossy())),
                Err(e) => v.avisar(&e.to_string()),
            }
        });
    }));
    c.append(&l);
    c.append(&g);
    d.present(Some(&y.ventana().win));
}

// ── Crear PDF nuevos ──────────────────────────────────────────────────────────

pub fn unir(v: &Rc<Ventana>) {
    let v = v.clone();
    glib::spawn_future_local(async move {
        let Some(l) = varios(&v.win, "PDF para unir, en orden", &filtro("PDF", &["pdf"])).await else { return };
        if l.len() < 2 {
            return v.avisar("Elige dos o más PDF");
        }
        let b = pedir(move |_| {
            let mut d = Documento::nuevo()?;
            for r in &l {
                let n = r.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let o = Documento::abrir(r, None).map_err(|e| anyhow!("{n}: {e}"))?;
                d.insertar(&o, None, d.paginas())?;
            }
            Ok(d.bytes())
        }).await;
        nuevo_pdf(&v, b, Path::new("unido.pdf")).await;
    });
}
pub fn imagenes_a_pdf(v: &Rc<Ventana>) {
    let v = v.clone();
    glib::spawn_future_local(async move {
        let Some(l) = varios(&v.win, "Imágenes", &filtro("Imágenes", &["png", "jpg", "jpeg", "webp"])).await else { return };
        let b = pedir(move |_| {
            let im = l.iter().map(std::fs::read).collect::<Result<Vec<_>, _>>()?;
            Ok(Documento::de_imagenes(&im)?.bytes())
        }).await;
        nuevo_pdf(&v, b, Path::new("imagenes.pdf")).await;
    });
}
pub async fn nuevo_pdf(v: &Rc<Ventana>, b: Result<std::sync::Arc<Vec<u8>>>, nombre: &Path) {
    let r = async {
        let b = b?;
        let Some(r) = guardar_en(&v.win, nombre).await else { return Ok(()) };
        motor::escribir_seguro(&r, &b)?;
        v.abrir(r, None, None);
        Ok::<_, anyhow::Error>(())
    }.await;
    if let Err(e) = r {
        v.avisar(&e.to_string());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rangos() {
        assert_eq!(super::rango("1-3, 7", 9), Some(vec![0, 1, 2, 6]));
        assert_eq!(super::rango("", 2), Some(vec![0, 1]));
        for malo in ["0", "3-1", "4-10", "x", "1-"] {
            assert_eq!(super::rango(malo, 9), None, "{malo}");
        }
    }
}
