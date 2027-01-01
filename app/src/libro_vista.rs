//! Una pestaña con un libro EPUB. WebKit lo dibuja con el diseño del libro y la letra, el fondo
//! y el ancho que prefiera quien lee. El libro no puede correr programas ni salir a internet.

use crate::dialogos;
use crate::ventana::Ventana;
use adw::prelude::*;
use anyhow::Result;
use gtk::{gio, glib};
use motor::convertir::{self, Formato};
use motor::epub::{Libro, descodificar};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use webkit6::prelude::*;

thread_local!(static LIBROS: RefCell<HashMap<u64, Rc<RefCell<Libro>>>> = Default::default());

pub struct LibroVista {
    v: Weak<Ventana>,
    pub ruta: PathBuf,
    pub titulo: String,
    pub cabecera: adw::HeaderBar,
    pub raiz: gtk::Widget,
    pub acciones: gio::SimpleActionGroup,
    id: u64,
    web: webkit6::WebView,
    caps: Vec<motor::epub::Capitulo>,
    cap: Cell<usize>,
    fraccion: Cell<f64>,
    /// A dónde ir cuando termine de cargar el capítulo.
    al_cargar: RefCell<Option<Destino>>,
    donde: gtk::Label,
    buscador: gtk::SearchBar,
    campo: gtk::SearchEntry,
    estilo: RefCell<Estilo>,
}

enum Destino { Fraccion(f64), Buscar(String) }

#[derive(Clone)]
struct Estilo { tam: f64, letra: &'static str, tono: usize, ancho: f64 }

const LETRAS: [(&str, &str); 4] = [("Serif", "'Liberation Serif', Georgia, serif"), ("Sans", "Cantarell, Ubuntu, 'Liberation Sans', sans-serif"), ("Mono", "'Liberation Mono', monospace"), ("La del libro", "")];
const TONOS: [(&str, &str, &str, &str); 3] = [("Papel", "#ffffff", "#1d2026", "#2f5bd8"), ("Sepia", "#f6ecd6", "#40352a", "#8a4b16"), ("Noche", "#1b1c20", "#cdd0d6", "#8fb0ff")];

fn css(e: &Estilo) -> String {
    let (_, fondo, tinta, enlace) = TONOS[e.tono];
    let letra = if e.letra.is_empty() { String::new() } else { format!("body, body *:not(code):not(pre) {{ font-family: {} !important; }}", e.letra) };
    format!(
        "html {{ background: {fondo} !important; font-size: {}px !important; }}
         body {{ background: transparent !important; color: {tinta} !important; max-width: {}rem !important; margin: 0 auto !important; padding: 3.2rem 1.6rem 7rem !important; line-height: 1.65 !important; overflow-wrap: break-word; }}
         body * {{ color: inherit !important; background-color: transparent !important; line-height: inherit; }}
         p {{ hyphens: auto; }} h1, h2, h3 {{ line-height: 1.25 !important; }}
         a[href] {{ color: {enlace} !important; }} img, svg, video {{ max-width: 100% !important; height: auto; max-height: 92vh; }} ::selection {{ background: #9bb7f5; color: #111 !important; }} {letra}",
        e.tam, e.ancho
    )
}

fn registrar() {
    thread_local!(static HECHO: Cell<bool> = const { Cell::new(false) });
    if HECHO.replace(true) {
        return;
    }
    let c = webkit6::WebContext::default().expect("WebKit");
    c.register_uri_scheme("folio-libro", |p| {
        let u = p.uri().unwrap_or_default();
        let r = (|| {
            let (id, ruta) = u.strip_prefix("folio-libro://libro/")?.split_once('/')?;
            let ruta = descodificar(ruta.split(['#', '?']).next()?);
            let l = LIBROS.with_borrow(|l| l.get(&id.parse().ok()?).cloned())?;
            let b = l.borrow_mut().recurso(&ruta).ok()?;
            let m = match ruta.rsplit('.').next()?.to_lowercase().as_str() {
                "xhtml" | "xml" => "application/xhtml+xml", "html" | "htm" => "text/html", "css" => "text/css", "svg" => "image/svg+xml",
                "png" => "image/png", "jpg" | "jpeg" => "image/jpeg", "gif" => "image/gif", "webp" => "image/webp",
                "ttf" => "font/ttf", "otf" => "font/otf", "woff" => "font/woff", "woff2" => "font/woff2", _ => "application/octet-stream",
            };
            Some((b, m))
        })();
        match r {
            Some((b, m)) => {
                let n = b.len() as i64;
                p.finish(&gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(b)), n, Some(m));
            }
            None => p.finish_error(&mut glib::Error::new(gio::IOErrorEnum::NotFound, "No está en el libro")),
        }
    });
}

pub fn abrir(v: &Rc<Ventana>, ruta: &Path) -> Result<Rc<LibroVista>> {
    registrar();
    let libro = Libro::abrir(ruta)?;
    let (titulo, autor, caps, indice) = (libro.titulo.clone(), libro.autor.clone(), libro.capitulos.clone(), libro.indice.clone());
    let id = crate::obrero::nuevo_id();
    LIBROS.with_borrow_mut(|l| l.insert(id, Rc::new(RefCell::new(libro))));

    let conf = webkit6::Settings::builder().enable_javascript_markup(false).enable_developer_extras(false).enable_webgl(false).enable_media(true).build();
    let gestor = webkit6::UserContentManager::new();
    gestor.register_script_message_handler("lugar", None);
    gestor.add_script(&webkit6::UserScript::new(GUION, webkit6::UserContentInjectedFrames::TopFrame, webkit6::UserScriptInjectionTime::End, &[], &[]));
    let web = webkit6::WebView::builder().settings(&conf).user_content_manager(&gestor).vexpand(true).hexpand(true)
        .network_session(&webkit6::NetworkSession::new_ephemeral())
        .default_content_security_policy("default-src folio-libro: data:; style-src folio-libro: data: 'unsafe-inline'; script-src 'none'; object-src 'none'; form-action 'none'").build();

    let cabecera = adw::HeaderBar::builder().title_widget(&adw::WindowTitle::new(&titulo, &autor)).build();
    let lado = adw::OverlaySplitView::builder().show_sidebar(false).min_sidebar_width(230.0).max_sidebar_width(310.0).build();
    let b = gtk::ToggleButton::builder().icon_name("sidebar-show-symbolic").tooltip_text("Índice (F9)").build();
    b.bind_property("active", &lado, "show-sidebar").bidirectional().sync_create().build();
    cabecera.pack_start(&b);
    let menu = gio::Menu::new();
    menu.append(Some("Convertir a otro formato…"), Some("doc.convertir"));
    cabecera.pack_end(&gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&menu).primary(true).build());
    let aspecto = gtk::MenuButton::builder().icon_name("font-x-generic-symbolic").tooltip_text("Letra y colores").build();
    cabecera.pack_end(&aspecto);
    cabecera.pack_end(&crate::doc_vista::boton("system-search-symbolic", "Buscar en el capítulo (Ctrl+F)", "doc.buscar"));

    let lista = gtk::ListBox::builder().css_classes(["navigation-sidebar"]).build();
    for (t, _, n) in &indice {
        lista.append(&gtk::Label::builder().label(t).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).tooltip_text(t).margin_start(*n as i32 * 14).build());
    }
    lado.set_sidebar(Some(&gtk::ScrolledWindow::builder().child(&lista).build()));
    let donde = gtk::Label::builder().margin_start(8).margin_end(8).build();
    let pildora = gtk::Box::builder().css_classes(["pildora"]).halign(gtk::Align::Center).valign(gtk::Align::End).build();
    pildora.append(&crate::doc_vista::boton("go-previous-symbolic", "Capítulo anterior", "doc.anterior"));
    pildora.append(&donde);
    pildora.append(&crate::doc_vista::boton("go-next-symbolic", "Capítulo siguiente", "doc.siguiente-capitulo"));
    let capa = gtk::Overlay::builder().child(&web).build();
    capa.add_overlay(&pildora);
    let campo = gtk::SearchEntry::builder().placeholder_text("Buscar en este capítulo").width_request(300).build();
    let buscador = gtk::SearchBar::builder().child(&campo).build();
    buscador.connect_entry(&campo);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    col.append(&buscador);
    col.append(&capa);
    lado.set_content(Some(&col));

    let y = Rc::new(LibroVista {
        v: Rc::downgrade(v), ruta: ruta.into(), titulo, cabecera, raiz: lado.clone().upcast(), acciones: gio::SimpleActionGroup::new(), id, web, caps,
        cap: Cell::new(usize::MAX), fraccion: Cell::new(0.0), al_cargar: Default::default(), donde, buscador, campo,
        estilo: RefCell::new(Estilo { tam: 19.0, letra: LETRAS[0].1, tono: if adw::StyleManager::default().is_dark() { 2 } else { 0 }, ancho: 38.0 }),
    });
    y.armar(&gestor, &aspecto, &lado);
    let w = Rc::downgrade(&y);
    lista.connect_row_activated(move |_, r| if let Some(y) = w.upgrade() { y.ir_a_ruta(&indice[r.index() as usize].1) });
    y.aplicar_estilo();
    Ok(y)
}

/// Avisa por dónde va la lectura y si se pide pasar de capítulo al llegar al final.
const GUION: &str = r#"(() => {
  const d = document.documentElement, avisar = m => window.webkit.messageHandlers.lugar.postMessage(m);
  const alto = () => Math.max(1, d.scrollHeight - innerHeight);
  let t;
  addEventListener('scroll', () => { clearTimeout(t); t = setTimeout(() => avisar('f' + Math.min(1, scrollY / alto())), 120); }, { passive: true });
  addEventListener('keydown', e => {
    if (e.ctrlKey || e.altKey) return;
    const fin = scrollY >= alto() - 2, ini = scrollY <= 1;
    if (e.key === 'ArrowRight' || (fin && (e.key === ' ' || e.key === 'PageDown'))) { e.preventDefault(); avisar('+'); }
    else if (e.key === 'ArrowLeft' || (ini && e.key === 'PageUp')) { e.preventDefault(); avisar('-'); }
  });
})();"#;

impl LibroVista {
    fn armar(self: &Rc<Self>, gestor: &webkit6::UserContentManager, aspecto: &gtk::MenuButton, lado: &adw::OverlaySplitView) {
        let w = Rc::downgrade(self);
        gestor.connect_script_message_received(Some("lugar"), move |_, m| {
            let Some(y) = w.upgrade() else { return };
            let m = m.to_str();
            match m.chars().next() {
                Some('+') => y.pasar(1),
                Some('-') => y.pasar(-1),
                _ => if let Ok(f) = m[1..].parse() { y.fraccion.set(f); y.mostrar_lugar() },
            }
        });
        let w = Rc::downgrade(self);
        self.web.connect_load_changed(move |_, e| if let (webkit6::LoadEvent::Finished, Some(y)) = (e, w.upgrade()) {
            match y.al_cargar.take() {
                Some(Destino::Fraccion(f)) => y.js(&format!("scrollTo(0, {f} * (document.documentElement.scrollHeight - innerHeight))")),
                Some(Destino::Buscar(s)) => {
                    y.buscador.set_search_mode(true);
                    y.campo.set_text(&s);
                }
                None => {}
            }
            y.web.grab_focus();
        });
        let w = Rc::downgrade(self);
        self.web.connect_decide_policy(move |_, d, t| {
            let (Some(y), webkit6::PolicyDecisionType::NavigationAction | webkit6::PolicyDecisionType::NewWindowAction) = (w.upgrade(), t) else { return false };
            let u = d.downcast_ref::<webkit6::NavigationPolicyDecision>().and_then(|d| d.navigation_action()).and_then(|a| a.request()).and_then(|r| r.uri()).unwrap_or_default().to_string();
            if let Some(r) = u.strip_prefix(&format!("folio-libro://libro/{}/", y.id)) {
                let r = descodificar(r);
                if let Some(c) = y.caps.iter().position(|c| Some(c.ruta.as_str()) == r.split('#').next()) {
                    y.cap.set(c);
                    y.mostrar_lugar();
                }
                return false;
            }
            d.ignore();
            if u.starts_with("http://") || u.starts_with("https://") {
                glib::spawn_future_local(async move {
                    let Some(v) = y.v.upgrade() else { return };
                    if dialogos::confirmar(&v.win, "¿Abrir este enlace?", &u, "Abrir", false).await {
                        let _ = gtk::UriLauncher::new(&u).launch_future(Some(&v.win)).await;
                    }
                });
            }
            true
        });
        let w = Rc::downgrade(self);
        self.campo.connect_search_changed(move |c| if let (Some(y), Some(f)) = (w.upgrade(), w.upgrade().and_then(|y| y.web.find_controller())) {
            let _ = y;
            if c.text().is_empty() { f.search_finish() } else { f.search(&c.text(), (webkit6::FindOptions::CASE_INSENSITIVE | webkit6::FindOptions::WRAP_AROUND).bits(), 500) }
        });
        let w = Rc::downgrade(self);
        self.campo.connect_activate(move |_| if let Some(f) = w.upgrade().and_then(|y| y.web.find_controller()) { f.search_next() });
        let w = Rc::downgrade(self);
        self.buscador.connect_search_mode_enabled_notify(move |b| if let (false, Some(f)) = (b.is_search_mode(), w.upgrade().and_then(|y| y.web.find_controller())) { f.search_finish() });

        macro_rules! accion { ($n:literal, |$y:ident| $b:expr) => {{
            let a = gio::SimpleAction::new($n, None);
            let w = Rc::downgrade(self);
            a.connect_activate(move |_, _| if let Some($y) = w.upgrade() { $b; });
            self.acciones.add_action(&a);
        }}; }
        accion!("buscar", |y| { y.buscador.set_search_mode(true); y.campo.grab_focus() });
        accion!("anterior", |y| y.pasar(-1));
        accion!("siguiente-capitulo", |y| y.pasar(1));
        accion!("acercar", |y| y.cambiar(|e| e.tam = (e.tam + 1.0).min(40.0)));
        accion!("alejar", |y| y.cambiar(|e| e.tam = (e.tam - 1.0).max(11.0)));
        accion!("cien", |y| y.cambiar(|e| e.tam = 19.0));
        accion!("convertir", |y| y.convertir());
        let (a, l) = (gio::SimpleAction::new("panel", None), lado.clone());
        a.connect_activate(move |_, _| l.set_show_sidebar(!l.shows_sidebar()));
        self.acciones.add_action(&a);

        // Letra y colores
        let c = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_start(8).margin_end(8).margin_top(8).margin_bottom(8).build();
        let fila = |t: &str, w: &gtk::Widget| {
            let f = gtk::Box::builder().spacing(18).build();
            f.append(&gtk::Label::builder().label(t).xalign(0.0).hexpand(true).build());
            f.append(w);
            c.append(&f);
        };
        let tonos = gtk::DropDown::from_strings(&TONOS.map(|t| t.0));
        tonos.set_selected(self.estilo.borrow().tono as u32);
        let w = Rc::downgrade(self);
        tonos.connect_selected_notify(move |d| if let Some(y) = w.upgrade() { y.cambiar(|e| e.tono = d.selected() as usize) });
        fila("Fondo", tonos.upcast_ref());
        let letras = gtk::DropDown::from_strings(&LETRAS.map(|t| t.0));
        let w = Rc::downgrade(self);
        letras.connect_selected_notify(move |d| if let Some(y) = w.upgrade() { y.cambiar(|e| e.letra = LETRAS[d.selected() as usize].1) });
        fila("Letra", letras.upcast_ref());
        let tam = gtk::Box::builder().css_classes(["linked"]).build();
        for (t, a) in [("A−", "doc.alejar"), ("A+", "doc.acercar")] {
            tam.append(&gtk::Button::builder().label(t).action_name(a).build());
        }
        fila("Tamaño", tam.upcast_ref());
        let ancho = gtk::Scale::with_range(gtk::Orientation::Horizontal, 26.0, 62.0, 2.0);
        ancho.set_width_request(150);
        ancho.set_value(38.0);
        let w = Rc::downgrade(self);
        ancho.connect_value_changed(move |s| if let Some(y) = w.upgrade() { y.cambiar(|e| e.ancho = s.value()) });
        fila("Ancho del texto", ancho.upcast_ref());
        aspecto.set_popover(Some(&gtk::Popover::builder().child(&c).build()));
    }

    fn cambiar(&self, f: impl FnOnce(&mut Estilo)) {
        f(&mut self.estilo.borrow_mut());
        self.aplicar_estilo();
    }
    fn aplicar_estilo(&self) {
        let e = self.estilo.borrow();
        let g = self.web.user_content_manager().unwrap();
        g.remove_all_style_sheets();
        g.add_style_sheet(&webkit6::UserStyleSheet::new(&css(&e), webkit6::UserContentInjectedFrames::TopFrame, webkit6::UserStyleLevel::User, &[], &[]));
        if let Ok(c) = gtk::gdk::RGBA::parse(TONOS[e.tono].1) {
            self.web.set_background_color(&c);
        }
    }
    fn js(&self, s: &str) {
        self.web.evaluate_javascript(s, None, None, gio::Cancellable::NONE, |_| {});
    }

    fn pasar(&self, n: isize) {
        let c = self.cap.get() as isize + n;
        if c >= 0 && (c as usize) < self.caps.len() {
            self.cargar(c as usize, Some(Destino::Fraccion(0.0)));
        }
    }
    pub fn ir_a(&self, c: usize, busca: Option<String>) {
        self.cargar(c.min(self.caps.len() - 1), busca.map(Destino::Buscar));
    }
    fn cargar(&self, c: usize, d: Option<Destino>) {
        self.cap.set(c);
        self.fraccion.set(0.0);
        self.al_cargar.replace(d);
        self.web.load_uri(&self.uri(&self.caps[c].ruta));
        self.mostrar_lugar();
    }
    fn uri(&self, r: &str) -> String {
        format!("folio-libro://libro/{}/{}", self.id, glib::Uri::escape_string(r, Some("/#"), false))
    }
    fn ir_a_ruta(&self, r: &str) {
        if let Some(c) = self.caps.iter().position(|c| Some(c.ruta.as_str()) == r.split('#').next()) {
            self.cap.set(c);
        }
        self.al_cargar.take();
        self.web.load_uri(&self.uri(r));
        self.mostrar_lugar();
    }
    fn avance(&self) -> f64 {
        (self.cap.get().min(self.caps.len()) as f64 + self.fraccion.get()) / self.caps.len() as f64
    }
    fn mostrar_lugar(&self) {
        let c = self.cap.get();
        let t = self.caps.get(c).map(|c| c.titulo.as_str()).filter(|t| !t.is_empty()).map_or(format!("{} de {}", c + 1, self.caps.len()), |t| t.chars().take(40).collect());
        self.donde.set_text(&format!("{t}  ·  {:.0} %", self.avance() * 100.0));
    }

    pub fn recordar(&self) {
        if let (Some(v), c) = (self.v.upgrade(), self.cap.get()) && c != usize::MAX {
            let _ = v.biblio.guardar_lugar(&self.ruta, &format!("{c} {}", self.fraccion.get()), self.avance());
        }
    }
    pub fn volver_al_lugar(&self, s: &str) {
        let mut i = s.split(' ');
        let c = i.next().and_then(|s| s.parse().ok()).unwrap_or(0usize).min(self.caps.len() - 1);
        self.cargar(c, i.next().and_then(|s| s.parse().ok()).map(Destino::Fraccion));
    }

    fn convertir(self: &Rc<Self>) {
        let c = gtk::Box::builder().orientation(gtk::Orientation::Vertical).margin_start(20).margin_end(20).margin_bottom(20).build();
        let t = adw::ToolbarView::builder().content(&c).build();
        t.add_top_bar(&adw::HeaderBar::new());
        let d = adw::Dialog::builder().title("Convertir el libro").child(&t).content_width(460).build();
        let y = self.clone();
        c.append(&dialogos::lista_formatos(&[Formato::Pdf, Formato::Word, Formato::Texto, Formato::Markdown, Formato::Html], glib::clone!(#[weak] d, move |f| {
            d.close();
            let Some(v) = y.v.upgrade() else { return };
            let y = y.clone();
            glib::spawn_future_local(async move {
                let n = y.ruta.with_extension(f.extension());
                let Some(r) = dialogos::guardar_en(&v.win, &n).await else { return };
                v.avisar("Convirtiendo…");
                let de = y.ruta.clone();
                match gio::spawn_blocking(move || convertir::de_epub(&mut Libro::abrir(&de)?, f, &r)).await {
                    Ok(Ok(r)) => v.avisar(&format!("Listo: {}", r.file_name().unwrap_or_default().to_string_lossy())),
                    Ok(Err(e)) => v.avisar(&e.to_string()),
                    Err(_) => v.avisar("No se pudo convertir el libro"),
                }
            });
        })));
        if let Some(v) = self.v.upgrade() {
            d.present(Some(&v.win));
        }
    }
}

impl Drop for LibroVista {
    fn drop(&mut self) {
        LIBROS.with_borrow_mut(|l| l.remove(&self.id));
    }
}
