//! Modo Páginas: ordenar arrastrando, girar, borrar, insertar y separar.

use crate::dialogos;
use crate::doc_vista::{DocVista, miniatura};
use crate::obrero::{doc, pedir};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use motor::pdf::Documento;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

pub struct Paginas {
    pub raiz: gtk::Box,
    lista: gio::ListStore,
    sel: gtk::MultiSelection,
    cuantas: gtk::Label,
    con_sel: gtk::Box,
    vista: Rc<RefCell<Weak<DocVista>>>,
}

impl Paginas {
    pub fn nueva() -> Self {
        let lista = gio::ListStore::new::<glib::BoxedAnyObject>();
        let sel = gtk::MultiSelection::new(Some(lista.clone()));
        let raiz = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["estante"]).build();
        Self { raiz, lista, sel, cuantas: gtk::Label::builder().css_classes(["dim-label"]).xalign(0.0).hexpand(true).build(), con_sel: gtk::Box::builder().spacing(4).build(), vista: Default::default() }
    }

    pub fn conectar(&self, y: &Rc<DocVista>) {
        self.vista.replace(Rc::downgrade(y));
        let barra = gtk::Box::builder().spacing(6).css_classes(["herramientas", "toolbar"]).build();
        macro_rules! b { ($en:expr, $i:literal, $t:literal, $a:literal, |$y:ident| $x:expr) => {{
            let b = gtk::Button::builder().child(&adw::ButtonContent::builder().icon_name($i).label($t).build()).tooltip_text($a).css_classes(["flat"]).build();
            let w = Rc::downgrade(y);
            b.connect_clicked(move |_| if let Some($y) = w.upgrade() { $x; });
            $en.append(&b);
        }}; }
        b!(barra, "list-add-symbolic", "Insertar PDF", "Agrega las páginas de otro PDF", |y| y.rejilla.insertar(&y));
        b!(barra, "document-new-symbolic", "En blanco", "Agrega una página vacía", |y| { let n = y.rejilla.elegidas().last().map_or(y.lienzo.paginas(), |i| i + 1); y.lienzo.editar(move |d| d.pagina_en_blanco(n)) });
        barra.append(&gtk::Separator::builder().margin_start(4).margin_end(4).build());
        b!(self.con_sel, "object-rotate-left-symbolic", "", "Girar a la izquierda", |y| { let v = y.rejilla.elegidas(); y.rejilla.cambiar(&y, v.clone(), move |d| d.rotar_paginas(&v, -1)) });
        b!(self.con_sel, "object-rotate-right-symbolic", "", "Girar a la derecha", |y| { let v = y.rejilla.elegidas(); y.rejilla.cambiar(&y, v.clone(), move |d| d.rotar_paginas(&v, 1)) });
        b!(self.con_sel, "document-save-as-symbolic", "Extraer", "Guarda las páginas elegidas en un PDF aparte", |y| y.rejilla.extraer(&y));
        b!(self.con_sel, "user-trash-symbolic", "Borrar", "Quita las páginas elegidas", |y| y.rejilla.borrar(&y));
        barra.append(&self.con_sel);
        barra.append(&self.cuantas);
        barra.append(&crate::doc_vista::boton("edit-undo-symbolic", "Deshacer (Ctrl+Z)", "doc.deshacer"));
        barra.append(&crate::doc_vista::boton("edit-redo-symbolic", "Rehacer", "doc.rehacer"));

        let f = gtk::SignalListItemFactory::new();
        let w = self.vista.clone();
        f.connect_setup(move |_, it| {
            let it = it.downcast_ref::<gtk::ListItem>().unwrap();
            let c = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).valign(gtk::Align::End).build();
            c.append(&gtk::Picture::builder().css_classes(["miniatura"]).halign(gtk::Align::Center).can_shrink(true).overflow(gtk::Overflow::Hidden).build());
            c.append(&gtk::Label::builder().css_classes(["num"]).build());
            let arr = gtk::DragSource::builder().actions(gdk::DragAction::MOVE).build();
            let (i2, v) = (it.downgrade(), w.clone());
            arr.connect_prepare(move |g, _, _| {
                let i = indice(&i2.upgrade()?)?;
                let y = v.borrow().upgrade()?;
                // Arrastrar una página no elegida mueve solo esa.
                if !y.rejilla.elegidas().contains(&i) {
                    y.rejilla.sel.select_item(i as u32, true);
                }
                let p = g.widget()?.first_child().and_downcast::<gtk::Picture>()?;
                g.set_icon(p.paintable().as_ref(), 20, 20);
                Some(gdk::ContentProvider::for_value(&(i as u32).to_value()))
            });
            c.add_controller(arr);
            let sol = gtk::DropTarget::new(u32::static_type(), gdk::DragAction::MOVE);
            let (i2, v) = (it.downgrade(), w.clone());
            sol.connect_drop(move |g, _, x, _| {
                let (Some(it), Some(y)) = (i2.upgrade(), v.borrow().upgrade()) else { return false };
                let Some(i) = indice(&it) else { return false };
                let antes = x < g.widget().map_or(0.0, |w| w.width() as f64 / 2.0);
                let v = y.rejilla.elegidas();
                let destino = if antes { i } else { i + 1 };
                let ini = destino - v.iter().filter(|k| **k < destino).count();
                let nuevas = (ini..ini + v.len()).collect();
                y.rejilla.cambiar(&y, nuevas, move |d| d.mover_paginas(&v, destino));
                true
            });
            c.add_controller(sol);
            it.set_child(Some(&c));
        });
        let w = self.vista.clone();
        f.connect_bind(move |_, it| {
            let it = it.downcast_ref::<gtk::ListItem>().unwrap();
            let (Some(y), Some(i), Some(c)) = (w.borrow().upgrade(), indice(it), it.child()) else { return };
            miniatura(&y, &c.first_child().and_downcast().unwrap(), i, 150.0);
            c.last_child().and_downcast::<gtk::Label>().unwrap().set_text(&(i + 1).to_string());
        });
        let g = gtk::GridView::builder().model(&self.sel).factory(&f).max_columns(14).min_columns(2).enable_rubberband(false).css_classes(["cuadricula"]).build();
        let w = Rc::downgrade(y);
        g.connect_activate(move |_, i| if let Some(y) = w.upgrade() {
            y.a_leer();
            y.lienzo.ir_a(i as usize);
        });
        self.raiz.append(&barra);
        self.raiz.append(&gtk::ScrolledWindow::builder().child(&g).vexpand(true).build());
        let w = Rc::downgrade(y);
        self.sel.connect_selection_changed(move |_, _, _| if let Some(y) = w.upgrade() { y.rejilla.contar() });
    }

    fn contar(&self) {
        let n = self.elegidas().len();
        self.con_sel.set_sensitive(n > 0);
        self.cuantas.set_text(&match n {
            0 => "Elige páginas para girarlas, extraerlas o borrarlas. Arrástralas para cambiar el orden".into(),
            1 => "1 página elegida".into(),
            n => format!("{n} páginas elegidas"),
        });
    }

    fn elegidas(&self) -> Vec<usize> {
        let b = self.sel.selection();
        (0..b.size() as u32).map(|i| b.nth(i) as usize).collect()
    }

    pub fn refrescar(&self, y: &DocVista) {
        // Solo cuando se ve: en un libro de mil páginas no vale la pena hacerlo en cada cambio.
        if !self.raiz.is_mapped() && self.raiz.parent().and_downcast::<gtk::Stack>().and_then(|s| s.visible_child()).as_ref() != Some(self.raiz.upcast_ref()) {
            return;
        }
        let v: Vec<_> = (0..y.lienzo.paginas()).map(glib::BoxedAnyObject::new).collect();
        self.lista.splice(0, self.lista.n_items(), &v);
        self.contar();
    }

    fn cambiar(&self, y: &Rc<DocVista>, elegir: Vec<usize>, f: impl FnOnce(&mut Documento) -> anyhow::Result<()> + Send + 'static) {
        let y = y.clone();
        glib::spawn_future_local(async move {
            match y.lienzo.editar_ya(f).await {
                Ok(()) => elegir.iter().for_each(|i| { y.rejilla.sel.select_item(*i as u32, false); }),
                Err(e) => y.ventana().avisar(&e.to_string()),
            }
        });
    }

    pub fn borrar(&self, y: &Rc<DocVista>) {
        let v = self.elegidas();
        if !v.is_empty() {
            self.cambiar(y, vec![], move |d| d.borrar_paginas(&v));
        }
    }

    fn extraer(&self, y: &Rc<DocVista>) {
        let (v, y) = (self.elegidas(), y.clone());
        glib::spawn_future_local(async move {
            let id = y.id;
            let b = pedir(move |ds| Ok(doc(ds, id)?.extraer(&v)?.bytes())).await;
            let n = format!("{} (páginas).pdf", y.ruta.borrow().file_stem().unwrap_or_default().to_string_lossy());
            let n = y.ruta.borrow().with_file_name(n);
            dialogos::nuevo_pdf(&y.ventana(), b, &n).await;
        });
    }

    fn insertar(&self, y: &Rc<DocVista>) {
        let en = self.elegidas().last().map_or(y.lienzo.paginas(), |i| i + 1);
        let y = y.clone();
        glib::spawn_future_local(async move {
            let Some(l) = dialogos::elegir_documentos(&y.ventana().win).await else { return };
            if let Err(e) = y.lienzo.editar_ya(move |d| {
                let mut en = en;
                for r in l {
                    let o = Documento::abrir(&r, None)?;
                    d.insertar(&o, None, en)?;
                    en += o.paginas();
                }
                Ok(())
            }).await {
                y.ventana().avisar(&e.to_string());
            }
        });
    }
}

fn indice(it: &gtk::ListItem) -> Option<usize> {
    Some(*it.item().and_downcast::<glib::BoxedAnyObject>()?.borrow::<usize>())
}
