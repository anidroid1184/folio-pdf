//! Una pestaña con un PDF: leer, editar, organizar páginas y las herramientas del documento.

use crate::lienzo::{Ajuste, CIEN, Evento, Herramienta, Lienzo, textura};
use crate::obrero::{self, despacio, doc, pedir};
use crate::ventana::Ventana;
use crate::{dialogos, firmas, paginas};
use adw::prelude::*;
use anyhow::Result;
use gtk::{gdk, gio, glib};
use motor::editar::{Cambio, Estilo, Familia, Tipo};
use motor::pdf::{Documento, Tono};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

pub struct DocVista {
    pub v: Weak<Ventana>,
    pub id: u64,
    pub lienzo: Lienzo,
    pub cabecera: adw::HeaderBar,
    pub raiz: gtk::Overlay,
    pub acciones: gio::SimpleActionGroup,
    pub ruta: RefCell<PathBuf>,
    pub titulo: RefCell<String>,
    /// Si vino de Word o similar, se ve una copia en PDF y «Guardar» pide un nombre nuevo.
    pub prestado: bool,
    firmado: bool,
    avisado: Cell<bool>,
    nombre: adw::WindowTitle,
    guardar: gtk::Button,
    modos: [gtk::ToggleButton; 3],
    cuerpo: gtk::Stack,
    lado: adw::OverlaySplitView,
    barra: gtk::Revealer,
    props: gtk::Stack,
    minis: gio::ListStore,
    lista_minis: gtk::ListView,
    pagina: gtk::Entry,
    total: gtk::Label,
    porciento: gtk::Label,
    buscador: gtk::SearchBar,
    cuenta: gtk::Label,
    busqueda: Cell<u64>,
    acciones_texto: gtk::Popover,
    prop: Props,
    pub rejilla: paginas::Paginas,
}

struct Props {
    tam: gtk::SpinButton,
    color: gtk::ColorDialogButton,
    familia: gtk::DropDown,
    negrita: gtk::ToggleButton,
    cursiva: gtk::ToggleButton,
    encajar: gtk::CheckButton,
    grueso: gtk::Scale,
    callado: Cell<bool>,
}

pub fn boton(icono: &str, ayuda: &str, accion: &str) -> gtk::Button {
    gtk::Button::builder().icon_name(icono).tooltip_text(ayuda).action_name(accion).css_classes(["flat"]).build()
}

/// Abre el archivo en el motor. Pide la contraseña si hace falta.
pub async fn abrir(v: &Rc<Ventana>, ruta: &Path) -> Result<Option<Rc<DocVista>>> {
    let id = obrero::nuevo_id();
    let oficina = motor::biblioteca::OFICINA.contains(&motor::biblioteca::extension(ruta).as_str());
    let real = if oficina {
        v.avisar("Preparando el documento con LibreOffice…");
        let r = ruta.to_path_buf();
        let b = gio::spawn_blocking(move || -> Result<Vec<u8>> {
            let t = motor::convertir::temporal()?;
            Ok(std::fs::read(motor::convertir::oficina_a_pdf(&r, &t.0)?)?)
        }).await.map_err(|_| anyhow::anyhow!("LibreOffice falló"))??;
        Some(b)
    } else {
        None
    };
    let mut clave: Option<String> = None;
    loop {
        let (r, c, b) = (ruta.to_path_buf(), clave.clone(), real.clone());
        let x = pedir(move |ds| {
            let mut d = match b {
                Some(b) => Documento::de_bytes(b, None)?,
                None => Documento::abrir(&r, c.as_deref())?,
            };
            d.ruta = Some(r);
            let t = (d.tamanos(), motor::convertir::titulo_de(&d), d.firmas_digitales() > 0);
            ds.insert(id, d);
            Ok(t)
        }).await;
        match x {
            Ok((t, titulo, firmado)) => {
                anyhow::ensure!(!t.is_empty(), "El PDF no tiene páginas");
                return Ok(Some(DocVista::nueva(v, id, ruta, titulo, t, oficina, firmado)));
            }
            Err(e) if e.is::<motor::pdf::PideClave>() => {
                match dialogos::pedir_texto(&v.win, "Documento protegido", if clave.is_some() { "Esa contraseña no funcionó. Intenta de nuevo." } else { "Escribe la contraseña para abrirlo." }, "", "Abrir", true).await {
                    Some(c) => clave = Some(c),
                    None => return Ok(None),
                }
            }
            Err(e) => return Err(e),
        }
    }
}

impl DocVista {
    fn nueva(v: &Rc<Ventana>, id: u64, ruta: &Path, titulo: String, tamanos: Vec<(f32, f32)>, prestado: bool, firmado: bool) -> Rc<Self> {
        let lienzo = Lienzo::nuevo(id);
        // Sin esto, al recibir el foco el lienzo saltaría a la primera página.
        let puerto = gtk::Viewport::builder().scroll_to_focus(false).child(&lienzo).build();
        let rollo = gtk::ScrolledWindow::builder().child(&puerto).hexpand(true).vexpand(true).css_classes(["mesa"]).build();
        let cabecera = adw::HeaderBar::new();
        let nombre = adw::WindowTitle::new(&titulo, "");

        // Modos
        let modos = [("Leer", "Leer y marcar"), ("Editar", "Cambiar texto, imágenes y más"), ("Páginas", "Ordenar, girar, unir y separar páginas")]
            .map(|(t, a)| gtk::ToggleButton::builder().label(t).tooltip_text(a).build());
        modos[1].set_group(Some(&modos[0]));
        modos[2].set_group(Some(&modos[0]));
        let caja = gtk::Box::builder().css_classes(["linked", "modos"]).valign(gtk::Align::Center).build();
        modos.iter().for_each(|m| caja.append(m));

        let b_lado = gtk::ToggleButton::builder().icon_name("sidebar-show-symbolic").tooltip_text("Panel lateral (F9)").css_classes(["flat"]).build();
        cabecera.pack_start(&b_lado);
        cabecera.pack_start(&caja);
        cabecera.set_title_widget(Some(&nombre));
        let menu = gio::Menu::new();
        let sec = |v: &[(&str, &str)]| {
            let m = gio::Menu::new();
            v.iter().for_each(|(t, a)| m.append(Some(t), Some(a)));
            menu.append_section(None, &m);
        };
        sec(&[("Guardar como…", "doc.guardar-como"), ("Imprimir…", "doc.imprimir")]);
        sec(&[("Reconocer texto (OCR)…", "doc.ocr"), ("Convertir a otro formato…", "doc.convertir"), ("Copiar todo el texto", "doc.copiar-todo"), ("Aplanar PDF…", "doc.aplanar")]);
        sec(&[("Dos páginas", "doc.dobles"), ("Mostrar en la carpeta", "doc.carpeta")]);
        cabecera.pack_end(&gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&menu).tooltip_text("Herramientas").primary(true).build());
        let guardar = gtk::Button::builder().label("Guardar").css_classes(["suggested-action"]).action_name("doc.guardar").visible(false).tooltip_text("Guardar (Ctrl+S)").build();
        cabecera.pack_end(&guardar);
        cabecera.pack_end(&boton("system-search-symbolic", "Buscar (Ctrl+F)", "doc.buscar"));
        let firmar = gtk::Button::builder().child(&adw::ButtonContent::builder().icon_name("document-edit-symbolic").label("Firmar").build()).action_name("doc.firmar").css_classes(["flat"]).tooltip_text("Poner tu firma").build();
        cabecera.pack_end(&firmar);

        // Panel lateral
        let minis = gio::ListStore::new::<glib::BoxedAnyObject>();
        let lista_minis = gtk::ListView::builder().css_classes(["navigation-sidebar", "minis"]).build();
        let lado = adw::OverlaySplitView::builder().show_sidebar(false).min_sidebar_width(190.0).max_sidebar_width(250.0).build();
        b_lado.bind_property("active", &lado, "show-sidebar").bidirectional().sync_create().build();

        // Píldora de abajo
        let pagina = gtk::Entry::builder().width_chars(3).max_width_chars(4).xalign(0.5).build();
        let total = gtk::Label::builder().css_classes(["dim-label"]).margin_end(8).build();
        let porciento = gtk::Label::builder().width_chars(5).build();
        let pildora = gtk::Box::builder().css_classes(["pildora"]).halign(gtk::Align::Center).valign(gtk::Align::End).spacing(2).build();
        let b_por = gtk::Button::builder().child(&porciento).css_classes(["flat"]).action_name("doc.ajustar").tooltip_text("Ajustar al ancho o a la página").build();
        for w in [pagina.upcast_ref::<gtk::Widget>(), total.upcast_ref(), boton("list-remove-symbolic", "Alejar (Ctrl+-)", "doc.alejar").upcast_ref(), b_por.upcast_ref(), boton("list-add-symbolic", "Acercar (Ctrl++)", "doc.acercar").upcast_ref(), boton("weather-clear-night-symbolic", "Papel, sepia o noche", "doc.tono").upcast_ref()] {
            pildora.append(w);
        }

        // Búsqueda
        let campo = gtk::SearchEntry::builder().placeholder_text("Buscar en el documento").width_request(300).build();
        let cuenta = gtk::Label::builder().css_classes(["dim-label", "num"]).width_chars(12).build();
        let caja_b = gtk::Box::builder().spacing(6).build();
        let (ant, sig) = (gtk::Button::from_icon_name("go-up-symbolic"), gtk::Button::from_icon_name("go-down-symbolic"));
        for w in [campo.upcast_ref::<gtk::Widget>(), ant.upcast_ref(), sig.upcast_ref(), cuenta.upcast_ref()] {
            caja_b.append(w);
        }
        let buscador = gtk::SearchBar::builder().child(&caja_b).build();
        buscador.connect_entry(&campo);

        let barra = gtk::Revealer::builder().transition_type(gtk::RevealerTransitionType::SlideDown).build();
        let props = gtk::Stack::builder().hhomogeneous(false).hexpand(true).build();
        let prop = Props {
            tam: gtk::SpinButton::with_range(4.0, 200.0, 1.0),
            color: gtk::ColorDialogButton::new(Some(gtk::ColorDialog::builder().with_alpha(false).title("Color").build())),
            familia: gtk::DropDown::from_strings(&["Letra original", "Sans", "Serif", "Mono"]),
            negrita: gtk::ToggleButton::builder().icon_name("format-text-bold-symbolic").tooltip_text("Negrita").build(),
            cursiva: gtk::ToggleButton::builder().icon_name("format-text-italic-symbolic").tooltip_text("Cursiva").build(),
            encajar: gtk::CheckButton::builder().label("Encajar").tooltip_text("Si el texto queda más largo, lo estrecha para que no se salga").build(),
            grueso: gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.5, 12.0, 0.5),
            callado: Cell::new(false),
        };
        prop.tam.set_digits(1);
        prop.color.set_rgba(&gdk::RGBA::new(0.08, 0.09, 0.13, 1.0));
        prop.grueso.set_value(2.0);

        let rejilla = paginas::Paginas::nueva();
        let cuerpo = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).transition_duration(120).build();
        let capa = gtk::Overlay::builder().child(&rollo).build();
        capa.add_overlay(&pildora);
        lado.set_content(Some(&capa));
        cuerpo.add_named(&lado, Some("lienzo"));
        cuerpo.add_named(&rejilla.raiz, Some("paginas"));
        let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
        col.append(&barra);
        col.append(&buscador);
        col.append(&cuerpo);
        let raiz = gtk::Overlay::builder().child(&col).build();

        let acciones_texto = gtk::Popover::builder().autohide(false).position(gtk::PositionType::Top).build();
        acciones_texto.set_parent(&lienzo);

        let yo = Rc::new(Self {
            v: Rc::downgrade(v), id, lienzo, cabecera, raiz, acciones: gio::SimpleActionGroup::new(), ruta: RefCell::new(ruta.into()), titulo: RefCell::new(titulo),
            prestado, firmado, avisado: Cell::new(false), nombre, guardar, modos, cuerpo, lado, barra, props, minis, lista_minis, pagina, total, porciento,
            buscador, cuenta, busqueda: Cell::new(0), acciones_texto, prop, rejilla,
        });
        yo.lienzo.poner_paginas(tamanos);
        yo.armar_barra();
        yo.armar_lado();
        yo.armar_acciones();
        yo.armar_texto();
        yo.rejilla.conectar(&yo);
        yo.al_cambiar();

        let w = Rc::downgrade(&yo);
        yo.lienzo.al_ocurrir(move |e| if let Some(y) = w.upgrade() { y.evento(e) });
        for (k, m) in yo.modos.iter().enumerate() {
            let w = Rc::downgrade(&yo);
            m.connect_toggled(move |m| if let (true, Some(y)) = (m.is_active(), w.upgrade()) { y.modo(k) });
        }
        yo.modos[0].set_active(true);
        let w = Rc::downgrade(&yo);
        yo.pagina.connect_activate(move |e| if let (Some(y), Ok(n)) = (w.upgrade(), e.text().trim().parse::<usize>()) {
            y.lienzo.ir_a(n.clamp(1, y.lienzo.paginas()) - 1);
            y.lienzo.grab_focus();
        });
        let w = Rc::downgrade(&yo);
        campo.connect_search_changed(move |c| if let Some(y) = w.upgrade() { y.buscar(c.text().into()) });
        for (b, p) in [(&ant, -1), (&sig, 1)] {
            let w = Rc::downgrade(&yo);
            b.connect_clicked(move |_| if let Some(y) = w.upgrade() { y.saltar(p) });
        }
        let w = Rc::downgrade(&yo);
        campo.connect_activate(move |_| if let Some(y) = w.upgrade() { y.saltar(1) });
        let w = Rc::downgrade(&yo);
        yo.buscador.connect_search_mode_enabled_notify(move |b| if let (false, Some(y)) = (b.is_search_mode(), w.upgrade()) {
            y.busqueda.set(y.busqueda.get() + 1);
            y.lienzo.poner_hallazgos(vec![], None);
            y.lienzo.grab_focus();
        });
        yo
    }

    pub fn ventana(&self) -> Rc<Ventana> {
        self.v.upgrade().expect("la ventana vive más que sus pestañas")
    }

    fn evento(self: &Rc<Self>, e: Evento) {
        match e {
            Evento::Pagina(p) => {
                if !self.pagina.has_focus() {
                    self.pagina.set_text(&(p + 1).to_string());
                }
                if let Some(s) = self.lista_minis.model().and_downcast::<gtk::SingleSelection>()
                    && s.selected() != p as u32
                {
                    self.prop.callado.set(true);
                    s.set_selected(p as u32);
                    self.prop.callado.set(false);
                    if self.lado.shows_sidebar() {
                        self.lista_minis.scroll_to(p as u32, gtk::ListScrollFlags::NONE, None);
                    }
                }
            }
            Evento::Zoom => self.porciento.set_text(&format!("{:.0} %", self.lienzo.zoom() / CIEN * 100.0)),
            Evento::Cambio => self.al_cambiar(),
            Evento::Aviso(s) => self.ventana().avisar(&s),
            Evento::Web(u) => {
                let w = self.ventana();
                glib::spawn_future_local(async move {
                    // Se muestra la dirección real antes de salir del programa.
                    if dialogos::confirmar(&w.win, "¿Abrir este enlace?", &u, "Abrir", false).await {
                        let _ = gtk::UriLauncher::new(&u).launch_future(Some(&w.win)).await;
                    }
                });
            }
            Evento::Nota { pagina, x, y, elemento } => dialogos::nota(self, pagina, x, y, elemento),
            Evento::Elegido => self.mostrar_props(),
            Evento::TextoElegido => self.mostrar_acciones_texto(),
        }
    }

    fn al_cambiar(self: &Rc<Self>) {
        let e = self.lienzo.estado();
        self.guardar.set_visible(e.cambiado);
        for (n, si) in [("deshacer", e.deshacer), ("rehacer", e.rehacer)] {
            if let Some(a) = self.acciones.lookup_action(n).and_downcast::<gio::SimpleAction>() {
                a.set_enabled(si);
            }
        }
        if self.firmado && e.cambiado && !self.avisado.replace(true) {
            self.ventana().avisar("Este PDF tenía una firma digital con certificado: al cambiarlo deja de ser válida");
        }
        let n = self.lienzo.paginas();
        self.total.set_text(&format!("de {n}"));
        self.pagina.set_text(&(self.lienzo.pagina() + 1).to_string());
        self.nombre.set_title(&self.titulo.borrow());
        self.nombre.set_subtitle(&format!("{}{}", self.ruta.borrow().file_name().unwrap_or_default().to_string_lossy(), if e.cambiado { " · sin guardar" } else { "" }));
        let p = self.lienzo.pagina() as u32;
        let v: Vec<glib::BoxedAnyObject> = (0..n).map(glib::BoxedAnyObject::new).collect();
        self.prop.callado.set(true);
        self.minis.splice(0, self.minis.n_items(), &v);
        if let Some(s) = self.lista_minis.model().and_downcast::<gtk::SingleSelection>() {
            s.set_selected(p.min(n as u32 - 1));
        }
        self.prop.callado.set(false);
        self.rejilla.refrescar(self);
        self.ventana().actualizar_titulos();
    }

    fn modo(self: &Rc<Self>, k: usize) {
        self.barra.set_reveal_child(k == 1);
        self.cuerpo.set_visible_child_name(if k == 2 { "paginas" } else { "lienzo" });
        self.lienzo.poner_herramienta(if k == 1 { Herramienta::Mover } else { Herramienta::Leer });
        if k == 1 && let Some(b) = self.herramienta_activa(0) {
            b.set_active(true);
        }
        if k == 2 {
            self.buscador.set_search_mode(false);
            self.rejilla.refrescar(self);
        } else {
            self.lienzo.grab_focus();
        }
    }
    pub fn a_leer(&self) {
        self.modos[0].set_active(true);
    }
    pub fn a_editar(&self) {
        self.modos[1].set_active(true);
    }

    fn herramienta_activa(&self, n: usize) -> Option<gtk::ToggleButton> {
        let caja = self.barra.child()?.first_child()?;
        let mut w = caja.first_child();
        for _ in 0..n {
            w = w?.next_sibling();
        }
        w.and_downcast()
    }

    // ── Barra de edición ──────────────────────────────────────────────────────

    fn armar_barra(self: &Rc<Self>) {
        let fila = gtk::Box::builder().spacing(4).css_classes(["herramientas", "toolbar"]).build();
        let h = gtk::Box::builder().spacing(2).build();
        let mut primero: Option<gtk::ToggleButton> = None;
        for (icono, texto, ayuda, t) in [
            ("folio-cursor-symbolic", "Elegir", "Elige, mueve y cambia de tamaño. Doble clic en un texto para corregirlo", Herramienta::Mover),
            ("folio-texto-symbolic", "Texto", "Escribe texto nuevo", Herramienta::Texto),
            ("folio-resaltar-symbolic", "Resaltar", "Arrastra sobre el texto", Herramienta::Resaltar),
            ("format-text-underline-symbolic", "", "Subrayar", Herramienta::Subrayar),
            ("format-text-strikethrough-symbolic", "", "Tachar", Herramienta::Tachar),
            ("document-edit-symbolic", "Lápiz", "Dibuja a mano", Herramienta::Lapiz),
            ("folio-nota-symbolic", "Nota", "Deja una nota en la página", Herramienta::Nota),
        ] {
            let b = gtk::ToggleButton::builder().tooltip_text(ayuda).css_classes(["flat"]).build();
            if texto.is_empty() { b.set_icon_name(icono) } else { b.set_child(Some(&adw::ButtonContent::builder().icon_name(icono).label(texto).build())) }
            b.set_group(primero.as_ref());
            primero.get_or_insert(b.clone());
            let w = Rc::downgrade(self);
            b.connect_toggled(move |b| if let (true, Some(y)) = (b.is_active(), w.upgrade()) {
                y.lienzo.poner_herramienta(t);
                y.mostrar_props();
            });
            h.append(&b);
        }
        fila.append(&h);
        fila.append(&gtk::Separator::builder().orientation(gtk::Orientation::Vertical).margin_start(4).margin_end(4).build());
        let im = gtk::Button::builder().child(&adw::ButtonContent::builder().icon_name("folio-imagen-symbolic").label("Imagen").build()).action_name("doc.imagen").css_classes(["flat"]).tooltip_text("Insertar una imagen").build();
        fila.append(&im);
        fila.append(&gtk::Separator::builder().orientation(gtk::Orientation::Vertical).margin_start(4).margin_end(8).build());

        // Propiedades
        let p = &self.prop;
        let t = gtk::Box::builder().spacing(6).valign(gtk::Align::Center).build();
        let bi = gtk::Box::builder().css_classes(["linked"]).build();
        bi.append(&p.negrita);
        bi.append(&p.cursiva);
        for w in [p.familia.upcast_ref::<gtk::Widget>(), p.tam.upcast_ref(), bi.upcast_ref(), p.color.upcast_ref(), p.encajar.upcast_ref()] {
            t.append(w);
        }
        t.append(&boton("user-trash-symbolic", "Borrar (Supr)", "doc.borrar"));
        let i = gtk::Box::builder().spacing(4).build();
        for (tx, a) in [("Reemplazar…", "doc.cambiar-imagen"), ("Guardar imagen…", "doc.sacar-imagen"), ("Girar", "doc.girar-imagen")] {
            i.append(&gtk::Button::builder().label(tx).action_name(a).css_classes(["flat"]).build());
        }
        i.append(&boton("user-trash-symbolic", "Borrar (Supr)", "doc.borrar"));
        let m = gtk::Box::builder().spacing(6).build();
        m.append(&gtk::Label::builder().label("Marca").css_classes(["dim-label"]).build());
        m.append(&boton("user-trash-symbolic", "Borrar (Supr)", "doc.borrar"));
        let l = gtk::Box::builder().spacing(8).build();
        l.append(&gtk::Label::new(Some("Grosor")));
        p.grueso.set_width_request(140);
        l.append(&p.grueso);
        let c2 = gtk::ColorDialogButton::new(Some(gtk::ColorDialog::builder().with_alpha(false).build()));
        p.color.bind_property("rgba", &c2, "rgba").bidirectional().sync_create().build();
        l.append(&c2);
        let r = gtk::Box::builder().spacing(8).valign(gtk::Align::Center).build();
        let mut g: Option<gtk::ToggleButton> = None;
        for (n, c) in [("Amarillo", [255, 221, 87]), ("Verde", [140, 226, 138]), ("Azul", [140, 200, 255]), ("Rosa", [255, 160, 200]), ("Naranja", [255, 184, 108])] {
            let b = gtk::ToggleButton::builder().tooltip_text(n).css_classes(["color"]).valign(gtk::Align::Center).build();
            let css = gtk::CssProvider::new();
            css.load_from_string(&format!("button.color {{ background: rgb({},{},{}); }}", c[0], c[1], c[2]));
            #[allow(deprecated)]
            b.style_context().add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_USER);
            b.set_group(g.as_ref());
            g.get_or_insert(b.clone());
            let w = Rc::downgrade(self);
            b.connect_toggled(move |b| if let (true, Some(y)) = (b.is_active(), w.upgrade()) { y.lienzo.pluma(|d| d.marcador = c) });
            r.append(&b);
        }
        let ayuda = gtk::Label::builder().label("Doble clic en un texto para corregirlo. Arrastra textos e imágenes para moverlos.").css_classes(["dim-label"]).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
        for (n, w) in [("ayuda", ayuda.upcast_ref::<gtk::Widget>()), ("texto", t.upcast_ref()), ("imagen", i.upcast_ref()), ("marca", m.upcast_ref()), ("lapiz", l.upcast_ref()), ("resaltar", r.upcast_ref()), ("nada", gtk::Box::default().upcast_ref())] {
            self.props.add_named(w, Some(n));
        }
        fila.append(&gtk::ScrolledWindow::builder().child(&self.props).vscrollbar_policy(gtk::PolicyType::Never).hexpand(true).propagate_natural_width(true).build());
        fila.append(&boton("edit-undo-symbolic", "Deshacer (Ctrl+Z)", "doc.deshacer"));
        fila.append(&boton("edit-redo-symbolic", "Rehacer (Ctrl+Mayús+Z)", "doc.rehacer"));
        self.barra.set_child(Some(&fila));

        let w = Rc::downgrade(self);
        let aplicar = Rc::new(move |que: u8| if let Some(y) = w.upgrade() { y.aplicar_props(que) });
        let f = aplicar.clone();
        p.tam.connect_value_changed(move |_| f(0));
        let f = aplicar.clone();
        p.color.connect_rgba_notify(move |_| f(1));
        let f = aplicar.clone();
        p.familia.connect_selected_notify(move |_| f(2));
        let f = aplicar.clone();
        p.negrita.connect_toggled(move |_| f(2));
        let f = aplicar.clone();
        p.cursiva.connect_toggled(move |_| f(2));
        p.grueso.connect_value_changed(move |_| aplicar(3));
    }

    fn mostrar_props(&self) {
        let e = self.lienzo.elegido();
        let p = &self.prop;
        p.callado.set(true);
        let hoja = match (self.lienzo.herramienta(), &e) {
            (Herramienta::Texto, _) => {
                if p.familia.selected() == 0 {
                    p.familia.set_selected(1);
                }
                if p.tam.value() <= 4.0 {
                    p.tam.set_value(12.0);
                }
                "texto"
            }
            (Herramienta::Lapiz, _) => "lapiz",
            (Herramienta::Resaltar, _) => "resaltar",
            (Herramienta::Mover, Some((_, e))) => match e.tipo {
                Tipo::Renglon => {
                    p.tam.set_value((e.tam as f64 * 10.0).round() / 10.0);
                    p.color.set_rgba(&gdk::RGBA::new(e.color[0] as f32 / 255.0, e.color[1] as f32 / 255.0, e.color[2] as f32 / 255.0, 1.0));
                    p.familia.set_selected(0);
                    p.negrita.set_active(false);
                    p.cursiva.set_active(false);
                    "texto"
                }
                Tipo::Imagen | Tipo::Grafico => "imagen",
                _ => "marca",
            },
            (Herramienta::Mover, None) => "ayuda",
            _ => "nada",
        };
        p.encajar.set_visible(hoja == "texto" && e.is_some());
        self.props.set_visible_child_name(hoja);
        for a in ["cambiar-imagen", "sacar-imagen"] {
            if let Some(a) = self.acciones.lookup_action(a).and_downcast::<gio::SimpleAction>() {
                a.set_enabled(e.as_ref().is_some_and(|e| e.1.tipo == Tipo::Imagen));
            }
        }
        p.callado.set(false);
        if hoja == "texto" {
            self.aplicar_props(9); // lo que se ve en la barra es lo que se va a escribir
        }
    }

    fn aplicar_props(&self, que: u8) {
        let p = &self.prop;
        let c = p.color.rgba();
        let color = [c.red(), c.green(), c.blue()].map(|x| (x * 255.0).round() as u8);
        let estilo = Estilo {
            familia: match p.familia.selected() { 2 => Familia::Serif, 3 => Familia::Mono, _ => Familia::Sans },
            negrita: p.negrita.is_active(), cursiva: p.cursiva.is_active(),
        };
        if p.callado.get() {
            return;
        }
        let tam = p.tam.value() as f32;
        self.lienzo.pluma(|d| {
            d.tam = tam;
            d.color = color;
            d.estilo = estilo;
            d.grueso = p.grueso.value() as f32;
        });
        let Some((i, e)) = self.lienzo.elegido().filter(|e| e.1.tipo == Tipo::Renglon && e.1.editable) else { return };
        let mut k = Cambio { encajar: p.encajar.is_active() && que == 2, ..Default::default() };
        match que {
            0 => k.tam = Some(tam),
            1 => k.color = Some(color),
            2 => {
                // Negrita o cursiva sin elegir letra: se usa la familia que más se parezca.
                let mut s = estilo;
                if p.familia.selected() == 0 {
                    let n = e.fuente.to_lowercase();
                    s.familia = if n.contains("mono") || n.contains("courier") { Familia::Mono } else if n.contains("sans") || n.contains("arial") || n.contains("helv") || n.contains("calibri") { Familia::Sans } else { Familia::Serif };
                    if !s.negrita && !s.cursiva {
                        return;
                    }
                }
                k.estilo = Some(s);
            }
            _ => return,
        }
        self.lienzo.cambiar_renglon(i, e, k);
    }

    // ── Opciones sobre el texto elegido ───────────────────────────────────────

    fn armar_texto(self: &Rc<Self>) {
        let c = gtk::Box::builder().spacing(2).build();
        for (i, a, n) in [("edit-copy-symbolic", "Copiar (Ctrl+C)", "doc.copiar"), ("folio-resaltar-symbolic", "Resaltar", "doc.resaltar"), ("format-text-underline-symbolic", "Subrayar", "doc.subrayar"), ("format-text-strikethrough-symbolic", "Tachar", "doc.tachar")] {
            c.append(&boton(i, a, n));
        }
        self.acciones_texto.set_child(Some(&c));
    }
    fn mostrar_acciones_texto(&self) {
        match (self.lienzo.herramienta(), self.lienzo.zona_elegida()) {
            (Herramienta::Leer, Some(r)) if !self.lienzo.texto_elegido().trim().is_empty() => {
                self.acciones_texto.set_pointing_to(Some(&r));
                self.acciones_texto.popup();
            }
            _ => self.acciones_texto.popdown(),
        }
    }

    // ── Panel lateral ─────────────────────────────────────────────────────────

    fn armar_lado(self: &Rc<Self>) {
        let f = gtk::SignalListItemFactory::new();
        f.connect_setup(|_, it| {
            let it = it.downcast_ref::<gtk::ListItem>().unwrap();
            let c = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(5).halign(gtk::Align::Center).build();
            c.append(&gtk::Picture::builder().css_classes(["miniatura"]).can_shrink(true).overflow(gtk::Overflow::Hidden).build());
            c.append(&gtk::Label::builder().css_classes(["num"]).build());
            it.set_child(Some(&c));
        });
        let w = Rc::downgrade(self);
        f.connect_bind(move |_, it| {
            let it = it.downcast_ref::<gtk::ListItem>().unwrap();
            let (Some(y), Some(c)) = (w.upgrade(), it.child()) else { return };
            let i = *it.item().and_downcast::<glib::BoxedAnyObject>().unwrap().borrow::<usize>();
            let pic = c.first_child().and_downcast::<gtk::Picture>().unwrap();
            c.last_child().and_downcast::<gtk::Label>().unwrap().set_text(&(i + 1).to_string());
            miniatura(&y, &pic, i, 130.0);
        });
        self.lista_minis.set_factory(Some(&f));
        let s = gtk::SingleSelection::new(Some(self.minis.clone()));
        let w = Rc::downgrade(self);
        s.connect_selected_notify(move |s| if let Some(y) = w.upgrade()
            && !y.prop.callado.get() && s.selected() != gtk::INVALID_LIST_POSITION { y.lienzo.ir_a(s.selected() as usize) });
        self.lista_minis.set_model(Some(&s));

        let pila = adw::ViewStack::new();
        pila.add_titled_with_icon(&gtk::ScrolledWindow::builder().child(&self.lista_minis).vexpand(true).build(), Some("minis"), "Páginas", "view-grid-symbolic");
        let indice = gtk::ListBox::builder().css_classes(["navigation-sidebar"]).build();
        indice.set_placeholder(Some(&gtk::Label::builder().label("Este documento no trae índice").wrap(true).css_classes(["dim-label"]).margin_top(24).margin_start(12).margin_end(12).build()));
        pila.add_titled_with_icon(&gtk::ScrolledWindow::builder().child(&indice).vexpand(true).build(), Some("indice"), "Índice", "view-list-symbolic");
        let caja = gtk::Box::new(gtk::Orientation::Vertical, 0);
        caja.append(&adw::ViewSwitcher::builder().stack(&pila).policy(adw::ViewSwitcherPolicy::Wide).margin_top(6).margin_start(6).margin_end(6).build());
        caja.append(&pila);
        self.lado.set_sidebar(Some(&caja));

        let (w, id) = (Rc::downgrade(self), self.id);
        glib::spawn_future_local(async move {
            let Ok(v) = despacio(move |ds| Ok(doc(ds, id)?.indice())).await else { return };
            for e in &v {
                let l = gtk::Label::builder().label(&e.titulo).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).tooltip_text(&e.titulo).margin_start(e.nivel as i32 * 14).build();
                indice.append(&l);
            }
            let v2 = v.clone();
            indice.connect_row_activated(move |_, r| if let (Some(y), Some(p)) = (w.upgrade(), v2[r.index() as usize].pagina) { y.lienzo.ir_a(p) });
            if !v.is_empty() {
                pila.set_visible_child_name("indice");
            }
        });
    }

    // ── Buscar ────────────────────────────────────────────────────────────────

    pub fn buscar_desde_fuera(&self, s: &str) {
        self.buscador.set_search_mode(true);
        if let Some(e) = self.buscador.child().and_then(|c| c.first_child()).and_downcast::<gtk::SearchEntry>() {
            e.set_text(s);
        }
    }

    fn buscar(self: &Rc<Self>, frase: String) {
        let turno = self.busqueda.get() + 1;
        self.busqueda.set(turno);
        if frase.trim().is_empty() {
            self.cuenta.set_text("");
            return self.lienzo.poner_hallazgos(vec![], None);
        }
        let (yo, id, n, desde) = (self.clone(), self.id, self.lienzo.paginas(), self.lienzo.pagina());
        glib::spawn_future_local(async move {
            let mut todo = vec![];
            let mut actual = None;
            // Por tandas: se ven resultados enseguida y lo que se está leyendo sigue fluido.
            for a in (0..n).step_by(20) {
                let f = frase.clone();
                let r = despacio(move |ds| {
                    let d = doc(ds, id)?;
                    Ok((a..(a + 20).min(n)).flat_map(|i| d.buscar(&f, i).unwrap_or_default()).collect::<Vec<_>>())
                }).await;
                if yo.busqueda.get() != turno {
                    return;
                }
                todo.extend(r.unwrap_or_default().into_iter().map(|h| (h.pagina, h.zonas)));
                if actual.is_none() && let Some(k) = todo.iter().position(|h: &(usize, _)| h.0 >= desde) {
                    actual = Some(k);
                    yo.lienzo.poner_hallazgos(todo.clone(), actual);
                }
                yo.cuenta.set_text(&format!("{}…", todo.len()));
            }
            if actual.is_none() && !todo.is_empty() {
                actual = Some(0);
                yo.lienzo.poner_hallazgos(todo.clone(), actual);
            } else {
                // Sin volver a mover la vista
                yo.lienzo.poner_hallazgos(todo.clone(), None);
                if actual.is_some() {
                    yo.lienzo.fijar_hallazgo(actual);
                }
            }
            yo.cuenta.set_text(&match actual { Some(k) => format!("{} de {}", k + 1, todo.len()), None => "Sin resultados".into() });
        });
    }
    fn saltar(&self, p: isize) {
        if let Some((k, n)) = self.lienzo.mover_hallazgo(p) {
            self.cuenta.set_text(&format!("{} de {n}", k + 1));
        }
    }

    // ── Acciones ──────────────────────────────────────────────────────────────

    fn armar_acciones(self: &Rc<Self>) {
        macro_rules! accion { ($n:literal, |$y:ident| $b:expr) => {{
            let a = gio::SimpleAction::new($n, None);
            let w = Rc::downgrade(self);
            a.connect_activate(move |_, _| if let Some($y) = w.upgrade() { $y.acciones_texto.popdown(); $b; });
            self.acciones.add_action(&a);
        }}; }
        macro_rules! tarea { ($n:literal, |$y:ident| $b:expr) => {
            accion!($n, |y| glib::spawn_future_local(async move {
                let $y = y.clone();
                let r: Result<()> = $b.await;
                if let Err(e) = r { y.ventana().avisar(&e.to_string()) }
            }))
        }; }
        accion!("acercar", |y| y.lienzo.poner_zoom(y.lienzo.zoom() * 1.15, None));
        accion!("alejar", |y| y.lienzo.poner_zoom(y.lienzo.zoom() / 1.15, None));
        accion!("cien", |y| y.lienzo.poner_zoom(CIEN, None));
        accion!("ajustar", |y| y.lienzo.ajustar(if y.lienzo.ajuste() == Ajuste::Ancho { Ajuste::Pagina } else { Ajuste::Ancho }));
        accion!("tono", |y| y.poner_tono(match y.lienzo.tono() { Tono::Papel => Tono::Sepia, Tono::Sepia => Tono::Noche, Tono::Noche => Tono::Papel }));
        accion!("panel", |y| y.lado.set_show_sidebar(!y.lado.shows_sidebar()));
        accion!("buscar", |y| {
            if y.modos[2].is_active() { y.a_leer() }
            y.buscador.set_search_mode(true);
            if let Some(c) = y.buscador.child().and_then(|c| c.first_child()) { c.grab_focus(); }
        });
        accion!("siguiente", |y| y.saltar(1));
        accion!("copiar", |y| { let s = y.lienzo.texto_elegido(); if !s.is_empty() { y.lienzo.clipboard().set_text(&s); y.lienzo.limpiar_seleccion(); y.ventana().avisar("Texto copiado") } });
        accion!("resaltar", |y| y.lienzo.marcar(Tipo::Resaltado));
        accion!("subrayar", |y| y.lienzo.marcar(Tipo::Subrayado));
        accion!("tachar", |y| y.lienzo.marcar(Tipo::Tachado));
        accion!("borrar", |y| if y.modos[2].is_active() { y.rejilla.borrar(&y) } else { y.lienzo.borrar_elegido() });
        accion!("deshacer", |y| { y.lienzo.terminar_texto(false); y.lienzo.editar(|d| d.deshacer().map(|_| ())) });
        accion!("rehacer", |y| y.lienzo.editar(|d| d.rehacer().map(|_| ())));
        accion!("carpeta", |y| { let (v, r) = (y.ventana(), y.ruta.borrow().clone()); glib::spawn_future_local(async move { let _ = gtk::FileLauncher::new(Some(&gio::File::for_path(r))).open_containing_folder_future(Some(&v.win)).await; }) });
        accion!("ocr", |y| dialogos::ocr(&y));
        accion!("convertir", |y| dialogos::convertir(&y));
        accion!("firmar", |y| firmas::abrir(&y));
        tarea!("guardar", |y| async { y.guardar(false).await.map(|_| ()) });
        tarea!("guardar-como", |y| async { y.guardar(true).await.map(|_| ()) });
        tarea!("copiar-todo", |y| async {
            let id = y.id;
            let s = pedir(move |ds| { let d = doc(ds, id)?; Ok(motor::convertir::a_txt(&motor::convertir::bloques_de_pdf(d, &(0..d.paginas()).collect::<Vec<_>>(), false)?)) }).await?;
            anyhow::ensure!(!s.trim().is_empty(), "No hay texto: parece escaneado. Usa Reconocer texto (OCR)");
            y.lienzo.clipboard().set_text(&s);
            y.ventana().avisar(&format!("Copiado: {} palabras", s.split_whitespace().count()));
            Ok(())
        });
        tarea!("aplanar", |y| async {
            if dialogos::confirmar(&y.ventana().win, "¿Aplanar este PDF?", "Las marcas, notas dibujadas y campos del formulario pasan a ser parte fija de la página y nadie los podrá cambiar. Puedes deshacerlo mientras no cierres el documento.", "Aplanar", false).await {
                y.lienzo.editar_ya(|d| d.aplanar()).await?;
                y.ventana().avisar("PDF aplanado. Falta guardarlo");
            }
            Ok(())
        });
        tarea!("imprimir", |y| async {
            let id = y.id;
            let b = pedir(move |ds| Ok(doc(ds, id)?.bytes())).await?;
            let d = gtk::PrintDialog::builder().title("Imprimir").build();
            let v = y.ventana();
            let Ok(s) = d.setup_future(Some(&v.win)).await else { return Ok(()) };
            let t = motor::convertir::temporal()?;
            let r = t.0.join("imprimir.pdf");
            std::fs::write(&r, &**b)?;
            d.print_file_future(Some(&v.win), Some(&s), &gio::File::for_path(&r)).await.map_err(|e| anyhow::anyhow!("No se pudo imprimir: {e}"))?;
            Ok(())
        });
        tarea!("imagen", |y| async {
            if let Some(r) = dialogos::elegir_imagen(&y.ventana().win).await { y.poner_imagen(std::fs::read(r)?, 220.0)? }
            Ok(())
        });
        tarea!("cambiar-imagen", |y| async {
            if let (Some((i, e)), Some(r)) = (y.lienzo.elegido(), dialogos::elegir_imagen(&y.ventana().win).await) {
                let b = std::fs::read(r)?;
                y.lienzo.editar_y_elegir(i, e.tipo, e.zona, move |d| d.cambiar_imagen(i, &e, &b));
            }
            Ok(())
        });
        tarea!("sacar-imagen", |y| async {
            let Some((i, e)) = y.lienzo.elegido() else { return Ok(()) };
            let id = y.id;
            let b = pedir(move |ds| doc(ds, id)?.sacar_imagen(i, &e)?.png()).await?;
            let lugar = y.ruta.borrow().with_file_name("imagen.png");
            if let Some(r) = dialogos::guardar_en(&y.ventana().win, &lugar).await {
                motor::escribir_seguro(&r, &b)?;
                y.ventana().avisar("Imagen guardada");
            }
            Ok(())
        });
        accion!("girar-imagen", |y| if let Some((i, e)) = y.lienzo.elegido() { let (t, z) = (e.tipo, e.zona); y.lienzo.editar_y_elegir(i, t, z, move |d| d.girar_elemento(i, &e)) });
        let a = gio::SimpleAction::new_stateful("dobles", None, &false.to_variant());
        let w = Rc::downgrade(self);
        a.connect_activate(move |a, _| if let Some(y) = w.upgrade() {
            let si = !a.state().and_then(|s| s.get::<bool>()).unwrap_or(false);
            a.set_state(&si.to_variant());
            y.lienzo.poner_dobles(si);
        });
        self.acciones.add_action(&a);
    }

    pub fn poner_tono(&self, t: Tono) {
        self.lienzo.poner_tono(t);
        for c in ["sepia", "noche"] {
            self.raiz.remove_css_class(c);
        }
        match t { Tono::Sepia => self.raiz.add_css_class("sepia"), Tono::Noche => self.raiz.add_css_class("noche"), _ => {} }
    }

    /// Coloca una imagen en el centro de lo que se ve, lista para moverla.
    pub fn poner_imagen(self: &Rc<Self>, datos: Vec<u8>, ancho: f32) -> Result<()> {
        let (w, h) = motor::editar::medidas(&datos)?;
        let (i, x, y) = self.lienzo.centro();
        let (pw, ph) = self.lienzo.tamano(i);
        let an = ancho.min(pw * 0.8).min(ph * 0.6 * w / h);
        let al = an * h / w;
        let z = motor::pdf::Rect::new((x - an / 2.0).clamp(0.0, pw - an), (y - al / 2.0).clamp(0.0, (ph - al).max(0.0)), an, al);
        self.a_editar();
        if let Some(b) = self.herramienta_activa(0) {
            b.set_active(true);
        }
        self.lienzo.editar_y_elegir(i, Tipo::Imagen, z, move |d| d.agregar_imagen(i, &datos, z));
        Ok(())
    }

    /// Devuelve falso si la persona canceló.
    pub async fn guardar(self: &Rc<Self>, como: bool) -> Result<bool> {
        self.lienzo.terminar_texto(true);
        let v = self.ventana();
        let mut r = self.ruta.borrow().clone();
        if como || self.prestado && motor::biblioteca::extension(&r) != "pdf" {
            let n = r.with_extension("pdf");
            let Some(x) = dialogos::guardar_en(&v.win, &n).await else { return Ok(false) };
            r = x;
        }
        let (id, r2) = (self.id, r.clone());
        pedir(move |ds| doc(ds, id)?.guardar(&r2)).await?;
        self.ruta.replace(r.clone());
        self.lienzo.guardado();
        self.guardar.set_visible(false);
        self.nombre.set_subtitle(&r.file_name().unwrap_or_default().to_string_lossy());
        v.actualizar_titulos();
        v.avisar("Guardado");
        v.indexar_uno(&r);
        Ok(true)
    }

    pub fn recordar(&self) {
        let (p, y) = self.lienzo.lugar();
        let n = self.lienzo.paginas().max(1);
        let v = self.ventana();
        let avance = if self.lienzo.pagina() + 1 >= n { 1.0 } else { p as f64 / n as f64 };
        let _ = v.biblio.guardar_lugar(&self.ruta.borrow(), &format!("{p} {y}"), avance);
    }
    pub fn volver_al_lugar(&self, s: &str) {
        let mut i = s.split(' ');
        if let (Some(Ok(p)), Some(Ok(y))) = (i.next().map(str::parse), i.next().map(str::parse::<f32>)) {
            self.lienzo.ir_a_punto(p, y);
        }
    }
}

/// Dibuja la miniatura de una página cuando el motor esté libre.
pub fn miniatura(y: &Rc<DocVista>, pic: &gtk::Picture, i: usize, lado: f32) {
    let (w, h) = y.lienzo.tamano(i);
    let k = lado / w.max(h * 0.75);
    pic.set_size_request((w * k) as i32, (h * k) as i32);
    pic.set_paintable(gdk::Paintable::NONE);
    let marca = format!("{i}");
    pic.set_widget_name(&marca);
    let (pic, id, e) = (pic.downgrade(), y.id, k * y.lienzo.scale_factor() as f32);
    glib::spawn_future_local(async move {
        // Al desplazarse rápido, la fila ya puede estar mostrando otra página.
        glib::timeout_future(std::time::Duration::from_millis(30)).await;
        if pic.upgrade().is_none_or(|p| p.widget_name() != marca) {
            return;
        }
        if let Ok(m) = despacio(move |ds| doc(ds, id)?.dibujar(i, e, Tono::Papel)).await
            && let Some(p) = pic.upgrade().filter(|p| p.widget_name() == marca)
        {
            p.set_paintable(Some(&textura(m)));
        }
    });
}
