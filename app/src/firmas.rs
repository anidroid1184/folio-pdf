//! Firmas: se dibujan, se escriben o salen de una foto, y quedan guardadas para la próxima.

use crate::dialogos;
use crate::doc_vista::DocVista;
use crate::obrero::pedir;
use adw::prelude::*;
use anyhow::Result;
use gtk::{cairo, gdk, glib};
use motor::editar::{firma_de_imagen, firma_de_texto};
use motor::pdf::Mapa;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

fn carpeta() -> PathBuf {
    crate::datos().join("firmas")
}
fn guardadas() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(carpeta()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "png")).collect();
    v.sort();
    v.reverse();
    v
}
fn guardar(png: &[u8]) -> Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(carpeta())?;
    let r = carpeta().join(format!("{}.png", glib::real_time()));
    motor::escribir_seguro(&r, png)?;
    // Una firma es delicada: solo la puede leer su dueño.
    std::fs::set_permissions(&r, std::fs::Permissions::from_mode(0o600))?;
    Ok(())
}

type Trazos = Rc<RefCell<Vec<Vec<(f64, f64)>>>>;
const TINTAS: [(&str, [u8; 3]); 3] = [("Negro", [20, 22, 30]), ("Azul", [24, 52, 150]), ("Rojo", [170, 30, 40])];

fn pintar(c: &cairo::Context, t: &[Vec<(f64, f64)>], color: [u8; 3]) {
    c.set_source_rgb(color[0] as f64 / 255.0, color[1] as f64 / 255.0, color[2] as f64 / 255.0);
    c.set_line_cap(cairo::LineCap::Round);
    for p in t {
        let mut g = 3.0;
        for i in 1..p.len() {
            let ((x0, y0), (x1, y1)) = (p[i - 1], p[i]);
            // Como una pluma: rápido sale delgado y lento sale grueso.
            g += ((4.4 - ((x1 - x0).hypot(y1 - y0)) * 0.16).clamp(1.3, 4.4) - g) * 0.3;
            c.set_line_width(g);
            let a = if i > 1 { ((p[i - 2].0 + x0) / 2.0, (p[i - 2].1 + y0) / 2.0) } else { (x0, y0) };
            let m = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            c.move_to(a.0, a.1);
            c.curve_to((a.0 + 2.0 * x0) / 3.0, (a.1 + 2.0 * y0) / 3.0, (m.0 + 2.0 * x0) / 3.0, (m.1 + 2.0 * y0) / 3.0, m.0, m.1);
            let _ = c.stroke();
        }
    }
}

/// Los trazos a PNG transparente, al triple de tamaño para que no se vea pixelada.
fn a_png(t: &[Vec<(f64, f64)>], color: [u8; 3], w: i32, h: i32) -> Result<Vec<u8>> {
    let mut s = cairo::ImageSurface::create(cairo::Format::ARgb32, w * 3, h * 3)?;
    {
        let c = cairo::Context::new(&s)?;
        c.set_source_rgb(1.0, 1.0, 1.0);
        c.paint()?;
        c.scale(3.0, 3.0);
        pintar(&c, t, [0; 3]);
    }
    let paso = s.stride() as usize;
    let d = s.data()?;
    let rgba = (0..h as usize * 3).flat_map(|y| d[y * paso..y * paso + w as usize * 12].as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], 255]).collect::<Vec<_>>()).collect();
    firma_de_imagen(&Mapa { ancho: w as usize * 3, alto: h as usize * 3, rgba }, Some(color))
}

pub fn abrir(y: &Rc<DocVista>) {
    let c = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(14).margin_start(20).margin_end(20).margin_bottom(20).build();
    let v = adw::ToolbarView::builder().content(&c).build();
    let pila = adw::ViewStack::builder().vhomogeneous(false).build();
    let cab = adw::HeaderBar::builder().title_widget(&adw::ViewSwitcher::builder().stack(&pila).policy(adw::ViewSwitcherPolicy::Wide).build()).build();
    v.add_top_bar(&cab);
    let d = adw::Dialog::builder().title("Firmar").child(&v).content_width(580).build();
    let usar = {
        let (y, d) = (y.clone(), d.downgrade());
        Rc::new(move |png: Vec<u8>| {
            if let Some(d) = d.upgrade() { d.close(); }
            match y.poner_imagen(png, 150.0) {
                Ok(()) => y.ventana().avisar("Arrastra la firma a su lugar; con las esquinas cambias el tamaño"),
                Err(e) => y.ventana().avisar(&e.to_string()),
            }
        })
    };
    let nueva = {
        let (y, usar) = (y.clone(), usar.clone());
        Rc::new(move |r: Result<Vec<u8>>| match r.and_then(|p| guardar(&p).map(|_| p)) {
            Ok(p) => usar(p),
            Err(e) => y.ventana().avisar(&e.to_string()),
        })
    };
    let tinta = Rc::new(std::cell::Cell::new(0usize));

    // Guardadas
    let g = guardadas();
    if !g.is_empty() {
        let f = gtk::FlowBox::builder().max_children_per_line(3).min_children_per_line(2).selection_mode(gtk::SelectionMode::None).row_spacing(10).column_spacing(10).homogeneous(true).build();
        for r in g {
            let Ok(t) = gdk::Texture::from_filename(&r) else { continue };
            let p = gtk::Picture::builder().paintable(&t).height_request(80).width_request(150).margin_top(10).margin_bottom(10).margin_start(12).margin_end(12).can_shrink(true).build();
            let o = gtk::Overlay::builder().child(&gtk::Button::builder().child(&p).css_classes(["firma"]).tooltip_text("Usar esta firma").build()).build();
            let x = gtk::Button::builder().icon_name("window-close-symbolic").css_classes(["circular", "osd"]).halign(gtk::Align::End).valign(gtk::Align::Start).margin_top(4).margin_end(4).tooltip_text("Olvidar esta firma").build();
            o.add_overlay(&x);
            let (u, r2) = (usar.clone(), r.clone());
            o.child().and_downcast::<gtk::Button>().unwrap().connect_clicked(move |_| if let Ok(b) = std::fs::read(&r2) { u(b) });
            let w = y.ventana();
            x.connect_clicked(glib::clone!(#[weak] f, #[weak] o, move |_| {
                let (w, r) = (w.clone(), r.clone());
                glib::spawn_future_local(async move {
                    if dialogos::confirmar(&w.win, "¿Borrar esta firma guardada?", "Los documentos que ya firmaste no cambian.", "Borrar", true).await {
                        let _ = std::fs::remove_file(r);
                        if let Some(h) = o.parent() { f.remove(&h) }
                    }
                });
            }));
            f.append(&o);
        }
        pila.add_titled_with_icon(&f, Some("mias"), "Guardadas", "starred-symbolic");
    }

    // Dibujar
    let trazos: Trazos = Default::default();
    let area = gtk::DrawingArea::builder().content_height(210).hexpand(true).css_classes(["papel-firma"]).build();
    area.set_cursor_from_name(Some("crosshair"));
    area.set_draw_func(glib::clone!(#[strong] trazos, #[strong] tinta, move |_, c, w, h| {
        c.set_source_rgba(0.0, 0.0, 0.0, 0.14);
        c.set_line_width(1.0);
        c.move_to(40.0, h as f64 * 0.74);
        c.line_to(w as f64 - 40.0, h as f64 * 0.74);
        let _ = c.stroke();
        pintar(c, &trazos.borrow(), TINTAS[tinta.get()].1);
    }));
    let gesto = gtk::GestureDrag::new();
    let t2 = trazos.clone();
    gesto.connect_drag_begin(move |_, x, y| t2.borrow_mut().push(vec![(x, y)]));
    let t2 = trazos.clone();
    gesto.connect_drag_update(glib::clone!(#[weak] area, move |_, dx, dy| {
        if let Some(t) = t2.borrow_mut().last_mut() {
            let p = (t[0].0 + dx, t[0].1 + dy);
            t.push(p);
        }
        area.queue_draw();
    }));
    area.add_controller(gesto);
    let c1 = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
    c1.append(&area);
    let limpiar = gtk::Button::with_label("Borrar trazo");
    limpiar.connect_clicked(glib::clone!(#[strong] trazos, #[weak] area, move |_| { trazos.borrow_mut().pop(); area.queue_draw() }));
    let listo = gtk::Button::builder().label("Usar firma").css_classes(["suggested-action"]).build();
    listo.connect_clicked(glib::clone!(#[strong] trazos, #[strong] nueva, #[strong] tinta, #[weak] area, move |_| {
        nueva(a_png(&trazos.borrow(), TINTAS[tinta.get()].1, area.width(), area.height()));
    }));
    let a2 = area.clone();
    c1.append(&pie(&[&limpiar, &listo], &tinta, move || a2.queue_draw()));
    pila.add_titled_with_icon(&c1, Some("dibujar"), "Dibujar", "document-edit-symbolic");

    // Escribir
    let nombre = gtk::Entry::builder().placeholder_text("Tu nombre").build();
    let vista = gtk::Picture::builder().height_request(150).css_classes(["papel-firma"]).can_shrink(true).build();
    let ultima: Rc<RefCell<Option<Vec<u8>>>> = Default::default();
    let ver = Rc::new(glib::clone!(#[weak] nombre, #[weak] vista, #[strong] ultima, #[strong] tinta, move || {
        let (s, k, u, v) = (nombre.text().to_string(), TINTAS[tinta.get()].1, ultima.clone(), vista.clone());
        glib::spawn_future_local(async move {
            let r = pedir(move |_| firma_de_texto(&s, k)).await.ok();
            v.set_paintable(r.as_ref().and_then(|b| gdk::Texture::from_bytes(&glib::Bytes::from(b)).ok()).as_ref());
            u.replace(r);
        });
    }));
    nombre.connect_changed(glib::clone!(#[strong] ver, move |_| ver()));
    let c2 = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
    c2.append(&nombre);
    c2.append(&vista);
    let listo = gtk::Button::builder().label("Usar firma").css_classes(["suggested-action"]).build();
    nombre.connect_activate(glib::clone!(#[weak] listo, move |_| listo.emit_clicked()));
    listo.connect_clicked(glib::clone!(#[strong] ultima, #[strong] nueva, move |_| if let Some(p) = ultima.borrow().clone() { nueva(Ok(p)) }));
    c2.append(&pie(&[&listo], &tinta, move || ver()));
    pila.add_titled_with_icon(&c2, Some("escribir"), "Escribir", "folio-texto-symbolic");

    // Foto
    let s = adw::StatusPage::builder().icon_name("camera-photo-symbolic").title("Firma en papel").description("Firma en una hoja blanca y tómale una foto. Folio le quita el fondo y la recorta.").css_classes(["compact"]).build();
    let b = gtk::Button::builder().label("Elegir foto…").css_classes(["pill", "suggested-action"]).halign(gtk::Align::Center).build();
    let yy = y.clone();
    b.connect_clicked(move |_| {
        let (yy, nueva) = (yy.clone(), nueva.clone());
        glib::spawn_future_local(async move {
            let Some(r) = dialogos::elegir_imagen(&yy.ventana().win).await else { return };
            nueva(gtk::gio::spawn_blocking(move || -> Result<Vec<u8>> {
                firma_de_imagen(&motor::pdf::Mapa::abrir(&std::fs::read(r)?, 1600)?, None)
            }).await.unwrap_or_else(|_| Err(anyhow::anyhow!("No se pudo leer la foto"))));
        });
    });
    s.set_child(Some(&b));
    pila.add_titled_with_icon(&s, Some("foto"), "Foto", "camera-photo-symbolic");

    c.append(&pila);
    c.append(&gtk::Label::builder().label("Es una firma visual, como firmar en papel. No incluye certificado digital.").css_classes(["num"]).build());
    d.present(Some(&y.ventana().win));
}

fn pie(botones: &[&gtk::Button], tinta: &Rc<std::cell::Cell<usize>>, cambio: impl Fn() + 'static) -> gtk::Box {
    let f = gtk::Box::builder().spacing(8).build();
    let d = gtk::DropDown::from_strings(&TINTAS.map(|t| t.0));
    let t = tinta.clone();
    d.connect_selected_notify(move |d| {
        t.set(d.selected() as usize);
        cambio();
    });
    f.append(&gtk::Label::new(Some("Tinta")));
    f.append(&d);
    f.append(&gtk::Box::builder().hexpand(true).build());
    botones.iter().for_each(|b| f.append(*b));
    f
}
