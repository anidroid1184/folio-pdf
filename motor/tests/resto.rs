//! Conversiones, EPUB y biblioteca.
use motor::biblioteca::*;
use motor::convertir::*;
use motor::editar::*;
use motor::epub::*;
use motor::pdf::*;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static UNO: Mutex<()> = Mutex::new(());
fn dato(n: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos").join(n)
}
fn p(s: &str) -> Bloque {
    Bloque::Parrafo(vec![Tramo { texto: s.into(), negrita: false, cursiva: false }])
}

#[test]
fn pdf_a_todos_los_formatos() {
    let _t = UNO.lock().unwrap_or_else(|e| e.into_inner());
    let d = Documento::abrir(&dato("carta.pdf"), None).unwrap();
    let t = temporal().unwrap();
    let v = bloques_de_pdf(&d, &[0], true).unwrap();
    assert_eq!(v[0], Bloque::Titulo(1, "Informe de la cosecha".into()));
    let txt = a_txt(&v);
    assert!(txt.contains("con buena humedad. Cada saco pesa"), "une renglones: {txt}");
    assert!(v.iter().any(|b| matches!(b, Bloque::Imagen(..))));
    for f in Formato::TODOS {
        let r = de_pdf(&d, f, &t.0.join(format!("sale.{}", f.extension())), &[0, 1]).unwrap();
        assert!(std::fs::metadata(r).unwrap().len() > 100, "{f:?}");
    }
    assert!(std::fs::read_to_string(t.0.join("sale.md")).unwrap().contains("Total: **1200** pesos"));
    assert!(t.0.join("sale-2.png").exists());
    // El Word debe abrirlo LibreOffice, no solo nosotros
    let x = Documento::abrir(&oficina_a_pdf(&t.0.join("sale.docx"), &t.0).unwrap(), None).unwrap();
    assert!(x.texto(0).unwrap().contains("El café de la finca"));
    assert!(x.elementos(0).unwrap().iter().any(|e| e.tipo == Tipo::Imagen));
    // y el EPUB se vuelve a leer y a pasar a PDF
    let mut l = Libro::abrir(&t.0.join("sale.epub")).unwrap();
    assert_eq!((l.titulo.as_str(), l.autor.as_str()), ("Carta de prueba", "Folio"));
    assert_eq!(l.indice[0].0, "Informe de la cosecha");
    assert!(l.texto(0).unwrap().contains("sesenta kilos"));
    let r = de_epub(&mut l, Formato::Pdf, &t.0.join("libro.pdf")).unwrap();
    assert!(Documento::abrir(&r, None).unwrap().texto(0).unwrap().contains("sesenta kilos"));
    let e = Documento::abrir(&dato("escaneado.pdf"), None).unwrap();
    assert!(de_pdf(&e, Formato::Word, &t.0.join("x.docx"), &[0]).unwrap_err().to_string().contains("OCR"));
}

#[test]
fn html_mal_escrito() {
    let v = de_html("<html><head><title>x</title></head><body><h2>Cap&iacute;tulo</h2><p>Uno <b>dos</b>&nbsp;tres<p>1 &lt; 2 &amp; m&#225;s<ul><li>punto</ul><script>no()</script><p>fin", &mut |_| None);
    assert_eq!(v[0], Bloque::Titulo(2, "Capítulo".into()));
    assert_eq!(a_txt(&v[1..]), "Uno dos tres\n\n1 < 2 & más\n\n• punto\nfin\n");
    assert_eq!(unir_ruta("OEBPS/texto/a.xhtml", "../img/b%20c.png"), "OEBPS/img/b c.png");
    assert_eq!(unir_ruta("a.xhtml", "../../../etc/passwd"), "etc/passwd");
    assert!(a_html(&[p("<script>")], "t").contains("&lt;script&gt;"));
}

#[test]
fn biblioteca_sigue_los_archivos() {
    let _t = UNO.lock().unwrap_or_else(|e| e.into_inner());
    let t = temporal().unwrap();
    let docs = t.0.join("docs");
    std::fs::create_dir_all(docs.join("sub")).unwrap();
    std::fs::copy(dato("carta.pdf"), docs.join("a.pdf")).unwrap();
    std::fs::copy(dato("carta.pdf"), docs.join("sub/b.pdf")).unwrap();
    std::fs::copy(dato("escaneado.pdf"), docs.join("e.pdf")).unwrap();
    std::fs::write(docs.join("roto.pdf"), "nada").unwrap();
    std::fs::write(docs.join("libro.epub"), a_epub(&[Bloque::Titulo(1, "El páramo".into()), p("Llueve sobre los frailejones.")], "Páramo", "Ana").unwrap()).unwrap();
    std::fs::write(docs.join("nota.docx"), a_docx(&[p("El presupuesto del año")], "", "").unwrap()).unwrap();
    let b = Biblioteca::abrir(&t.0.join("datos"), &t.0.join("cache")).unwrap();
    b.agregar_carpeta(&docs).unwrap();
    b.actualizar(|_, _, _| {}).unwrap();
    let n = |f: Filtro| b.listar(&f, "", Orden::Nombre).unwrap().len();
    assert_eq!((n(Filtro::Todos), n(Filtro::Repetidos), n(Filtro::Escaneados), n(Filtro::SinAbrir)), (6, 2, 1, 6));
    assert_eq!(n(Filtro::Carpeta(docs.join("sub"))), 1);
    assert_eq!(b.listar(&Filtro::Todos, "paramo", Orden::Nombre).unwrap()[0].autor, "Ana");
    assert!(!b.ficha_de(&docs.join("roto.pdf")).unwrap().unwrap().problema.is_empty());
    let f = b.ficha_de(&docs.join("a.pdf")).unwrap().unwrap();
    assert_eq!((f.titulo.as_str(), f.paginas), ("Carta de prueba", 3));
    assert!(b.portada(f.id).exists());
    let c = b.buscar("humed cafe").unwrap();
    assert_eq!((c.len(), c[0].pagina), (2, 0));
    assert!(c[0].fragmento.contains("\u{1}humedad\u{2}"), "{}", c[0].fragmento);
    assert_eq!(b.buscar("presupuesto").unwrap().len() + b.buscar("frailejón\" OR").unwrap().len(), 1);
    // etiquetas y avance sobreviven a mover el archivo por fuera
    b.etiquetar(f.id, &["Finca".into(), "finca".into()]).unwrap();
    b.guardar_lugar(&f.ruta, "2", 0.5).unwrap();
    std::fs::remove_file(docs.join("sub/b.pdf")).unwrap();
    b.actualizar(|_, _, _| {}).unwrap();
    std::fs::rename(docs.join("a.pdf"), docs.join("sub/c.pdf")).unwrap();
    b.actualizar(|_, _, _| {}).unwrap();
    let g = b.ficha_de(&docs.join("sub/c.pdf")).unwrap().unwrap();
    assert_eq!((g.id, g.avance, b.lugar(&g.ruta).unwrap().as_str()), (f.id, 0.5, "2"));
    assert_eq!(b.etiquetas().unwrap(), [("Finca".to_string(), 1)]);
    assert!(b.mover(g.id, &docs.join("e.pdf")).is_err(), "no pisa otro archivo");
    b.mover(g.id, &docs.join("nuevo.pdf")).unwrap();
    assert!(docs.join("nuevo.pdf").exists() && !g.ruta.exists());
    let mut veces = 0;
    b.actualizar(|_, t, _| veces += t).unwrap();
    assert_eq!(veces, 0, "no repite trabajo");
    b.quitar_carpeta(&docs).unwrap();
    assert_eq!(n(Filtro::Todos), 0);
    assert!(docs.join("nuevo.pdf").exists());
}
