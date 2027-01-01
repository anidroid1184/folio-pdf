//! El lienzo: muestra las páginas en continuo y recibe todo lo que se hace sobre ellas.

use crate::obrero::{self, doc, pedir};
use adw::prelude::*;
use anyhow::Result;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk, pango};
use motor::editar::{Cambio, Campo, Elemento, Estilo, Tipo, TipoCampo};
use motor::pdf::{Documento, Enlace, Letra, Mapa, Rect, Tono, zonas};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Píxeles por punto al 100 %.
pub const CIEN: f64 = 96.0 / 72.0;
const MARGEN: f64 = 28.0;
const ENTRE: f64 = 18.0;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Herramienta {
    #[default]
    Leer,
    Mover,
    Texto,
    Resaltar,
    Subrayar,
    Tachar,
    Lapiz,
    Nota,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Ajuste {
    #[default]
    Ancho,
    Pagina,
    Libre,
}

#[derive(Clone, Debug)]
pub enum Evento {
    Pagina(usize),
    Zoom,
    Elegido,
    TextoElegido,
    Cambio,
    Aviso(String),
    Web(String),
    Nota { pagina: usize, x: f32, y: f32, elemento: Option<Elemento> },
}

/// Lo que la ventana necesita saber después de cada cambio.
#[derive(Clone, Copy, Debug, Default)]
pub struct Estado {
    pub cambiado: bool,
    pub deshacer: bool,
    pub rehacer: bool,
}

struct Textura {
    t: gdk::Texture,
    escala: f32,
    version: u64,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Agarre {
    Nada,
    Texto,
    Mover,
    /// Esquina fija al estirar: (derecha, abajo)
    Estirar(bool, bool),
    Lapiz,
    Mano,
}

enum Escribiendo {
    Renglon(usize, Elemento),
    Nuevo(usize, f32, f32),
    Campo(usize, Campo),
}

#[derive(Default)]
pub struct Datos {
    id: u64,
    tamanos: Vec<(f32, f32)>,
    cajas: Vec<(f64, f64, f64, f64)>,
    alto: f64,
    zoom: f64,
    ajuste: Ajuste,
    dobles: bool,
    tono: Tono,
    version: u64,
    /// Cuenta los cambios de contenido, para descartar respuestas viejas.
    contenido: u64,
    texturas: HashMap<usize, Textura>,
    pidiendo: HashSet<usize>,
    letras: HashMap<usize, Rc<Vec<Letra>>>,
    elementos: HashMap<usize, Rc<Vec<Elemento>>>,
    campos: HashMap<usize, Rc<Vec<Campo>>>,
    hallazgos: Vec<(usize, Vec<Rect>)>,
    hallazgo: Option<usize>,
    seleccion: Option<((usize, usize), (usize, usize))>,
    elegido: Option<(usize, Elemento)>,
    sobre: Option<(usize, Rect)>,
    fantasma: Option<Rect>,
    trazo: Option<(usize, Vec<(f32, f32)>)>,
    escribiendo: Option<Escribiendo>,
    herramienta: Herramienta,
    pub color: [u8; 3],
    pub marcador: [u8; 3],
    pub tam: f32,
    pub estilo: Estilo,
    pub grueso: f32,
    pagina: usize,
    estado: Estado,
}

mod imp {
    use super::*;

    pub struct Lienzo {
        pub d: RefCell<Datos>,
        pub entrada: gtk::Entry,
        pub oyente: RefCell<Option<Rc<dyn Fn(Evento)>>>,
        pub agarre: Cell<super::Agarre>,
        pub inicio: Cell<(f64, f64)>,
        pub visibles: Arc<(AtomicUsize, AtomicUsize)>,
        pub ancla: Cell<Option<(usize, f64, f64, f64, f64)>>,
        pub ancho_vista: Cell<f64>,
    }
    impl Default for Lienzo {
        fn default() -> Self {
            Self {
                d: RefCell::new(Datos {
                    zoom: CIEN, color: [20, 24, 32], marcador: [255, 221, 87], tam: 12.0, grueso: 2.0, ..Default::default()
                }),
                entrada: gtk::Entry::builder().visible(false).has_frame(false).css_classes(["escribir"]).build(),
                oyente: Default::default(),
                agarre: Cell::new(super::Agarre::Nada),
                inicio: Default::default(),
                visibles: Default::default(),
                ancla: Default::default(),
                ancho_vista: Default::default(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Lienzo {
        const NAME: &'static str = "FolioLienzo";
        type Type = super::Lienzo;
        type ParentType = gtk::Widget;
        fn class_init(k: &mut Self::Class) {
            k.set_css_name("lienzo");
        }
    }
    impl ObjectImpl for Lienzo {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().preparar();
        }
        fn dispose(&self) {
            self.entrada.unparent();
        }
    }
    impl WidgetImpl for Lienzo {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::ConstantSize
        }
        fn measure(&self, o: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let d = self.d.borrow();
            let n = if o == gtk::Orientation::Vertical { d.alto } else {
                d.cajas.iter().map(|c| c.2).fold(0.0, f64::max) * if d.dobles { 2.0 } else { 1.0 } + if d.ajuste == Ajuste::Ancho { 0.0 } else { 2.0 * MARGEN }
            };
            // Al ajustar al ancho no se exige un mínimo, para que la ventana se pueda encoger.
            let n = if o == gtk::Orientation::Horizontal && d.ajuste != Ajuste::Libre { 200 } else { n.ceil() as i32 };
            (n, n, -1, -1)
        }
        fn size_allocate(&self, w: i32, _h: i32, _b: i32) {
            self.obj().acomodar(w as f64);
            self.obj().poner_entrada();
            if let Some((p, fx, fy, vx, vy)) = self.ancla.take() {
                let yo = self.obj().clone();
                glib::idle_add_local_full(glib::Priority::HIGH, move || {
                    yo.cumplir_ancla(p, fx, fy, vx, vy);
                    glib::ControlFlow::Break
                });
            }
        }
        fn snapshot(&self, s: &gtk::Snapshot) {
            self.obj().pintar(s);
            self.obj().snapshot_child(&self.entrada, s);
        }
    }
}

glib::wrapper! {
    pub struct Lienzo(ObjectSubclass<imp::Lienzo>) @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

fn rgba(c: [u8; 3], a: f32) -> gdk::RGBA {
    gdk::RGBA::new(c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, a)
}
fn grect(x: f64, y: f64, w: f64, h: f64) -> graphene::Rect {
    graphene::Rect::new(x as f32, y as f32, w as f32, h as f32)
}
pub fn textura(m: Mapa) -> gdk::Texture {
    let b = glib::Bytes::from_owned(m.rgba);
    gdk::MemoryTexture::new(m.ancho as i32, m.alto as i32, gdk::MemoryFormat::R8g8b8a8, &b, m.ancho * 4).upcast()
}

impl Lienzo {
    pub fn nuevo(id: u64) -> Self {
        let l: Self = glib::Object::new();
        l.imp().d.borrow_mut().id = id;
        l
    }
    pub fn id(&self) -> u64 {
        self.imp().d.borrow().id
    }
    pub fn al_ocurrir(&self, f: impl Fn(Evento) + 'static) {
        self.imp().oyente.replace(Some(Rc::new(f)));
    }
    fn avisar(&self, e: Evento) {
        let f = self.imp().oyente.borrow().clone();
        if let Some(f) = f {
            f(e);
        }
    }

    fn preparar(&self) {
        self.set_focusable(true);
        self.set_hexpand(true);
        self.set_vexpand(true);
        let ent = &self.imp().entrada;
        ent.set_parent(self);
        ent.connect_activate(glib::clone!(#[weak(rename_to = l)] self, move |_| l.terminar_texto(true)));
        let k = gtk::EventControllerKey::new();
        k.connect_key_pressed(glib::clone!(#[weak(rename_to = l)] self, #[upgrade_or] glib::Propagation::Proceed, move |_, t, _, _| {
            if t == gdk::Key::Escape {
                l.terminar_texto(false);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }));
        k.set_propagation_phase(gtk::PropagationPhase::Capture);
        ent.add_controller(k);

        let clic = gtk::GestureClick::new();
        clic.connect_pressed(glib::clone!(#[weak(rename_to = l)] self, move |_, n, x, y| {
            // En la siguiente vuelta, cuando el gesto de arrastre ya procesó este mismo clic.
            glib::idle_add_local_full(glib::Priority::HIGH, move || {
                match n {
                    2 => l.doble_clic(x, y),
                    3 => l.elegir_renglon(x, y),
                    _ => {}
                }
                glib::ControlFlow::Break
            });
        }));
        self.add_controller(clic);

        let g = gtk::GestureDrag::new();
        g.connect_drag_begin(glib::clone!(#[weak(rename_to = l)] self, move |_, x, y| l.bajar(x, y)));
        g.connect_drag_update(glib::clone!(#[weak(rename_to = l)] self, move |g, dx, dy| {
            let libre = g.current_event_state().contains(gdk::ModifierType::SHIFT_MASK);
            l.arrastrar(dx, dy, libre)
        }));
        g.connect_drag_end(glib::clone!(#[weak(rename_to = l)] self, move |_, dx, dy| l.soltar(dx, dy)));
        self.add_controller(g);

        let m = gtk::EventControllerMotion::new();
        m.connect_motion(glib::clone!(#[weak(rename_to = l)] self, move |_, x, y| l.pasar(x, y)));
        m.connect_leave(glib::clone!(#[weak(rename_to = l)] self, move |_| {
            l.imp().d.borrow_mut().sobre = None;
            l.queue_draw();
        }));
        self.add_controller(m);

        let r = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        r.connect_scroll(glib::clone!(#[weak(rename_to = l)] self, #[upgrade_or] glib::Propagation::Proceed, move |r, _, dy| {
            if !r.current_event_state().contains(gdk::ModifierType::CONTROL_MASK) {
                return glib::Propagation::Proceed;
            }
            let z = l.zoom() * 1.12f64.powf(-dy);
            l.poner_zoom(z, l.puntero());
            glib::Propagation::Stop
        }));
        self.add_controller(r);

        let p = gtk::GestureZoom::new();
        let base = Rc::new(Cell::new(1.0));
        p.connect_begin(glib::clone!(#[weak(rename_to = l)] self, #[strong] base, move |_, _| base.set(l.zoom())));
        p.connect_scale_changed(glib::clone!(#[weak(rename_to = l)] self, move |g, k| {
            let c = g.bounding_box_center();
            l.poner_zoom(base.get() * k, c);
        }));
        self.add_controller(p);

        self.connect_scale_factor_notify(|l| l.queue_draw());
        // Al desplazarse, GTK reusa lo ya pintado; aquí solo se pinta lo visible, así que hay que avisarle.
        let ya = Cell::new(false);
        self.connect_realize(move |l| if let (false, Some(v)) = (ya.replace(true), l.barra(gtk::Orientation::Vertical)) {
            v.connect_value_changed(glib::clone!(#[weak] l, move |_| l.queue_draw()));
            v.connect_page_size_notify(glib::clone!(#[weak] l, move |_| {
                if l.ajuste() == Ajuste::Pagina { l.acomodar(l.imp().ancho_vista.get()) }
                l.queue_draw()
            }));
        });
    }

    fn puntero(&self) -> Option<(f64, f64)> {
        let v = self.native()?;
        let p = self.display().default_seat()?.pointer()?;
        let (x, y, _) = v.surface()?.device_position(&p)?;
        let (ox, oy) = v.surface_transform();
        let q = v.upcast_ref::<gtk::Widget>().compute_point(self, &graphene::Point::new((x - ox) as f32, (y - oy) as f32))?;
        Some((q.x() as f64, q.y() as f64))
    }

    fn barra(&self, o: gtk::Orientation) -> Option<gtk::Adjustment> {
        let v = self.parent()?.downcast::<gtk::Viewport>().ok()?;
        if o == gtk::Orientation::Vertical { v.vadjustment() } else { v.hadjustment() }
    }

    // ── Disposición y zoom ────────────────────────────────────────────────────

    /// Carga los tamaños de página. Se llama al abrir y después de cada cambio.
    pub fn poner_paginas(&self, t: Vec<(f32, f32)>) {
        {
            let mut d = self.imp().d.borrow_mut();
            d.tamanos = t;
            d.version += 1;
            d.contenido += 1;
            d.letras.clear();
            d.elementos.clear();
            d.campos.clear();
            d.seleccion = None;
            d.hallazgos.clear();
            d.hallazgo = None;
            let n = d.tamanos.len();
            d.texturas.retain(|k, _| *k < n);
        }
        self.acomodar(self.imp().ancho_vista.get());
        self.queue_resize();
    }

    fn acomodar(&self, ancho: f64) {
        self.imp().ancho_vista.set(ancho);
        let alto_vista = self.barra(gtk::Orientation::Vertical).map_or(700.0, |a| a.page_size());
        let mut d = self.imp().d.borrow_mut();
        if d.tamanos.is_empty() || ancho < 10.0 {
            return;
        }
        let n = if d.dobles { 2.0 } else { 1.0 };
        let (mw, mh) = d.tamanos.iter().fold((0f32, 0f32), |m, t| (m.0.max(t.0), m.1.max(t.1)));
        let por_ancho = (ancho - 2.0 * MARGEN - (n - 1.0) * 4.0) / (n * mw as f64);
        let previo = d.zoom;
        match d.ajuste {
            // Nunca más de 125 %: en un monitor ancho, renglones gigantes cansan.
            Ajuste::Ancho => d.zoom = por_ancho.clamp(0.1, CIEN * 1.25),
            Ajuste::Pagina => d.zoom = por_ancho.min((alto_vista - 2.0 * MARGEN) / mh as f64).max(0.1),
            Ajuste::Libre => {}
        }
        let z = d.zoom;
        let mut y = MARGEN;
        let mut cajas = vec![];
        let t = d.tamanos.clone();
        let mut i = 0;
        while i < t.len() {
            // Como en un libro, la portada va sola.
            let par = d.dobles && i > 0 && i + 1 < t.len();
            let fila = &t[i..if par { i + 2 } else { i + 1 }];
            let w: f64 = fila.iter().map(|t| t.0 as f64 * z).sum::<f64>() + if par { 4.0 } else { 0.0 };
            let h = fila.iter().map(|t| t.1 as f64 * z).fold(0.0, f64::max);
            let mut x = ((ancho - w) / 2.0).max(MARGEN.min((ancho - w).abs() / 2.0)).round();
            for p in fila {
                cajas.push((x, y.round(), p.0 as f64 * z, p.1 as f64 * z));
                x += p.0 as f64 * z + 4.0;
            }
            y += h + ENTRE;
            i += fila.len();
        }
        d.alto = y + 50.0;
        d.cajas = cajas;
        let cambio = (previo - z).abs() > 1e-4;
        drop(d);
        if cambio {
            let yo = self.clone();
            glib::idle_add_local_once(move || {
                yo.queue_resize();
                yo.avisar(Evento::Zoom);
            });
        }
    }

    pub fn zoom(&self) -> f64 {
        self.imp().d.borrow().zoom
    }
    pub fn ajuste(&self) -> Ajuste {
        self.imp().d.borrow().ajuste
    }

    /// Cambia el zoom dejando quieto el punto indicado (o el centro de la vista).
    pub fn poner_zoom(&self, z: f64, punto: Option<(f64, f64)>) {
        self.anclar(punto);
        {
            let mut d = self.imp().d.borrow_mut();
            d.zoom = z.clamp(0.15, 8.0);
            d.ajuste = Ajuste::Libre;
        }
        self.acomodar(self.imp().ancho_vista.get());
        self.queue_resize();
        self.avisar(Evento::Zoom);
    }
    pub fn ajustar(&self, a: Ajuste) {
        self.anclar(None);
        self.imp().d.borrow_mut().ajuste = a;
        self.acomodar(self.imp().ancho_vista.get());
        self.queue_resize();
        self.avisar(Evento::Zoom);
    }
    pub fn poner_dobles(&self, si: bool) {
        let p = self.pagina();
        self.imp().d.borrow_mut().dobles = si;
        self.acomodar(self.imp().ancho_vista.get());
        self.queue_resize();
        self.ir_a(p);
    }
    pub fn poner_tono(&self, t: Tono) {
        {
            let mut d = self.imp().d.borrow_mut();
            d.tono = t;
            d.version += 1;
        }
        self.queue_draw();
    }
    pub fn tono(&self) -> Tono {
        self.imp().d.borrow().tono
    }

    fn anclar(&self, punto: Option<(f64, f64)>) {
        let (Some(v), Some(h)) = (self.barra(gtk::Orientation::Vertical), self.barra(gtk::Orientation::Horizontal)) else { return };
        let (x, y) = punto.unwrap_or((h.value() + h.page_size() / 2.0, v.value() + v.page_size() / 2.0));
        let d = self.imp().d.borrow();
        let Some((i, c)) = d.cajas.iter().enumerate().min_by_key(|(_, c)| ((c.1 + c.3 / 2.0 - y).abs() - c.3 / 2.0).max(0.0) as i64) else { return };
        self.imp().ancla.set(Some((i, (x - c.0) / c.2, (y - c.1) / c.3, x - h.value(), y - v.value())));
    }
    fn cumplir_ancla(&self, p: usize, fx: f64, fy: f64, vx: f64, vy: f64) {
        let Some(c) = self.imp().d.borrow().cajas.get(p).copied() else { return };
        if let (Some(v), Some(h)) = (self.barra(gtk::Orientation::Vertical), self.barra(gtk::Orientation::Horizontal)) {
            h.set_value(c.0 + fx * c.2 - vx);
            v.set_value(c.1 + fy * c.3 - vy);
        }
    }

    pub fn ir_a(&self, p: usize) {
        self.ir_a_punto(p, 0.0);
    }
    /// Deja la altura `y` (en puntos) de la página cerca del borde de arriba.
    pub fn ir_a_punto(&self, p: usize, y: f32) {
        let yo = self.clone();
        // Después de acomodar: al abrir, la barra todavía no conoce el alto total.
        glib::idle_add_local_full(glib::Priority::LOW, move || {
            let (c, z) = {
                let d = yo.imp().d.borrow();
                (d.cajas.get(p).copied(), d.zoom)
            };
            if let (Some(c), Some(v)) = (c, yo.barra(gtk::Orientation::Vertical)) {
                v.set_value(c.1 + y as f64 * z - 14.0);
            }
            glib::ControlFlow::Break
        });
    }
    pub fn pagina(&self) -> usize {
        self.imp().d.borrow().pagina
    }
    pub fn paginas(&self) -> usize {
        self.imp().d.borrow().tamanos.len()
    }
    /// Página y altura exacta, para seguir leyendo en el mismo renglón.
    pub fn lugar(&self) -> (usize, f32) {
        let Some(v) = self.barra(gtk::Orientation::Vertical) else { return (0, 0.0) };
        let d = self.imp().d.borrow();
        let y = v.value() + 14.0;
        let i = d.cajas.iter().rposition(|c| c.1 <= y + 1.0).unwrap_or(0);
        d.cajas.get(i).map_or((0, 0.0), |c| (i, ((y - c.1) / d.zoom).max(0.0) as f32))
    }

    // ── Pintar ────────────────────────────────────────────────────────────────

    fn pintar(&self, s: &gtk::Snapshot) {
        let (y0, y1) = self.barra(gtk::Orientation::Vertical).map_or((0.0, 2000.0), |a| (a.value(), a.value() + a.page_size()));
        let mut d = self.imp().d.borrow_mut();
        let vis: Vec<usize> = d.cajas.iter().enumerate().filter(|(_, c)| c.1 + c.3 > y0 && c.1 < y1).map(|c| c.0).collect();
        let Some((&a, &b)) = vis.first().zip(vis.last()) else { return };
        self.imp().visibles.0.store(a, Ordering::Relaxed);
        self.imp().visibles.1.store(b, Ordering::Relaxed);
        let medio = (y0 + y1) / 2.0;
        let actual = vis.iter().copied().min_by_key(|i| { let c = d.cajas[*i]; ((c.1 + c.3 / 2.0 - medio).abs() - c.3 / 2.0).max(-1.0) as i64 }).unwrap_or(a);
        let cambio = std::mem::replace(&mut d.pagina, actual) != actual;

        let z = d.zoom;
        let papel = match d.tono { Tono::Papel => rgba([255; 3], 1.0), Tono::Sepia => rgba([246, 236, 214], 1.0), Tono::Noche => rgba([30; 3], 1.0) };
        let escala = (z * self.scale_factor() as f64) as f32;
        for &i in &vis {
            let (x, y, w, h) = d.cajas[i];
            let r = grect(x, y, w, h);
            let rr = gsk::RoundedRect::from_rect(r, 2.0);
            s.append_outset_shadow(&rr, &rgba([0; 3], 0.13), 0.0, 3.0, 0.0, 14.0);
            s.append_outset_shadow(&rr, &rgba([0; 3], 0.12), 0.0, 0.0, 0.5, 1.0);
            s.append_color(&papel, &r);
            if let Some(t) = d.texturas.get(&i) {
                s.append_scaled_texture(&t.t, gsk::ScalingFilter::Linear, &r);
            }
            s.save();
            s.translate(&graphene::Point::new(x as f32, y as f32));
            s.scale(z as f32, z as f32);
            self.pintar_encima(s, &d, i);
            s.restore();
        }
        // Lo visible y una página más a cada lado, para que al bajar ya esté lista.
        let n = d.tamanos.len();
        let quiero: Vec<usize> = vis.iter().copied().chain([b + 1, a.wrapping_sub(1)]).filter(|i| *i < n).collect();
        let version = d.version;
        let faltan: Vec<usize> = quiero.iter().copied().filter(|i| {
            !d.pidiendo.contains(i) && d.texturas.get(i).is_none_or(|t| t.version != version || (t.escala - escala).abs() > 0.01)
        }).collect();
        d.texturas.retain(|k, _| *k + 4 >= a && *k <= b + 4);
        d.pidiendo.extend(&faltan);
        let (id, tono) = (d.id, d.tono);
        drop(d);
        for i in faltan {
            let (yo, v) = (self.clone(), self.imp().visibles.clone());
            glib::spawn_future_local(async move {
                let r = pedir(move |ds| {
                    // Si ya se pasó de largo, no se gasta tiempo en esta página.
                    if i + 2 < v.0.load(Ordering::Relaxed) || i > v.1.load(Ordering::Relaxed) + 2 {
                        return Ok(None);
                    }
                    doc(ds, id)?.dibujar(i, escala, tono).map(Some)
                }).await;
                let mut d = yo.imp().d.borrow_mut();
                d.pidiendo.remove(&i);
                match r {
                    Ok(Some(m)) => {
                        d.texturas.insert(i, Textura { t: textura(m), escala, version });
                        drop(d);
                        yo.queue_draw();
                    }
                    Ok(None) => {}
                    // Página dañada: queda en blanco y no se vuelve a pedir en bucle.
                    Err(_) => {
                        let m = Mapa { ancho: 1, alto: 1, rgba: vec![255; 4] };
                        d.texturas.insert(i, Textura { t: textura(m), escala, version });
                    }
                }
            });
        }
        if cambio {
            let yo = self.clone();
            glib::idle_add_local_once(move || yo.avisar(Evento::Pagina(yo.pagina())));
        }
        self.pedir_datos(&vis);
    }

    fn pintar_encima(&self, s: &gtk::Snapshot, d: &Datos, i: usize) {
        let z = d.zoom as f32;
        let noche = d.tono == Tono::Noche;
        let caja = |r: &Rect| graphene::Rect::new(r.x, r.y, r.w, r.h);
        for (k, h) in d.hallazgos.iter().enumerate().filter(|h| h.1.0 == i) {
            let c = if Some(k) == d.hallazgo { rgba([255, 130, 20], 0.5) } else { rgba([255, 214, 50], if noche { 0.3 } else { 0.42 }) };
            for r in &h.1 {
                s.append_color(&c, &caja(r));
            }
        }
        if let (Some((a, b)), Some(l)) = (d.seleccion, d.letras.get(&i))
            && let Some((x, y)) = tramo(a, b, i, l.len())
        {
            for r in zonas(&l[x..=y]) {
                s.append_color(&rgba([53, 132, 228], 0.32), &caja(&r));
            }
        }
        if let Some(c) = d.campos.get(&i).filter(|_| d.herramienta == Herramienta::Leer) {
            for c in c.iter().filter(|c| !c.solo_lectura) {
                s.append_color(&rgba([53, 132, 228], 0.13), &caja(&c.zona));
            }
        }
        if let Some(v) = d.elementos.get(&i) {
            for e in v.iter().filter(|e| e.tipo == Tipo::Nota) {
                let r = gsk::RoundedRect::from_rect(graphene::Rect::new(e.zona.x, e.zona.y, 20.0, 20.0), 5.0);
                s.push_rounded_clip(&r);
                s.append_color(&rgba([255, 205, 70], 1.0), r.bounds());
                s.pop();
                s.append_border(&r, &[0.8; 4], &[rgba([190, 140, 20], 0.9); 4]);
                for k in 0..3 {
                    s.append_color(&rgba([120, 85, 0], 0.8), &graphene::Rect::new(e.zona.x + 5.0, e.zona.y + 6.0 + 3.5 * k as f32, if k == 2 { 6.0 } else { 10.0 }, 1.3));
                }
            }
        }
        let azul = rgba([53, 132, 228], 1.0);
        let borde = |r: &Rect, c: &gdk::RGBA, g: f32| {
            let rr = gsk::RoundedRect::from_rect(caja(r), 1.0);
            s.append_border(&rr, &[g / z; 4], &[*c; 4]);
        };
        if let Some((p, r)) = &d.sobre
            && *p == i
        {
            borde(&r.crecer(2.0 / z), &rgba([53, 132, 228], 0.55), 1.2);
        }
        if let Some((p, e)) = &d.elegido
            && *p == i
            && d.escribiendo.is_none()
        {
            let r = d.fantasma.unwrap_or(e.zona);
            if d.fantasma.is_some() {
                s.append_color(&rgba([53, 132, 228], 0.12), &caja(&r));
            }
            borde(&r, &azul, 1.6);
            if !e.tipo.es_marca() && e.editable {
                for (x, y) in [(r.x, r.y), (r.derecha(), r.y), (r.x, r.abajo()), (r.derecha(), r.abajo())] {
                    let q = 5.0 / z;
                    let c = gsk::RoundedRect::from_rect(graphene::Rect::new(x - q, y - q, 2.0 * q, 2.0 * q), q);
                    s.push_rounded_clip(&c);
                    s.append_color(&rgba([255; 3], 1.0), c.bounds());
                    s.pop();
                    s.append_border(&c, &[1.6 / z; 4], &[azul; 4]);
                }
            }
        }
        if let Some((p, t)) = &d.trazo
            && *p == i
            && t.len() > 1
        {
            let b = gsk::PathBuilder::new();
            b.move_to(t[0].0, t[0].1);
            for q in &t[1..] {
                b.line_to(q.0, q.1);
            }
            let st = gsk::Stroke::new(d.grueso);
            st.set_line_cap(gsk::LineCap::Round);
            st.set_line_join(gsk::LineJoin::Round);
            s.append_stroke(&b.to_path(), &st, &rgba(d.color, 1.0));
        }
    }

    /// Pide las letras, elementos y campos de lo visible la primera vez que hace falta.
    fn pedir_datos(&self, vis: &[usize]) {
        let (id, contenido) = { let d = self.imp().d.borrow(); (d.id, d.contenido) };
        for &i in vis {
            {
                let mut d = self.imp().d.borrow_mut();
                if d.letras.contains_key(&i) {
                    continue;
                }
                d.letras.insert(i, Rc::new(vec![]));
            }
            let yo = self.clone();
            glib::spawn_future_local(async move {
                let Ok((l, e, c)) = pedir(move |ds| {
                    let d = doc(ds, id)?;
                    Ok((d.letras(i)?, d.elementos(i)?, d.campos(i).unwrap_or_default()))
                }).await else { return };
                let mut d = yo.imp().d.borrow_mut();
                if d.contenido != contenido {
                    return;
                }
                d.letras.insert(i, Rc::new(l));
                d.elementos.insert(i, Rc::new(e));
                d.campos.insert(i, Rc::new(c));
                drop(d);
                yo.queue_draw();
            });
        }
    }

    // ── Del ratón a la página ─────────────────────────────────────────────────

    fn en(&self, x: f64, y: f64) -> Option<(usize, f32, f32)> {
        let d = self.imp().d.borrow();
        let i = d.cajas.iter().position(|c| x >= c.0 && x <= c.0 + c.2 && y >= c.1 && y <= c.1 + c.3)?;
        let c = d.cajas[i];
        Some((i, ((x - c.0) / d.zoom) as f32, ((y - c.1) / d.zoom) as f32))
    }
    /// Como `en`, pero fuera de la página usa el borde más cercano.
    fn cerca(&self, x: f64, y: f64, fija: Option<usize>) -> Option<(usize, f32, f32)> {
        let d = self.imp().d.borrow();
        let i = fija.or_else(|| (0..d.cajas.len()).min_by_key(|i| { let c = d.cajas[*i]; (((c.1 + c.3 / 2.0 - y).abs() - c.3 / 2.0).max(0.0) * 1000.0 + ((c.0 + c.2 / 2.0 - x).abs() - c.2 / 2.0).max(0.0)) as i64 }))?;
        let c = d.cajas.get(i)?;
        Some((i, ((x - c.0) / d.zoom).clamp(0.0, c.2 / d.zoom) as f32, ((y - c.1) / d.zoom).clamp(0.0, c.3 / d.zoom) as f32))
    }

    fn letra_en(&self, i: usize, x: f32, y: f32) -> Option<usize> {
        let d = self.imp().d.borrow();
        let l = d.letras.get(&i)?;
        l.iter().enumerate().filter(|(_, l)| l.r.w > 0.0).min_by(|a, b| {
            let f = |r: &Rect| {
                let dx = (r.x - x).max(x - r.derecha()).max(0.0);
                let dy = (r.y - y).max(y - r.abajo()).max(0.0);
                dx + dy * 6.0
            };
            f(&a.1.r).total_cmp(&f(&b.1.r))
        }).map(|l| l.0)
    }

    fn elemento_en(&self, i: usize, x: f32, y: f32) -> Option<Elemento> {
        let d = self.imp().d.borrow();
        let v = d.elementos.get(&i)?;
        let peso = |e: &Elemento| match e.tipo {
            t if t.es_marca() && t != Tipo::Resaltado => 0,
            Tipo::Renglon => 1,
            Tipo::Resaltado => 2,
            _ => 3,
        };
        v.iter().filter(|e| {
            let z = if e.tipo == Tipo::Nota { Rect::new(e.zona.x, e.zona.y, 20.0, 20.0) } else { e.zona };
            z.crecer(1.5).contiene(x, y)
        }).min_by(|a, b| peso(a).cmp(&peso(b)).then((a.zona.w * a.zona.h).total_cmp(&(b.zona.w * b.zona.h)))).cloned()
    }

    fn esquina(&self, i: usize, x: f32, y: f32) -> Option<(bool, bool)> {
        let d = self.imp().d.borrow();
        let (p, e) = d.elegido.as_ref()?;
        if *p != i || e.tipo.es_marca() || !e.editable {
            return None;
        }
        let q = 9.0 / d.zoom as f32;
        let r = e.zona;
        [(false, false), (true, false), (false, true), (true, true)].into_iter().find(|(der, aba)| {
            let (ex, ey) = (if *der { r.derecha() } else { r.x }, if *aba { r.abajo() } else { r.y });
            (ex - x).abs() < q && (ey - y).abs() < q
        })
    }

    fn pasar(&self, x: f64, y: f64) {
        let h = self.herramienta();
        let p = self.en(x, y);
        let mut cursor = "default";
        let mut sobre = None;
        if let Some((i, px, py)) = p {
            match h {
                Herramienta::Mover => {
                    if let Some((a, b)) = self.esquina(i, px, py) {
                        cursor = if a == b { "nwse-resize" } else { "nesw-resize" };
                    } else if let Some(e) = self.elemento_en(i, px, py) {
                        cursor = if e.tipo == Tipo::Renglon { "text" } else { "move" };
                        sobre = Some((i, e.zona));
                    }
                }
                Herramienta::Lapiz | Herramienta::Nota => cursor = "crosshair",
                Herramienta::Texto => cursor = "text",
                _ => {
                    let d = self.imp().d.borrow();
                    let campo = h == Herramienta::Leer && d.campos.get(&i).is_some_and(|c| c.iter().any(|c| c.zona.contiene(px, py)));
                    let nota = h == Herramienta::Leer && d.elementos.get(&i).is_some_and(|v| v.iter().any(|e| e.tipo == Tipo::Nota && e.zona.contiene(px, py)));
                    let letra = d.letras.get(&i).is_some_and(|l| l.iter().any(|l| l.r.crecer(2.0).contiene(px, py)));
                    cursor = if campo || nota { "pointer" } else if letra { "text" } else { "default" };
                }
            }
        }
        self.set_cursor_from_name(Some(cursor));
        let mut d = self.imp().d.borrow_mut();
        if d.sobre != sobre {
            d.sobre = sobre;
            drop(d);
            self.queue_draw();
        }
    }

    fn bajar(&self, x: f64, y: f64) {
        self.terminar_texto(true);
        self.grab_focus();
        self.imp().inicio.set((x, y));
        let agarre = (|| {
            let Some((i, px, py)) = self.en(x, y) else { return Agarre::Mano };
            match self.herramienta() {
                Herramienta::Mover => {
                    if let Some((a, b)) = self.esquina(i, px, py) {
                        return Agarre::Estirar(!a, !b);
                    }
                    let e = self.elemento_en(i, px, py);
                    let hay = e.as_ref().is_some_and(|e| e.editable && (!e.tipo.es_marca() || e.tipo == Tipo::Nota));
                    self.elegir(e.map(|e| (i, e)));
                    if hay { Agarre::Mover } else { Agarre::Nada }
                }
                Herramienta::Lapiz => {
                    self.imp().d.borrow_mut().trazo = Some((i, vec![(px, py)]));
                    Agarre::Lapiz
                }
                Herramienta::Texto | Herramienta::Nota => Agarre::Nada,
                _ => {
                    let l = self.letra_en(i, px, py);
                    self.imp().d.borrow_mut().seleccion = l.map(|l| ((i, l), (i, l)));
                    Agarre::Texto
                }
            }
        })();
        self.imp().agarre.set(agarre);
        self.queue_draw();
    }

    fn arrastrar(&self, dx: f64, dy: f64, libre: bool) {
        let (x0, y0) = self.imp().inicio.get();
        let (x, y) = (x0 + dx, y0 + dy);
        let quieto = dx.hypot(dy) < 4.0;
        match self.imp().agarre.get() {
            Agarre::Texto => {
                let Some((i, px, py)) = self.cerca(x, y, None) else { return };
                if let Some(l) = self.letra_en(i, px, py)
                    && let Some(s) = &mut self.imp().d.borrow_mut().seleccion
                {
                    s.1 = (i, l);
                }
            }
            Agarre::Mano => {
                if let Some(v) = self.barra(gtk::Orientation::Vertical) {
                    // El punto de inicio se mueve con el contenido, así que basta el residuo.
                    v.set_value(v.value() - dy);
                }
                return;
            }
            Agarre::Mover if !quieto => {
                let mut d = self.imp().d.borrow_mut();
                let z = d.zoom;
                let Some((_, e)) = &d.elegido else { return };
                let r = e.zona;
                d.fantasma = Some(Rect::new(r.x + (dx / z) as f32, r.y + (dy / z) as f32, r.w, r.h));
            }
            Agarre::Estirar(fija_der, fija_aba) => {
                let mut d = self.imp().d.borrow_mut();
                let (z, Some((_, e))) = (d.zoom as f32, &d.elegido) else { return };
                let r = e.zona;
                let (dx, dy) = (dx as f32 / z * if fija_der { -1.0 } else { 1.0 }, dy as f32 / z * if fija_aba { -1.0 } else { 1.0 });
                let (mut w, mut h) = ((r.w + dx).max(6.0), (r.h + dy).max(6.0));
                // Conserva la proporción; con Mayús se deforma a gusto.
                if !libre || e.tipo == Tipo::Renglon {
                    let k = (w / r.w).max(h / r.h);
                    (w, h) = (r.w * k, r.h * k);
                }
                d.fantasma = Some(Rect::new(if fija_der { r.derecha() - w } else { r.x }, if fija_aba { r.abajo() - h } else { r.y }, w, h));
            }
            Agarre::Lapiz => {
                let p = self.imp().d.borrow().trazo.as_ref().map(|t| t.0);
                if let Some((_, px, py)) = self.cerca(x, y, p)
                    && let Some((_, t)) = &mut self.imp().d.borrow_mut().trazo
                {
                    t.push((px, py));
                }
            }
            _ => {}
        }
        self.queue_draw();
    }

    fn soltar(&self, dx: f64, dy: f64) {
        let (x, y) = self.imp().inicio.get();
        let quieto = dx.hypot(dy) < 4.0;
        let agarre = self.imp().agarre.replace(Agarre::Nada);
        match agarre {
            Agarre::Mover | Agarre::Estirar(..) => {
                let (f, e) = {
                    let mut d = self.imp().d.borrow_mut();
                    (d.fantasma.take(), d.elegido.clone())
                };
                if let (Some(f), Some((i, e))) = (f, e) {
                    self.editar_y_elegir(i, e.tipo, f, move |d| d.colocar(i, &e, f));
                }
            }
            Agarre::Lapiz => {
                let (t, c, g) = { let mut d = self.imp().d.borrow_mut(); (d.trazo.take(), d.color, d.grueso) };
                if let Some((i, t)) = t.filter(|t| t.1.len() > 2) {
                    let t = suavizar(&t);
                    self.editar(move |d| d.dibujar_trazos(i, &[t], c, g));
                }
            }
            Agarre::Texto => {
                let h = self.herramienta();
                if quieto {
                    self.imp().d.borrow_mut().seleccion = None;
                    if h == Herramienta::Leer {
                        self.tocar(x, y);
                    }
                } else if h != Herramienta::Leer {
                    self.marcar(match h { Herramienta::Subrayar => Tipo::Subrayado, Herramienta::Tachar => Tipo::Tachado, _ => Tipo::Resaltado });
                }
                self.avisar(Evento::TextoElegido);
            }
            Agarre::Nada if quieto => {
                if let Some((i, px, py)) = self.en(x, y) {
                    match self.herramienta() {
                        Herramienta::Texto => self.escribir_nuevo(i, px, py),
                        Herramienta::Nota => self.avisar(Evento::Nota { pagina: i, x: px, y: py, elemento: None }),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        self.queue_draw();
    }

    /// Un clic mientras se lee: notas, campos de formulario y enlaces.
    fn tocar(&self, x: f64, y: f64) {
        let Some((i, px, py)) = self.en(x, y) else { return };
        if let Some(e) = self.elemento_en(i, px, py).filter(|e| e.tipo == Tipo::Nota) {
            return self.avisar(Evento::Nota { pagina: i, x: e.zona.x, y: e.zona.y, elemento: Some(e) });
        }
        let c = self.imp().d.borrow().campos.get(&i).and_then(|c| c.iter().find(|c| c.zona.contiene(px, py)).cloned());
        if let Some(c) = c {
            return self.tocar_campo(i, c);
        }
        let (yo, id) = (self.clone(), self.id());
        glib::spawn_future_local(async move {
            match pedir(move |ds| Ok(doc(ds, id)?.enlace(i, px, py))).await {
                Ok(Some(Enlace::Pagina(p))) => yo.ir_a(p),
                Ok(Some(Enlace::Web(u))) => yo.avisar(Evento::Web(u)),
                _ => {}
            }
        });
    }

    fn tocar_campo(&self, i: usize, c: Campo) {
        if c.solo_lectura {
            return self.avisar(Evento::Aviso("Ese campo es de solo lectura".into()));
        }
        match c.tipo {
            TipoCampo::Texto => {
                let t = c.valor.clone();
                self.abrir_entrada(Escribiendo::Campo(i, c), &t);
            }
            TipoCampo::Lista => {
                let l = gtk::ListBox::new();
                l.add_css_class("navigation-sidebar");
                for o in &c.opciones {
                    l.append(&gtk::Label::builder().label(o).xalign(0.0).build());
                }
                let p = gtk::Popover::builder().child(&l).build();
                p.set_parent(self);
                let d = self.imp().d.borrow();
                let (b, z) = (d.cajas[i], d.zoom);
                p.set_pointing_to(Some(&gdk::Rectangle::new((b.0 + c.zona.x as f64 * z) as i32, (b.1 + c.zona.y as f64 * z) as i32, (c.zona.w as f64 * z) as i32, (c.zona.h as f64 * z) as i32)));
                drop(d);
                p.connect_closed(|p| { let p = p.clone(); glib::idle_add_local_once(move || p.unparent()); });
                l.connect_row_activated(glib::clone!(#[weak(rename_to = yo)] self, #[weak] p, move |_, r| {
                    p.popdown();
                    let c = c.clone();
                    if let Some(v) = c.opciones.get(r.index() as usize).cloned() {
                        yo.editar(move |d| d.llenar(i, &c, &v));
                    }
                }));
                p.popup();
            }
            _ => self.editar(move |d| d.llenar(i, &c, "")),
        }
    }

    fn doble_clic(&self, x: f64, y: f64) {
        let Some((i, px, py)) = self.en(x, y) else { return };
        match self.herramienta() {
            Herramienta::Mover => match self.elemento_en(i, px, py) {
                Some(e) if e.tipo == Tipo::Renglon => self.editar_renglon(i, e),
                Some(e) if e.tipo == Tipo::Nota => self.avisar(Evento::Nota { pagina: i, x: e.zona.x, y: e.zona.y, elemento: Some(e) }),
                _ => {}
            },
            Herramienta::Leer => {
                let Some(k) = self.letra_en(i, px, py) else { return };
                let mut d = self.imp().d.borrow_mut();
                let l = d.letras[&i].clone();
                if !l[k].r.crecer(3.0).contiene(px, py) {
                    return;
                }
                let corta = |j: usize| !l[j].c.is_alphanumeric();
                let a = (0..k).rev().take_while(|j| !corta(*j)).last().unwrap_or(k);
                let b = (k..l.len()).take_while(|j| !corta(*j)).last().unwrap_or(k);
                d.seleccion = Some(((i, a), (i, b)));
                drop(d);
                // El clic que sigue no debe borrar la palabra recién elegida.
                self.imp().agarre.set(Agarre::Nada);
                self.queue_draw();
                self.avisar(Evento::TextoElegido);
            }
            _ => {}
        }
    }
    fn elegir_renglon(&self, x: f64, y: f64) {
        let (Herramienta::Leer, Some((i, px, py))) = (self.herramienta(), self.en(x, y)) else { return };
        let Some(k) = self.letra_en(i, px, py) else { return };
        {
            let mut d = self.imp().d.borrow_mut();
            let l = d.letras[&i].clone();
            let salto = |j: usize| matches!(l[j].c, '\n' | '\r');
            let a = (0..=k).rev().take_while(|j| !salto(*j)).last().unwrap_or(k);
            let b = (k..l.len()).take_while(|j| !salto(*j)).last().unwrap_or(k);
            d.seleccion = Some(((i, a), (i, b)));
        }
        self.imp().agarre.set(Agarre::Nada);
        self.queue_draw();
        self.avisar(Evento::TextoElegido);
    }

    // ── Escribir sobre la página ──────────────────────────────────────────────

    pub fn editar_renglon(&self, i: usize, e: Elemento) {
        if !e.editable {
            return self.avisar(Evento::Aviso("Ese texto está dentro de un gráfico agrupado y no se puede editar".into()));
        }
        let t = e.texto.clone();
        self.abrir_entrada(Escribiendo::Renglon(i, e), &t);
    }
    fn escribir_nuevo(&self, i: usize, x: f32, y: f32) {
        self.abrir_entrada(Escribiendo::Nuevo(i, x, y), "");
    }

    fn abrir_entrada(&self, q: Escribiendo, texto: &str) {
        let e = &self.imp().entrada;
        let (tam, estilo) = {
            let d = self.imp().d.borrow();
            match &q {
                Escribiendo::Renglon(_, e) => (e.tam, None),
                Escribiendo::Nuevo(..) => (d.tam, Some(d.estilo)),
                Escribiendo::Campo(_, c) => ((c.zona.h * 0.62).min(14.0), None),
            }
        };
        let a = pango::AttrList::new();
        a.insert(pango::AttrSize::new_size_absolute((tam as f64 * self.zoom() * pango::SCALE as f64) as i32));
        let serif = matches!(&q, Escribiendo::Renglon(_, e) if { let n = e.fuente.to_lowercase(); ["serif", "times", "rom", "garamond", "cmr", "georgia"].iter().any(|x| n.contains(x)) && !n.contains("sans") });
        let fam = match estilo.map(|e| e.familia) {
            Some(motor::editar::Familia::Serif) => "Liberation Serif",
            Some(motor::editar::Familia::Mono) => "Liberation Mono",
            None if serif => "Liberation Serif",
            _ => "Liberation Sans",
        };
        a.insert(pango::AttrString::new_family(fam));
        let bold = matches!(&q, Escribiendo::Renglon(_, e) if { let n = e.fuente.to_lowercase(); n.contains("bold") || n.contains("medi") });
        if bold || estilo.is_some_and(|e| e.negrita) {
            a.insert(pango::AttrInt::new_weight(pango::Weight::Bold));
        }
        if estilo.is_some_and(|e| e.cursiva) {
            a.insert(pango::AttrInt::new_style(pango::Style::Italic));
        }
        e.set_attributes(&a);
        e.set_text(texto);
        self.imp().d.borrow_mut().escribiendo = Some(q);
        e.set_visible(true);
        self.queue_allocate();
        e.grab_focus();
        if !texto.is_empty() {
            e.set_position(-1);
        }
    }

    fn poner_entrada(&self) {
        let d = self.imp().d.borrow();
        let Some(q) = &d.escribiendo else { return };
        let (i, r) = match q {
            Escribiendo::Renglon(i, e) => (*i, e.zona.crecer(2.0)),
            Escribiendo::Nuevo(i, x, y) => (*i, Rect::new(*x - 2.0, *y - 2.0, 180.0, d.tam * 1.35)),
            Escribiendo::Campo(i, c) => (*i, c.zona),
        };
        let Some(c) = d.cajas.get(i) else { return };
        let z = d.zoom;
        let e = &self.imp().entrada;
        let (mw, mh) = (e.measure(gtk::Orientation::Horizontal, -1).0, e.measure(gtk::Orientation::Vertical, -1).0);
        let (w, h) = (((r.w as f64 * z) as i32 + 30).max(mw).max(140), ((r.h as f64 * z) as i32).max(mh));
        let (x, y) = (c.0 + r.x as f64 * z, c.1 + (r.y + r.h / 2.0) as f64 * z - h as f64 / 2.0);
        drop(d);
        e.allocate(w, h, -1, Some(gsk::Transform::new().translate(&graphene::Point::new(x as f32, y as f32))));
    }

    /// Cierra lo que se está escribiendo; con `aplicar` lo pasa al PDF.
    pub fn terminar_texto(&self, aplicar: bool) {
        let Some(q) = self.imp().d.borrow_mut().escribiendo.take() else { return };
        let e = &self.imp().entrada;
        let s = e.text().to_string();
        e.set_visible(false);
        self.grab_focus();
        self.queue_draw();
        if !aplicar {
            return;
        }
        match q {
            Escribiendo::Renglon(i, e) => {
                if s != e.texto {
                    self.cambiar_renglon(i, e, Cambio { texto: Some(s), ..Default::default() });
                }
            }
            Escribiendo::Campo(i, c) => {
                if s != c.valor {
                    self.editar(move |d| d.llenar(i, &c, &s));
                }
            }
            Escribiendo::Nuevo(i, x, y) => {
                if s.trim().is_empty() {
                    return;
                }
                let (tam, color, est) = { let d = self.imp().d.borrow(); (d.tam, d.color, d.estilo) };
                let z = Rect::new(x, y, tam * s.len() as f32 * 0.5, tam);
                self.editar_y_elegir(i, Tipo::Renglon, z, move |d| d.agregar_texto(i, x, y, &s, tam, color, est));
            }
        }
    }

    pub fn cambiar_renglon(&self, i: usize, e: Elemento, c: Cambio) {
        let yo = self.clone();
        let z = e.zona;
        let id = self.id();
        glib::spawn_future_local(async move {
            match yo.hacer(id, move |d| d.editar_renglon(i, &e, &c)).await {
                Ok(true) => yo.avisar(Evento::Aviso("La letra original no trae esos caracteres: se usó una parecida".into())),
                Ok(false) => {}
                Err(e) => yo.avisar(Evento::Aviso(e.to_string())),
            }
            yo.elegir_cerca(i, Tipo::Renglon, z).await;
        });
    }

    // ── Cambios ───────────────────────────────────────────────────────────────

    async fn hacer<T: Send + 'static>(&self, id: u64, f: impl FnOnce(&mut Documento) -> Result<T> + Send + 'static) -> Result<T> {
        let (r, t, e) = pedir(move |ds| {
            let d = doc(ds, id)?;
            let r = f(d);
            Ok((r, d.tamanos(), Estado { cambiado: d.cambiado(), deshacer: d.puede_deshacer(), rehacer: d.puede_rehacer() }))
        }).await?;
        {
            let mut d = self.imp().d.borrow_mut();
            d.estado = e;
            d.elegido = None;
            d.sobre = None;
        }
        self.poner_paginas(t);
        self.avisar(Evento::Cambio);
        self.avisar(Evento::Elegido);
        r
    }

    /// Aplica un cambio al documento y refresca la vista; los errores salen como aviso.
    pub fn editar(&self, f: impl FnOnce(&mut Documento) -> Result<()> + Send + 'static) {
        let (yo, id) = (self.clone(), self.id());
        glib::spawn_future_local(async move {
            if let Err(e) = yo.hacer(id, f).await {
                yo.avisar(Evento::Aviso(e.to_string()));
            }
        });
    }
    /// Igual, para quien necesita esperar el resultado.
    pub async fn editar_ya(&self, f: impl FnOnce(&mut Documento) -> Result<()> + Send + 'static) -> Result<()> {
        self.hacer(self.id(), f).await
    }

    pub fn editar_y_elegir(&self, i: usize, t: Tipo, z: Rect, f: impl FnOnce(&mut Documento) -> Result<()> + Send + 'static) {
        let (yo, id) = (self.clone(), self.id());
        glib::spawn_future_local(async move {
            match yo.hacer(id, f).await {
                Err(e) => yo.avisar(Evento::Aviso(e.to_string())),
                Ok(()) => yo.elegir_cerca(i, t, z).await,
            }
        });
    }

    /// Tras un cambio, vuelve a elegir el elemento que quedó en esa zona.
    async fn elegir_cerca(&self, i: usize, t: Tipo, z: Rect) {
        if self.herramienta() != Herramienta::Mover {
            return;
        }
        let id = self.id();
        let Ok(v) = pedir(move |ds| doc(ds, id)?.elementos(i)).await else { return };
        let d = |r: &Rect| (r.x - z.x).abs() + (r.y - z.y).abs();
        let e = v.into_iter().filter(|e| e.tipo == t).min_by(|a, b| d(&a.zona).total_cmp(&d(&b.zona)));
        self.elegir(e.filter(|e| d(&e.zona) < 60.0).map(|e| (i, e)));
    }

    pub fn estado(&self) -> Estado {
        self.imp().d.borrow().estado
    }
    pub fn guardado(&self) {
        self.imp().d.borrow_mut().estado.cambiado = false;
    }
    pub fn herramienta(&self) -> Herramienta {
        self.imp().d.borrow().herramienta
    }
    pub fn poner_herramienta(&self, h: Herramienta) {
        self.terminar_texto(true);
        {
            let mut d = self.imp().d.borrow_mut();
            d.herramienta = h;
            d.seleccion = None;
            d.sobre = None;
        }
        self.elegir(None);
        self.avisar(Evento::TextoElegido);
    }
    /// Color, tamaño y letra con que se escribe lo próximo.
    pub fn pluma(&self, f: impl FnOnce(&mut Datos)) {
        f(&mut self.imp().d.borrow_mut());
    }
    pub fn elegido(&self) -> Option<(usize, Elemento)> {
        self.imp().d.borrow().elegido.clone()
    }
    pub fn elegir(&self, e: Option<(usize, Elemento)>) {
        self.imp().d.borrow_mut().elegido = e;
        self.queue_draw();
        self.avisar(Evento::Elegido);
    }
    pub fn borrar_elegido(&self) {
        if let Some((i, e)) = self.elegido() {
            self.editar(move |d| d.borrar(i, &e));
        }
    }

    // ── Texto elegido y búsqueda ──────────────────────────────────────────────

    pub fn texto_elegido(&self) -> String {
        let d = self.imp().d.borrow();
        let Some((a, b)) = d.seleccion else { return String::new() };
        let mut s = String::new();
        for i in a.0.min(b.0)..=a.0.max(b.0) {
            if let Some(l) = d.letras.get(&i)
                && let Some((x, y)) = tramo(a, b, i, l.len())
            {
                s.extend(l[x..=y].iter().map(|l| l.c).filter(|c| *c != '\r' && *c != '\0'));
                if i < a.0.max(b.0) {
                    s.push('\n');
                }
            }
        }
        s
    }
    /// Zona del texto elegido en el lienzo, para mostrar las opciones encima.
    pub fn zona_elegida(&self) -> Option<gdk::Rectangle> {
        let d = self.imp().d.borrow();
        let (a, b) = d.seleccion?;
        let i = a.0.min(b.0);
        let l = d.letras.get(&i)?;
        let (x, y) = tramo(a, b, i, l.len())?;
        let r = zonas(&l[x..=y]).into_iter().next()?;
        let (c, z) = (d.cajas[i], d.zoom);
        Some(gdk::Rectangle::new((c.0 + r.x as f64 * z) as i32, (c.1 + r.y as f64 * z) as i32, (r.w as f64 * z) as i32, (r.h as f64 * z) as i32))
    }
    /// Marca el texto elegido con el color del marcador (o el de la pluma al subrayar).
    pub fn marcar(&self, t: Tipo) {
        let (v, color) = {
            let d = self.imp().d.borrow();
            let Some((a, b)) = d.seleccion else { return };
            let v: Vec<(usize, Vec<Rect>)> = (a.0.min(b.0)..=a.0.max(b.0)).filter_map(|i| {
                let l = d.letras.get(&i)?;
                let (x, y) = tramo(a, b, i, l.len())?;
                Some((i, zonas(&l[x..=y]))).filter(|z| !z.1.is_empty())
            }).collect();
            (v, if t == Tipo::Resaltado { d.marcador } else { [214, 50, 50] })
        };
        if v.is_empty() {
            return;
        }
        self.editar(move |d| {
            for (i, z) in &v {
                d.marcar(*i, t, z, color)?;
            }
            Ok(())
        });
    }
    pub fn limpiar_seleccion(&self) {
        self.imp().d.borrow_mut().seleccion = None;
        self.queue_draw();
        self.avisar(Evento::TextoElegido);
    }

    pub fn poner_hallazgos(&self, v: Vec<(usize, Vec<Rect>)>, actual: Option<usize>) {
        let ir = actual.and_then(|k| v.get(k)).map(|h| (h.0, h.1.first().map_or(0.0, |r| r.y)));
        {
            let mut d = self.imp().d.borrow_mut();
            d.hallazgos = v;
            d.hallazgo = actual;
        }
        self.queue_draw();
        if let Some((p, y)) = ir {
            self.ir_a_punto(p, (y - 120.0).max(0.0));
        }
    }
    /// Cambia cuál es el actual sin mover la vista.
    pub fn fijar_hallazgo(&self, k: Option<usize>) {
        self.imp().d.borrow_mut().hallazgo = k;
        self.queue_draw();
    }
    pub fn mover_hallazgo(&self, paso: isize) -> Option<(usize, usize)> {
        let (v, k) = {
            let d = self.imp().d.borrow();
            let n = d.hallazgos.len() as isize;
            if n == 0 {
                return None;
            }
            (d.hallazgos.clone(), (d.hallazgo.map_or(0, |k| k as isize + paso)).rem_euclid(n) as usize)
        };
        let n = v.len();
        self.poner_hallazgos(v, Some(k));
        Some((k, n))
    }

    pub fn zona_en_lienzo(&self, i: usize, x: f32, y: f32) -> gdk::Rectangle {
        let d = self.imp().d.borrow();
        let (c, z) = (d.cajas.get(i).copied().unwrap_or_default(), d.zoom);
        gdk::Rectangle::new((c.0 + x as f64 * z) as i32, (c.1 + y as f64 * z) as i32, (20.0 * z) as i32, (20.0 * z) as i32)
    }
    /// Página y punto en el centro de lo que se ve: ahí caen las imágenes y firmas nuevas.
    pub fn centro(&self) -> (usize, f32, f32) {
        let y = self.barra(gtk::Orientation::Vertical).map_or(0.0, |v| v.value() + v.page_size() / 2.0);
        self.cerca(self.imp().ancho_vista.get() / 2.0, y, None).unwrap_or((0, 100.0, 100.0))
    }
    pub fn tamano(&self, i: usize) -> (f32, f32) {
        self.imp().d.borrow().tamanos.get(i).copied().unwrap_or((612.0, 792.0))
    }
    pub fn cerrar(&self) {
        obrero::cerrar(self.id());
    }
}

/// Qué letras de la página `i` caen entre dos puntos de la selección.
fn tramo(a: (usize, usize), b: (usize, usize), i: usize, n: usize) -> Option<(usize, usize)> {
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    if n == 0 || i < a.0 || i > b.0 {
        return None;
    }
    let x = if i == a.0 { a.1 } else { 0 };
    let y = if i == b.0 { b.1.min(n - 1) } else { n - 1 };
    (x <= y).then_some((x, y))
}

/// Quita el temblor del ratón: promedia cada punto con sus vecinos.
fn suavizar(t: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let n = t.len();
    (0..n).map(|i| {
        if i == 0 || i == n - 1 {
            return t[i];
        }
        let v = &t[i.saturating_sub(2)..(i + 3).min(n)];
        let k = v.len() as f32;
        (v.iter().map(|p| p.0).sum::<f32>() / k, v.iter().map(|p| p.1).sum::<f32>() / k)
    }).collect()
}
