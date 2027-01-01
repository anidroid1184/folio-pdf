//! La ventana: la biblioteca y una pestaña por documento abierto.

use crate::doc_vista::{self, DocVista};
use crate::libro_vista::{self, LibroVista};
use crate::dialogos;
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use motor::biblioteca::{Biblioteca, Cita, Ficha, Filtro, Orden};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

#[derive(Clone)]
pub enum Pestana {
    Doc(Rc<DocVista>),
    Libro(Rc<LibroVista>),
}
impl Pestana {
    fn ruta(&self) -> PathBuf {
        match self { Self::Doc(d) => d.ruta.borrow().clone(), Self::Libro(l) => l.ruta.clone() }
    }
    fn titulo(&self) -> String {
        match self {
            Self::Doc(d) => format!("{}{}", if d.lienzo.estado().cambiado { "• " } else { "" }, d.titulo.borrow()),
            Self::Libro(l) => l.titulo.clone(),
        }
    }
    fn acciones(&self) -> gio::SimpleActionGroup {
        match self { Self::Doc(d) => d.acciones.clone(), Self::Libro(l) => l.acciones.clone() }
    }
    fn recordar(&self) {
        match self { Self::Doc(d) => d.recordar(), Self::Libro(l) => l.recordar() }
    }
}

pub struct Ventana {
    pub win: adw::ApplicationWindow,
    pub biblio: Biblioteca,
    avisos: adw::ToastOverlay,
    pestanas: adw::TabView,
    barra: adw::TabBar,
    cabeceras: gtk::Stack,
    abiertas: RefCell<Vec<(adw::TabPage, Pestana)>>,
    hogar: RefCell<Option<adw::TabPage>>,
    // Biblioteca
    filtro: RefCell<Filtro>,
    orden: Cell<Orden>,
    fichas: gio::ListStore,
    citas: gio::ListStore,
    lateral: gtk::ListBox,
    filas: RefCell<Vec<Filtro>>,
    campo: gtk::SearchEntry,
    pila: gtk::Stack,
    donde: [gtk::ToggleButton; 2],
    cambia: gtk::Revealer,
    seguir: gtk::Box,
    nombre: gtk::Label,
    cuantos: gtk::Label,
    avance: gtk::Label,
    girando: gtk::Spinner,
    indexando: Cell<bool>,
    otra_vez: Cell<bool>,
    turno: Cell<u64>,
}

thread_local!(static UNA: RefCell<Option<Rc<Ventana>>> = const { RefCell::new(None) });

impl Ventana {
    pub fn obtener(app: &adw::Application) -> Rc<Self> {
        if let Some(v) = UNA.with_borrow(|v| v.clone()) {
            return v;
        }
        let v = Self::nueva(app);
        UNA.set(Some(v.clone()));
        v
    }

    fn nueva(app: &adw::Application) -> Rc<Self> {
        let win = adw::ApplicationWindow::builder().application(app).title("Folio").default_width(1240).default_height(820).width_request(420).height_request(360).icon_name(crate::ID).build();
        let biblio = Biblioteca::abrir(&crate::datos(), &crate::cache()).expect("No se pudo abrir la biblioteca");
        let pestanas = adw::TabView::new();
        let cabeceras = gtk::Stack::new();
        let barra = adw::TabBar::builder().view(&pestanas).autohide(false).expand_tabs(false).visible(false).build();
        let caja = adw::ToolbarView::builder().content(&pestanas).top_bar_style(adw::ToolbarStyle::RaisedBorder).build();
        caja.add_top_bar(&cabeceras);
        caja.add_top_bar(&barra);
        let avisos = adw::ToastOverlay::new();
        avisos.set_child(Some(&caja));
        win.set_content(Some(&avisos));
        let donde = [gtk::ToggleButton::with_label("En los títulos"), gtk::ToggleButton::with_label("Dentro de los documentos")];
        donde[1].set_group(Some(&donde[0]));
        donde[0].set_active(true);

        let v = Rc::new(Self {
            win, biblio, avisos, pestanas, barra, cabeceras, abiertas: Default::default(), hogar: Default::default(),
            filtro: Default::default(), orden: Default::default(),
            fichas: gio::ListStore::new::<glib::BoxedAnyObject>(), citas: gio::ListStore::new::<glib::BoxedAnyObject>(),
            lateral: gtk::ListBox::builder().css_classes(["navigation-sidebar"]).build(), filas: Default::default(),
            campo: gtk::SearchEntry::builder().placeholder_text("Buscar en toda la biblioteca").width_request(340).build(),
            pila: gtk::Stack::new(), donde, cambia: gtk::Revealer::new(), seguir: gtk::Box::builder().spacing(14).homogeneous(true).build(),
            nombre: gtk::Label::builder().css_classes(["grande"]).xalign(0.0).build(), cuantos: gtk::Label::builder().css_classes(["dim-label"]).xalign(0.0).valign(gtk::Align::Baseline).build(),
            avance: gtk::Label::builder().css_classes(["num"]).ellipsize(gtk::pango::EllipsizeMode::Middle).xalign(0.0).hexpand(true).build(),
            girando: gtk::Spinner::new(), indexando: Cell::new(false), otra_vez: Cell::new(false), turno: Cell::new(0),
        });
        v.armar_biblioteca();
        v.armar_acciones();

        let w = Rc::downgrade(&v);
        v.pestanas.connect_selected_page_notify(move |_| if let Some(v) = w.upgrade() { v.al_cambiar_pestana() });
        let w = Rc::downgrade(&v);
        v.pestanas.connect_close_page(move |_, p| {
            if let Some(v) = w.upgrade() {
                v.cerrar_pestana(p);
            }
            glib::Propagation::Stop
        });
        let w = Rc::downgrade(&v);
        v.win.connect_close_request(move |_| {
            let Some(v) = w.upgrade() else { return glib::Propagation::Proceed };
            let l = v.abiertas.borrow().clone();
            l.iter().for_each(|p| p.1.recordar());
            let sin: Vec<_> = l.into_iter().filter(|p| matches!(&p.1, Pestana::Doc(d) if d.lienzo.estado().cambiado)).collect();
            if sin.is_empty() {
                UNA.set(None);
                return glib::Propagation::Proceed;
            }
            glib::spawn_future_local(async move {
                for (p, t) in sin {
                    v.pestanas.set_selected_page(&p);
                    if !v.puede_cerrar(&t).await {
                        return;
                    }
                }
                UNA.set(None);
                v.win.destroy();
            });
            glib::Propagation::Stop
        });
        let soltar = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let w = Rc::downgrade(&v);
        soltar.connect_drop(move |_, x, _, _| {
            let (Some(v), Ok(l)) = (w.upgrade(), x.get::<gdk::FileList>()) else { return false };
            l.files().iter().filter_map(|f| f.path()).for_each(|r| v.abrir(r, None, None));
            true
        });
        v.win.add_controller(soltar);
        let est = adw::StyleManager::default();
        let w = v.win.downgrade();
        let pintar = move |e: &adw::StyleManager| if let Some(w) = w.upgrade() { if e.is_dark() { w.add_css_class("oscuro") } else { w.remove_css_class("oscuro") } };
        pintar(&est);
        est.connect_dark_notify(pintar);

        v.refrescar();
        if !v.biblio.carpetas().unwrap_or_default().is_empty() {
            v.indexar();
        }
        v
    }

    pub fn avisar(&self, s: &str) {
        self.avisos.add_toast(adw::Toast::builder().title(glib::markup_escape_text(s)).timeout(4).build());
    }

    fn armar_acciones(self: &Rc<Self>) {
        macro_rules! accion { ($n:literal, |$y:ident| $b:expr) => {{
            let a = gio::SimpleAction::new($n, None);
            let w = Rc::downgrade(self);
            a.connect_activate(move |_, _| if let Some($y) = w.upgrade() { $b; });
            self.win.add_action(&a);
        }}; }
        accion!("abrir", |v| glib::spawn_future_local(async move {
            if let Some(l) = dialogos::elegir_documentos(&v.win).await { l.into_iter().for_each(|r| v.abrir(r, None, None)) }
        }));
        accion!("cerrar", |v| if let Some(p) = v.pestanas.selected_page() { if Some(&p) != v.hogar.borrow().as_ref() { v.pestanas.close_page(&p) } else { v.win.close() } });
        accion!("pantalla", |v| if v.win.is_fullscreen() { v.win.unfullscreen() } else { v.win.fullscreen() });
        accion!("biblioteca", |v| v.ir_a_biblioteca());
        accion!("agregar-carpeta", |v| glib::spawn_future_local(async move {
            if let Ok(f) = gtk::FileDialog::builder().title("Carpeta para la biblioteca").build().select_folder_future(Some(&v.win)).await && let Some(r) = f.path() {
                let _ = v.biblio.agregar_carpeta(&r);
                v.refrescar();
                v.indexar();
            }
        }));
        accion!("usar-comunes", |v| {
            for d in [glib::UserDirectory::Documents, glib::UserDirectory::Downloads] {
                if let Some(r) = glib::user_special_dir(d) { let _ = v.biblio.agregar_carpeta(&r); }
            }
            v.refrescar();
            v.indexar();
        });
        accion!("actualizar", |v| v.indexar());
        accion!("unir", |v| dialogos::unir(&v));
        accion!("imagenes-a-pdf", |v| dialogos::imagenes_a_pdf(&v));
        accion!("acerca", |v| {
            let d = adw::AboutDialog::builder().application_name("Folio").application_icon(crate::ID).version(env!("CARGO_PKG_VERSION")).developer_name("Juan Sebastian Valencia")
                .website("https://github.com/anidroid1184/folio-pdf").license_type(gtk::License::MitX11).comments("Leer, editar y organizar PDF y EPUB en Ubuntu.").build();
            d.add_legal_section("PDFium", None, gtk::License::Bsd3, None);
            d.add_legal_section("Tesseract OCR", None, gtk::License::Apache20, None);
            d.add_legal_section("Liberation y Caveat", None, gtk::License::Custom, Some("SIL Open Font License 1.1"));
            d.present(Some(&v.win));
        });
        let a = gio::SimpleAction::new_stateful("orden", Some(glib::VariantTy::STRING), &"recientes".to_variant());
        let w = Rc::downgrade(self);
        a.connect_activate(move |a, x| if let (Some(v), Some(x)) = (w.upgrade(), x) {
            a.set_state(x);
            v.orden.set(match x.str() { Some("nombre") => Orden::Nombre, Some("tamano") => Orden::Tamano, _ => Orden::Recientes });
            v.listar();
        });
        self.win.add_action(&a);
    }

    // ── Pestañas ──────────────────────────────────────────────────────────────

    /// Abre un archivo, o pasa a su pestaña si ya está abierto.
    pub fn abrir(self: &Rc<Self>, ruta: PathBuf, pagina: Option<usize>, busca: Option<String>) {
        let ruta = std::fs::canonicalize(&ruta).unwrap_or(ruta);
        if let Some((p, t)) = self.abiertas.borrow().iter().find(|p| p.1.ruta() == ruta).cloned() {
            self.pestanas.set_selected_page(&p);
            self.llevar(&t, pagina, busca);
            return;
        }
        let v = self.clone();
        glib::spawn_future_local(async move {
            v.indexar_uno(&ruta);
            let t = if motor::biblioteca::extension(&ruta) == "epub" {
                libro_vista::abrir(&v, &ruta).map(|l| Some(Pestana::Libro(l)))
            } else {
                doc_vista::abrir(&v, &ruta).await.map(|d| d.map(Pestana::Doc))
            };
            let t = match t {
                Ok(Some(t)) => t,
                Ok(None) => return,
                Err(e) => return v.avisar(&e.to_string()),
            };
            let (raiz, cab) = match &t {
                Pestana::Doc(d) => (d.raiz.clone().upcast::<gtk::Widget>(), d.cabecera.clone()),
                Pestana::Libro(l) => (l.raiz.clone(), l.cabecera.clone()),
            };
            v.cabeceras.add_child(&cab);
            let p = v.pestanas.append(&raiz);
            p.set_title(&t.titulo());
            p.set_tooltip(&glib::markup_escape_text(&ruta.to_string_lossy()));
            v.abiertas.borrow_mut().push((p.clone(), t.clone()));
            v.pestanas.set_selected_page(&p);
            v.al_cambiar_pestana();
            if pagina.is_none() {
                let l = v.biblio.lugar(&ruta).unwrap_or_default();
                match &t { Pestana::Doc(d) => d.volver_al_lugar(&l), Pestana::Libro(b) => b.volver_al_lugar(&l) }
            }
            v.llevar(&t, pagina, busca);
            t.recordar();
        });
    }
    fn llevar(&self, t: &Pestana, pagina: Option<usize>, busca: Option<String>) {
        match t {
            Pestana::Doc(d) => {
                if let Some(p) = pagina { d.lienzo.ir_a(p) }
                if let Some(b) = busca { d.buscar_desde_fuera(&b) }
            }
            Pestana::Libro(l) => if let Some(p) = pagina { l.ir_a(p, busca) },
        }
    }

    fn al_cambiar_pestana(self: &Rc<Self>) {
        let Some(p) = self.pestanas.selected_page() else { return };
        let t = self.abiertas.borrow().iter().find(|x| x.0 == p).map(|x| x.1.clone());
        match &t {
            Some(t) => {
                self.win.insert_action_group("doc", Some(&t.acciones()));
                match t {
                    Pestana::Doc(d) => { self.cabeceras.set_visible_child(&d.cabecera); d.lienzo.grab_focus(); }
                    Pestana::Libro(l) => self.cabeceras.set_visible_child(&l.cabecera),
                }
            }
            None => {
                self.win.insert_action_group("doc", None::<&gio::SimpleActionGroup>);
                self.cabeceras.set_visible_child_name("biblioteca");
                self.abiertas.borrow().iter().for_each(|p| p.1.recordar());
                self.listar();
            }
        }
        self.actualizar_titulos();
    }

    pub fn actualizar_titulos(&self) {
        self.barra.set_visible(!self.abiertas.borrow().is_empty());
        for (p, t) in self.abiertas.borrow().iter() {
            p.set_title(&t.titulo());
        }
        let a = self.pestanas.selected_page().map(|p| p.title().to_string()).filter(|t| t != "Biblioteca");
        self.win.set_title(Some(&a.map_or("Folio".into(), |t| format!("{t} · Folio"))));
    }

    pub fn ir_a_biblioteca(&self) {
        if let Some(p) = &*self.hogar.borrow() {
            self.pestanas.set_selected_page(p);
        }
    }

    fn cerrar_pestana(self: &Rc<Self>, p: &adw::TabPage) {
        let Some(t) = self.abiertas.borrow().iter().find(|x| x.0 == *p).map(|x| x.1.clone()) else {
            return self.pestanas.close_page_finish(p, false);
        };
        let (v, p) = (self.clone(), p.clone());
        glib::spawn_future_local(async move {
            let si = v.puede_cerrar(&t).await;
            if si {
                t.recordar();
                v.abiertas.borrow_mut().retain(|x| x.0 != p);
                match &t {
                    Pestana::Doc(d) => { d.lienzo.cerrar(); v.cabeceras.remove(&d.cabecera) }
                    Pestana::Libro(l) => v.cabeceras.remove(&l.cabecera),
                }
            }
            v.pestanas.close_page_finish(&p, si);
            v.al_cambiar_pestana();
        });
    }

    async fn puede_cerrar(&self, t: &Pestana) -> bool {
        let Pestana::Doc(d) = t else { return true };
        d.lienzo.terminar_texto(true);
        if !d.lienzo.estado().cambiado {
            return true;
        }
        let q = adw::AlertDialog::new(Some("¿Guardar los cambios?"), Some(&format!("«{}» tiene cambios sin guardar.", d.titulo.borrow())));
        q.add_responses(&[("no", "Cancelar"), ("botar", "Descartar"), ("si", "Guardar")]);
        q.set_response_appearance("botar", adw::ResponseAppearance::Destructive);
        q.set_response_appearance("si", adw::ResponseAppearance::Suggested);
        q.set_default_response(Some("si"));
        q.set_close_response("no");
        match q.choose_future(Some(&self.win)).await.as_str() {
            "si" => match d.guardar(false).await {
                Ok(b) => b,
                Err(e) => { self.avisar(&e.to_string()); false }
            },
            "botar" => true,
            _ => false,
        }
    }

    // ── Biblioteca ────────────────────────────────────────────────────────────

    fn armar_biblioteca(self: &Rc<Self>) {
        let cab = adw::HeaderBar::new();
        cab.set_title_widget(Some(&self.campo));
        let abrir = gtk::Button::builder().child(&adw::ButtonContent::builder().icon_name("document-open-symbolic").label("Abrir").build()).action_name("win.abrir").tooltip_text("Abrir un archivo (Ctrl+O)").build();
        cab.pack_start(&abrir);
        let menu = gio::Menu::new();
        let (a, b, c) = (gio::Menu::new(), gio::Menu::new(), gio::Menu::new());
        a.append(Some("Unir varios PDF…"), Some("win.unir"));
        a.append(Some("Crear PDF con imágenes…"), Some("win.imagenes-a-pdf"));
        for (t, o) in [("Más recientes", "recientes"), ("Por nombre", "nombre"), ("Más pesados", "tamano")] {
            b.append(Some(t), Some(&format!("win.orden::{o}")));
        }
        c.append(Some("Agregar carpeta…"), Some("win.agregar-carpeta"));
        c.append(Some("Actualizar biblioteca"), Some("win.actualizar"));
        c.append(Some("Acerca de Folio"), Some("win.acerca"));
        menu.append_section(None, &a);
        menu.append_section(Some("Ordenar"), &b);
        menu.append_section(None, &c);
        cab.pack_end(&gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&menu).primary(true).tooltip_text("Menú").build());
        self.cabeceras.add_named(&cab, Some("biblioteca"));

        // Barra lateral
        let pie = gtk::Box::builder().spacing(8).margin_start(14).margin_end(14).margin_top(8).margin_bottom(10).build();
        pie.append(&self.girando);
        pie.append(&self.avance);
        let lado = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        lado.append(&gtk::ScrolledWindow::builder().child(&self.lateral).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build());
        lado.append(&pie);
        let w = Rc::downgrade(self);
        self.lateral.connect_row_activated(move |_, r| if let Some(v) = w.upgrade() {
            let f = v.filas.borrow().get(r.index() as usize).cloned();
            if let Some(f) = f {
                v.filtro.replace(f);
                v.campo.set_text("");
                v.listar();
            }
        });

        // Cuadrícula
        let f = gtk::SignalListItemFactory::new();
        let w = Rc::downgrade(self);
        f.connect_setup(move |_, it| {
            let it = it.downcast_ref::<gtk::ListItem>().unwrap();
            let t = Tarjeta::nueva();
            let clic = gtk::GestureClick::builder().button(3).build();
            let (w, i2) = (w.clone(), it.downgrade());
            clic.connect_pressed(move |g, _, x, y| if let (Some(v), Some(it)) = (w.upgrade(), i2.upgrade())
                && let Some(f) = it.item().and_downcast::<glib::BoxedAnyObject>() {
                    let f = f.borrow::<Ficha>().clone();
                    v.menu_ficha(&g.widget().unwrap(), x, y, f);
                });
            t.raiz.add_controller(clic);
            it.set_child(Some(&t.raiz));
            unsafe { it.set_data("t", t) };
        });
        let w = Rc::downgrade(self);
        f.connect_bind(move |_, it| {
            let it = it.downcast_ref::<gtk::ListItem>().unwrap();
            let Some(v) = w.upgrade() else { return };
            let f = it.item().and_downcast::<glib::BoxedAnyObject>().unwrap();
            unsafe { it.data::<Tarjeta>("t").unwrap().as_ref().poner(&v, &f.borrow::<Ficha>()) };
        });
        let sel = gtk::SingleSelection::builder().model(&self.fichas).autoselect(false).can_unselect(true).build();
        let cuadricula = gtk::GridView::builder().model(&sel).factory(&f).min_columns(2).max_columns(12).css_classes(["cuadricula"]).build();
        let w = Rc::downgrade(self);
        cuadricula.connect_activate(move |_, i| if let Some(v) = w.upgrade()
            && let Some(f) = v.fichas.item(i).and_downcast::<glib::BoxedAnyObject>() { let r = f.borrow::<Ficha>().ruta.clone(); v.abrir(r, None, None) });

        // Resultados dentro de los documentos
        let fc = gtk::SignalListItemFactory::new();
        fc.connect_setup(|_, it| {
            let it = it.downcast_ref::<gtk::ListItem>().unwrap();
            let c = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).css_classes(["cita"]).build();
            c.append(&gtk::Label::builder().xalign(0.0).use_markup(true).ellipsize(gtk::pango::EllipsizeMode::End).build());
            c.append(&gtk::Label::builder().xalign(0.0).use_markup(true).wrap(true).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["dim-label"]).build());
            it.set_child(Some(&c));
        });
        fc.connect_bind(|_, it| {
            let it = it.downcast_ref::<gtk::ListItem>().unwrap();
            let o = it.item().and_downcast::<glib::BoxedAnyObject>().unwrap();
            let c = o.borrow::<Cita>();
            let caja = it.child().unwrap();
            let parte = if c.ficha.tipo == "epub" { "capítulo" } else { "página" };
            caja.first_child().and_downcast::<gtk::Label>().unwrap().set_markup(&format!("<b>{}</b>  <span alpha='60%'>{parte} {}</span>", glib::markup_escape_text(&c.ficha.titulo), c.pagina + 1));
            let m = glib::markup_escape_text(&c.fragmento.replace('\u{1}', "⟦").replace('\u{2}', "⟧")).replace('⟦', "<b>").replace('⟧', "</b>");
            caja.last_child().and_downcast::<gtk::Label>().unwrap().set_markup(&m);
        });
        let citas = gtk::ListView::builder().model(&gtk::NoSelection::new(Some(self.citas.clone()))).factory(&fc).single_click_activate(true).css_classes(["cuadricula"]).build();
        let w = Rc::downgrade(self);
        citas.connect_activate(move |_, i| if let Some(v) = w.upgrade()
            && let Some(o) = v.citas.item(i).and_downcast::<glib::BoxedAnyObject>() { let c = o.borrow::<Cita>().clone(); v.abrir(c.ficha.ruta, Some(c.pagina), Some(v.campo.text().into())) });

        let hola = adw::StatusPage::builder().icon_name(crate::ID).title("Todos tus documentos en un solo lugar")
            .description("Folio busca los PDF, EPUB y documentos de las carpetas que elijas.\nLos archivos se quedan donde están y nada sale de tu computador.").build();
        let bs = gtk::Box::builder().spacing(10).halign(gtk::Align::Center).build();
        bs.append(&gtk::Button::builder().label("Usar Documentos y Descargas").action_name("win.usar-comunes").css_classes(["pill", "suggested-action"]).build());
        bs.append(&gtk::Button::builder().label("Elegir carpeta…").action_name("win.agregar-carpeta").css_classes(["pill"]).build());
        hola.set_child(Some(&bs));
        for (n, w) in [
            ("fichas", gtk::ScrolledWindow::builder().child(&cuadricula).vexpand(true).build().upcast::<gtk::Widget>()),
            ("citas", gtk::ScrolledWindow::builder().child(&citas).vexpand(true).build().upcast()),
            ("vacio", adw::StatusPage::builder().icon_name("edit-find-symbolic").title("Nada por aquí").vexpand(true).build().upcast()),
            ("hola", hola.upcast()),
        ] {
            self.pila.add_named(&w, Some(n));
        }
        let enlazados = gtk::Box::builder().css_classes(["linked"]).halign(gtk::Align::Start).margin_start(32).margin_top(14).build();
        for b in &self.donde {
            enlazados.append(b);
        }
        self.cambia.set_child(Some(&enlazados));
        let w = Rc::downgrade(self);
        self.donde[1].connect_toggled(move |_| if let Some(v) = w.upgrade() { v.listar() });
        let encabezado = gtk::Box::builder().spacing(12).margin_start(32).margin_end(32).margin_top(20).margin_bottom(4).build();
        encabezado.append(&self.nombre);
        encabezado.append(&self.cuantos);
        self.seguir.set_margin_start(32);
        self.seguir.set_margin_end(32);
        self.seguir.set_margin_top(18);
        let c = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["estante"]).build();
        for w in [self.cambia.upcast_ref::<gtk::Widget>(), self.seguir.upcast_ref(), encabezado.upcast_ref(), self.pila.upcast_ref()] {
            c.append(w);
        }
        let partida = adw::OverlaySplitView::builder().sidebar(&lado).content(&c).min_sidebar_width(210.0).max_sidebar_width(250.0).build();
        let bp = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 760sp").unwrap());
        bp.add_setter(&partida, "collapsed", Some(&true.to_value()));
        self.win.add_breakpoint(bp);
        let b = gtk::ToggleButton::builder().icon_name("sidebar-show-symbolic").tooltip_text("Mostrar u ocultar el panel").build();
        partida.bind_property("show-sidebar", &b, "active").bidirectional().sync_create().build();
        cab.pack_start(&b);

        let w = Rc::downgrade(self);
        self.campo.connect_search_changed(move |_| if let Some(v) = w.upgrade() { v.listar() });
        let p = self.pestanas.append_pinned(&partida);
        p.set_title("Biblioteca");
        p.set_icon(Some(&gio::ThemedIcon::new("folio-libro-symbolic")));
        self.hogar.replace(Some(p));
    }

    /// Vuelve a armar la barra lateral y la lista.
    pub fn refrescar(self: &Rc<Self>) {
        while let Some(r) = self.lateral.first_child() {
            self.lateral.remove(&r);
        }
        let mut filas = vec![];
        let n = |f: &Filtro| self.biblio.listar(f, "", Orden::Nombre).map_or(0, |v| v.len());
        let mut poner = |icono: &str, t: &str, f: Filtro, cuenta: usize| {
            let c = gtk::Box::builder().spacing(10).build();
            c.append(&gtk::Image::from_icon_name(icono));
            c.append(&gtk::Label::builder().label(t).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).tooltip_text(t).build());
            c.append(&gtk::Label::builder().label(cuenta.to_string()).css_classes(["num"]).build());
            let r = gtk::ListBoxRow::builder().child(&c).build();
            self.lateral.append(&r);
            if f == *self.filtro.borrow() {
                self.lateral.select_row(Some(&r));
            }
            if let Filtro::Carpeta(d) = &f {
                let g = gtk::GestureClick::builder().button(3).build();
                let (w, d) = (Rc::downgrade(self), d.clone());
                g.connect_pressed(move |_, _, _, _| if let Some(v) = w.upgrade() {
                    let d = d.clone();
                    glib::spawn_future_local(async move {
                        if dialogos::confirmar(&v.win, "¿Quitar esta carpeta de la biblioteca?", &format!("{}\n\nLos archivos no se borran.", d.display()), "Quitar", false).await {
                            let _ = v.biblio.quitar_carpeta(&d);
                            v.filtro.replace(Filtro::Todos);
                            v.refrescar();
                        }
                    });
                });
                r.add_controller(g);
            }
            filas.push(f);
        };
        for (i, t, f) in [
            ("folio-libro-symbolic", "Todo", Filtro::Todos), ("document-open-recent-symbolic", "Leyendo", Filtro::Leyendo), ("starred-symbolic", "Favoritos", Filtro::Favoritos),
            ("mail-unread-symbolic", "Sin abrir", Filtro::SinAbrir), ("scanner-symbolic", "Escaneados sin texto", Filtro::Escaneados), ("edit-copy-symbolic", "Repetidos", Filtro::Repetidos),
        ] {
            let c = n(&f);
            if c > 0 || matches!(f, Filtro::Todos | Filtro::Leyendo) {
                poner(i, t, f, c);
            }
        }
        for (e, c) in self.biblio.etiquetas().unwrap_or_default() {
            poner("user-bookmarks-symbolic", &e.clone(), Filtro::Etiqueta(e), c as usize);
        }
        for r in self.biblio.carpetas().unwrap_or_default() {
            let c = n(&Filtro::Carpeta(r.clone()));
            poner("folder-symbolic", &r.file_name().unwrap_or_default().to_string_lossy(), Filtro::Carpeta(r.clone()), c);
        }
        let _ = poner;
        *self.filas.borrow_mut() = filas;
        self.listar();
    }

    fn listar(self: &Rc<Self>) {
        let q = self.campo.text().to_string();
        let busca = !q.trim().is_empty();
        self.cambia.set_reveal_child(busca);
        let filtro = self.filtro.borrow().clone();
        if busca && self.donde[1].is_active() {
            let v: Vec<_> = self.biblio.buscar(&q).unwrap_or_default().into_iter().map(glib::BoxedAnyObject::new).collect();
            self.nombre.set_text("Resultados");
            self.cuantos.set_text(&cuenta(v.len(), "fragmento", "fragmentos"));
            self.seguir.set_visible(false);
            self.pila.set_visible_child_name(if v.is_empty() { "vacio" } else { "citas" });
            return self.citas.splice(0, self.citas.n_items(), &v);
        }
        let v = self.biblio.listar(if busca { &Filtro::Todos } else { &filtro }, &q, self.orden.get()).unwrap_or_default();
        // Si los títulos no dicen nada, la respuesta puede estar adentro.
        if busca && v.is_empty() && !self.biblio.buscar(&q).unwrap_or_default().is_empty() {
            return self.donde[1].set_active(true);
        }
        let total: i64 = v.iter().map(|f| f.bytes).sum();
        self.nombre.set_text(&if busca { "Resultados".into() } else { match &filtro {
            Filtro::Todos => "Biblioteca".into(), Filtro::Leyendo => "Leyendo".into(), Filtro::Favoritos => "Favoritos".into(), Filtro::SinAbrir => "Sin abrir".into(),
            Filtro::Escaneados => "Escaneados sin texto".into(), Filtro::Repetidos => "Repetidos".into(), Filtro::Etiqueta(e) => e.clone(),
            Filtro::Carpeta(r) => r.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        }});
        self.cuantos.set_text(&format!("{} · {}", cuenta(v.len(), "documento", "documentos"), glib::format_size(total as u64)));
        let sin_carpetas = self.biblio.carpetas().unwrap_or_default().is_empty();
        let hola = sin_carpetas && v.is_empty() && !busca;
        self.nombre.parent().unwrap().set_visible(!hola);
        self.pila.set_visible_child_name(if hola { "hola" } else if v.is_empty() { "vacio" } else { "fichas" });
        // Continuar leyendo
        while let Some(c) = self.seguir.first_child() {
            self.seguir.remove(&c);
        }
        let leyendo: Vec<Ficha> = if filtro == Filtro::Todos && !busca {
            self.biblio.listar(&Filtro::Leyendo, "", Orden::Recientes).unwrap_or_default().into_iter().filter(|f| f.avance < 1.0).take(3).collect()
        } else { vec![] };
        self.seguir.set_visible(!leyendo.is_empty());
        for k in 0..3 {
            match leyendo.get(k) {
                Some(f) => self.seguir.append(&self.tarjeta_seguir(f.clone())),
                None => self.seguir.append(&gtk::Box::default()),
            }
        }
        let v: Vec<_> = v.into_iter().map(glib::BoxedAnyObject::new).collect();
        self.fichas.splice(0, self.fichas.n_items(), &v);
    }

    fn tarjeta_seguir(self: &Rc<Self>, f: Ficha) -> gtk::Button {
        let c = gtk::Box::builder().spacing(14).build();
        c.append(&portada(self, &f, 54, 74));
        let t = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).valign(gtk::Align::Center).hexpand(true).build();
        t.append(&gtk::Label::builder().label("Seguir leyendo").xalign(0.0).css_classes(["num"]).build());
        t.append(&gtk::Label::builder().label(&f.titulo).xalign(0.0).css_classes(["ficha-titulo"]).ellipsize(gtk::pango::EllipsizeMode::End).build());
        t.append(&gtk::ProgressBar::builder().fraction(f.avance).css_classes(["fina"]).margin_top(4).build());
        c.append(&t);
        let b = gtk::Button::builder().child(&c).css_classes(["flat", "seguir"]).build();
        let w = Rc::downgrade(self);
        b.connect_clicked(move |_| if let Some(v) = w.upgrade() { v.abrir(f.ruta.clone(), None, None) });
        b
    }

    fn menu_ficha(self: &Rc<Self>, en: &gtk::Widget, x: f64, y: f64, f: Ficha) {
        let p = gtk::Popover::builder().has_arrow(false).css_classes(["menu"]).halign(gtk::Align::Start).build();
        p.set_parent(en);
        p.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        let c = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let opciones: [(&str, u8); 7] = [("Abrir", 0), (if f.favorito { "Quitar de favoritos" } else { "Marcar como favorito" }, 1), ("Etiquetas…", 2), ("Cambiar nombre…", 3), ("Mover a otra carpeta…", 4), ("Mostrar en la carpeta", 5), ("Enviar a la papelera…", 6)];
        for (t, k) in opciones {
            let b = gtk::Button::builder().child(&gtk::Label::builder().label(t).xalign(0.0).build()).css_classes(["flat"]).build();
            let (w, f, p2) = (Rc::downgrade(self), f.clone(), p.downgrade());
            b.connect_clicked(move |_| {
                if let Some(p) = p2.upgrade() { p.popdown() }
                let (Some(v), f) = (w.upgrade(), f.clone()) else { return };
                glib::spawn_future_local(async move {
                    if let Err(e) = v.hacer_con(&f, k).await { v.avisar(&e.to_string()) }
                    if k > 0 { v.refrescar() }
                });
            });
            c.append(&b);
        }
        p.set_child(Some(&c));
        p.connect_closed(|p| { let p = p.clone(); glib::idle_add_local_once(move || p.unparent()); });
        p.popup();
    }

    async fn hacer_con(self: &Rc<Self>, f: &Ficha, k: u8) -> anyhow::Result<()> {
        let nombre = f.ruta.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if (3..=6).contains(&k) && k != 5 {
            anyhow::ensure!(!self.abiertas.borrow().iter().any(|p| p.1.ruta() == f.ruta), "Cierra primero la pestaña de ese documento");
        }
        match k {
            0 => self.abrir(f.ruta.clone(), None, None),
            1 => self.biblio.favorito(f.id, !f.favorito)?,
            2 => {
                let hay = self.biblio.etiquetas_de(f.id)?.join(", ");
                if let Some(s) = dialogos::pedir_texto(&self.win, "Etiquetas", "Sepáralas con comas. Por ejemplo: universidad, facturas", &hay, "Guardar", false).await {
                    self.biblio.etiquetar(f.id, &s.split(',').map(String::from).collect::<Vec<_>>())?;
                }
            }
            3 => {
                let tallo = f.ruta.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                if let Some(s) = dialogos::pedir_texto(&self.win, "Cambiar nombre", "Cambia el nombre del archivo en tu disco.", &tallo, "Cambiar", false).await.filter(|s| !s.trim().is_empty() && *s != tallo) {
                    anyhow::ensure!(!s.contains('/'), "El nombre no puede llevar /");
                    self.biblio.mover(f.id, &f.ruta.with_file_name(format!("{}.{}", s.trim(), f.ruta.extension().unwrap_or_default().to_string_lossy())))?;
                }
            }
            4 => {
                if let Ok(d) = gtk::FileDialog::builder().title("Mover a…").build().select_folder_future(Some(&self.win)).await && let Some(d) = d.path() {
                    self.biblio.mover(f.id, &d.join(&nombre))?;
                    self.avisar(&format!("Movido a {}", d.display()));
                }
            }
            5 => { let _ = gtk::FileLauncher::new(Some(&gio::File::for_path(&f.ruta))).open_containing_folder_future(Some(&self.win)).await; }
            _ => {
                if dialogos::confirmar(&self.win, "¿Enviar a la papelera?", &format!("{nombre}\n\nLo puedes recuperar desde la papelera de Ubuntu."), "Enviar", true).await {
                    gio::File::for_path(&f.ruta).trash_future(glib::Priority::DEFAULT).await.map_err(|e| anyhow::anyhow!("No se pudo enviar a la papelera: {e}"))?;
                    self.biblio.olvidar(f.id)?;
                }
            }
        }
        Ok(())
    }

    // ── Indexar ───────────────────────────────────────────────────────────────

    /// Lanza el mismo programa aparte y muestra su avance.
    pub fn indexar(self: &Rc<Self>) {
        if self.indexando.replace(true) {
            return self.otra_vez.set(true);
        }
        let Ok(yo) = std::env::current_exe() else { return };
        let Ok(p) = gio::Subprocess::newv(&[yo.as_os_str(), "--indexar".as_ref()], gio::SubprocessFlags::STDOUT_PIPE) else { return self.indexando.set(false) };
        let v = self.clone();
        self.girando.start();
        glib::spawn_future_local(async move {
            let l = gio::DataInputStream::new(&p.stdout_pipe().unwrap());
            let mut visto = 0;
            while let Ok(Some(s)) = l.read_line_utf8_future(glib::Priority::LOW).await {
                let c: Vec<&str> = s.split('\t').collect();
                if let [i, n, t] = c[..] {
                    v.avance.set_text(&if t.is_empty() { String::new() } else { format!("Leyendo {i} de {n}: {t}") });
                    // Se van viendo de a poco, sin redibujar por cada archivo.
                    let i: usize = i.parse().unwrap_or(0);
                    if i >= visto + 24 {
                        visto = i;
                        v.refrescar();
                    }
                }
            }
            let bien = p.wait_check_future().await.is_ok();
            v.girando.stop();
            v.avance.set_text("");
            v.indexando.set(false);
            v.refrescar();
            // Si un archivo tumbó el proceso, quedó marcado: se sigue con los demás.
            let n = v.turno.get();
            if (!bien && n < 20) || v.otra_vez.replace(false) {
                v.turno.set(n + 1);
                v.indexar();
            } else {
                v.turno.set(0);
            }
        });
    }

    /// Guarda en la biblioteca un archivo suelto, aunque no esté en sus carpetas.
    pub fn indexar_uno(self: &Rc<Self>, r: &Path) {
        // Se hace en otro hilo del motor, con su propia conexión.
        let (r, v) = (r.to_path_buf(), self.clone());
        glib::spawn_future_local(async move {
            let _ = crate::obrero::despacio(move |_| Biblioteca::abrir(&crate::datos(), &crate::cache())?.indexar_uno(&r)).await;
            if v.pestanas.selected_page() == *v.hogar.borrow() {
                v.refrescar();
            }
        });
    }
}

fn cuenta(n: usize, uno: &str, varios: &str) -> String {
    format!("{n} {}", if n == 1 { uno } else { varios })
}

/// Portada real o, si no hay, una hecha con el título.
fn portada(v: &Ventana, f: &Ficha, w: i32, h: i32) -> gtk::Widget {
    let r = v.biblio.portada(f.id);
    if let Ok(t) = gdk::Texture::from_filename(&r) {
        let k = (w as f64 / t.width() as f64).min(h as f64 / t.height() as f64);
        // Con su tamaño exacto, para que la sombra siga el borde y no la celda.
        let (w, h) = ((t.width() as f64 * k) as f32, (t.height() as f64 * k) as f32);
        let s = gtk::Snapshot::new();
        s.append_scaled_texture(&t, gtk::gsk::ScalingFilter::Trilinear, &gtk::graphene::Rect::new(0.0, 0.0, w, h));
        let p = gtk::Picture::builder().css_classes(["portada"]).overflow(gtk::Overflow::Hidden).halign(gtk::Align::Center).valign(gtk::Align::End).can_shrink(false).build();
        p.set_paintable(s.to_paintable(Some(&gtk::graphene::Size::new(w, h))).as_ref());
        return p.upcast();
    }
    let t = match f.tipo.as_str() { "pdf" => "t-pdf", "epub" => "t-epub", _ => "t-oficina" };
    let l = gtk::Label::builder().label(if w < 80 { f.tipo.to_uppercase() } else { f.titulo.clone() }).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(5).ellipsize(gtk::pango::EllipsizeMode::End).xalign(0.0).yalign(0.0).hexpand(true).build();
    let c = gtk::Box::builder().css_classes(if w < 80 { vec!["portada", t] } else { vec!["portada", "hecha", t] }).halign(gtk::Align::Center).valign(gtk::Align::End).overflow(gtk::Overflow::Hidden).build();
    if w < 80 { l.set_xalign(0.5); l.set_yalign(0.5); l.set_hexpand(true); l.add_css_class("num"); c.add_css_class("sello-chico") }
    c.set_size_request(w.min(h * 3 / 4), h);
    c.append(&l);
    c.upcast()
}

struct Tarjeta {
    raiz: gtk::Box,
    hueco: gtk::Overlay,
    titulo: gtk::Label,
    sub: gtk::Label,
    barra: gtk::ProgressBar,
}
impl Tarjeta {
    fn nueva() -> Self {
        let raiz = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).width_request(150).build();
        let hueco = gtk::Overlay::builder().height_request(204).build();
        let titulo = gtk::Label::builder().css_classes(["ficha-titulo"]).xalign(0.0).wrap(true).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).width_chars(16).max_width_chars(16).margin_top(8).build();
        let sub = gtk::Label::builder().css_classes(["num"]).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(20).build();
        let barra = gtk::ProgressBar::builder().css_classes(["fina"]).margin_top(3).build();
        for w in [hueco.upcast_ref::<gtk::Widget>(), titulo.upcast_ref(), sub.upcast_ref(), barra.upcast_ref()] {
            raiz.append(w);
        }
        Self { raiz, hueco, titulo, sub, barra }
    }
    fn poner(&self, v: &Ventana, f: &Ficha) {
        let p = portada(v, f, 150, 200);
        self.hueco.set_child(Some(&p));
        let mut c = self.hueco.first_child();
        while let Some(w) = c {
            c = w.next_sibling();
            if w.has_css_class("sello") {
                self.hueco.remove_overlay(&w);
            }
        }
        let sello = if f.escaneado { "SIN TEXTO".into() } else if f.tipo != "pdf" { f.tipo.to_uppercase() } else if f.favorito { "★".into() } else { String::new() };
        if !sello.is_empty() {
            self.hueco.add_overlay(&gtk::Label::builder().label(sello).css_classes(["sello"]).halign(gtk::Align::Center).valign(gtk::Align::End).margin_bottom(8).build());
        }
        self.titulo.set_text(&f.titulo);
        self.raiz.set_tooltip_text(Some(&f.ruta.to_string_lossy()));
        self.sub.set_text(&if !f.problema.is_empty() { f.problema.clone() } else {
            let n = if f.tipo == "epub" { cuenta(f.paginas as usize, "capítulo", "capítulos") } else if f.tipo == "pdf" { cuenta(f.paginas as usize, "página", "páginas") } else { "Documento".into() };
            format!("{n} · {}", glib::format_size(f.bytes as u64))
        });
        // Invisible pero con su espacio, para que todas las fichas queden alineadas.
        self.barra.set_opacity(if f.abierto > 0 { 1.0 } else { 0.0 });
        self.barra.set_fraction(f.avance);
    }
}
