//! Cada prueba edita un PDF, lo guarda, lo vuelve a abrir y mira el resultado.
use motor::editar::*;
use motor::pdf::*;
use std::sync::{Mutex, MutexGuard};

static UNO: Mutex<()> = Mutex::new(()); // PDFium va en un solo hilo
fn turno() -> MutexGuard<'static, ()> {
    UNO.lock().unwrap_or_else(|e| e.into_inner())
}
fn abrir(n: &str) -> Documento {
    let r = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos").join(n);
    Documento::abrir(&r, None).unwrap()
}
fn reabrir(d: &Documento) -> Documento {
    Documento::de_bytes(d.bytes().to_vec(), None).unwrap()
}
fn renglon(d: &Documento, i: usize, s: &str) -> Elemento {
    d.elementos(i).unwrap().into_iter().find(|e| e.tipo == Tipo::Renglon && e.texto.contains(s))
        .unwrap_or_else(|| panic!("no está «{s}»"))
}
fn imagen(d: &Documento, i: usize) -> Elemento {
    d.elementos(i).unwrap().into_iter().find(|e| e.tipo == Tipo::Imagen).unwrap()
}
fn texto(s: &str) -> Cambio {
    Cambio { texto: Some(s.into()), ..Default::default() }
}
fn cerca(a: f32, b: f32, d: f32) {
    assert!((a - b).abs() <= d, "{a} no está cerca de {b}");
}
fn pixel(m: &Mapa, esc: f32, x: f32, y: f32) -> [u8; 3] {
    let i = ((y * esc) as usize * m.ancho + (x * esc) as usize) * 4;
    [m.rgba[i], m.rgba[i + 1], m.rgba[i + 2]]
}

#[test]
fn lee_texto_indice_enlaces_y_busca() {
    let _t = turno();
    let d = abrir("carta.pdf");
    assert_eq!(d.paginas(), 3);
    assert_eq!(d.meta("Title"), "Carta de prueba");
    assert!(d.texto(0).unwrap().contains("El café de la finca"));
    assert_eq!(d.indice()[1], Entrada { titulo: "Segunda sección".into(), pagina: Some(1), nivel: 0 });
    assert_eq!(d.enlace(0, 100.0, 792.0 - 410.0), Some(Enlace::Web("https://example.com".into())));
    assert_eq!(d.enlace(0, 300.0, 100.0), None);
    let h = d.buscar("CAFE de la", 0).unwrap();
    assert_eq!(h.len(), 1);
    cerca(h[0].zonas[0].x, 72.0 + 13.0, 6.0);
    assert!(h[0].zonas[0].y > 110.0 && h[0].zonas[0].y < 135.0);
    // Una frase partida entre dos renglones
    assert_eq!(d.buscar("humedad. Cada saco", 0).unwrap()[0].zonas.len(), 2);
}

#[test]
fn corrige_texto_con_su_misma_letra() {
    let _t = turno();
    let mut d = abrir("carta.pdf");
    let e = renglon(&d, 0, "martes");
    assert!(!d.editar_renglon(0, &e, &texto("El café de la finca llegó el lunes con buena humedad.")).unwrap());
    let d = reabrir(&d);
    let n = renglon(&d, 0, "lunes");
    assert_eq!(n.texto, "El café de la finca llegó el lunes con buena humedad.");
    assert_eq!(n.fuente, e.fuente);
    cerca(n.zona.x, e.zona.x, 0.5);
    cerca(n.zona.y, e.zona.y, 0.5);
    assert!(d.texto(0).unwrap().contains("Cada saco pesa"));
}

#[test]
fn usa_letra_parecida_si_faltan_caracteres() {
    let _t = turno();
    let mut d = abrir("carta.pdf");
    let e = renglon(&d, 0, "sesenta");
    assert!(d.editar_renglon(0, &e, &texto("WXYZ ¿ÑANDÚ? 987 €")).unwrap());
    let n = renglon(&reabrir(&d), 0, "WXYZ");
    assert_eq!(n.texto, "WXYZ ¿ÑANDÚ? 987 €");
    assert!(n.fuente.contains("Serif"), "{}", n.fuente);
}

#[test]
fn un_renglon_mixto_conserva_la_negrita_y_corre_el_resto() {
    let _t = turno();
    let mut d = abrir("carta.pdf");
    let e = renglon(&d, 0, "Total");
    assert_eq!(e.objetos.len(), 3);
    d.editar_renglon(0, &e, &texto("Total: 120000 pesos por kilo")).unwrap();
    let n = renglon(&reabrir(&d), 0, "Total");
    assert_eq!(n.texto, "Total: 120000 pesos por kilo");
    assert_eq!(n.objetos.len(), 3);
    cerca(n.zona.w, e.zona.w + 12.0, 1.5);
}

#[test]
fn cambia_color_tamano_y_letra() {
    let _t = turno();
    let mut d = abrir("carta.pdf");
    let e = renglon(&d, 0, "Informe");
    let c = Cambio { texto: None, tam: Some(30.0), color: Some([10, 90, 200]),
        estilo: Some(Estilo { familia: Familia::Mono, negrita: true, cursiva: false }), encajar: false };
    d.editar_renglon(0, &e, &c).unwrap();
    let n = renglon(&reabrir(&d), 0, "Informe de la cosecha");
    cerca(n.tam, 30.0, 0.1);
    assert_eq!(n.color, [10, 90, 200]);
    assert!(n.fuente.contains("Mono"));
}

#[test]
fn texto_nuevo_y_edicion_en_pagina_girada() {
    let _t = turno();
    let mut d = abrir("carta.pdf");
    let e = renglon(&d, 1, "girada");
    d.editar_renglon(1, &e, &texto("Página con texto")).unwrap();
    d.agregar_texto(1, 50.0, 60.0, "Hola\nMuñoz", 20.0, [0, 0, 0], Estilo::default()).unwrap();
    let d = reabrir(&d);
    let h = renglon(&d, 1, "Hola");
    cerca(h.zona.x, 50.0, 2.5);
    cerca(h.zona.y, 60.0, 4.0);
    assert!(h.zona.w > h.zona.h, "se lee derecho");
    cerca(renglon(&d, 1, "Muñoz").zona.y - h.zona.y, 24.0, 1.0);
    renglon(&d, 1, "Página con texto");
}

#[test]
fn mueve_cambia_saca_y_borra_imagenes() {
    let _t = turno();
    let mut d = abrir("carta.pdf");
    let e = imagen(&d, 0);
    cerca(e.zona.y, 242.0, 0.5);
    d.colocar(0, &e, Rect::new(300.0, 500.0, 100.0, 50.0)).unwrap();
    let mut d = reabrir(&d);
    let e = imagen(&d, 0);
    cerca(e.zona.x, 300.0, 0.5);
    cerca(e.zona.w, 100.0, 0.5);
    let m = d.dibujar(0, 1.0, Tono::Papel).unwrap();
    assert_eq!(pixel(&m, 1.0, 100.0, 300.0), [255; 3]);
    assert!(pixel(&m, 1.0, 305.0, 505.0)[0] > 180);
    let s = d.sacar_imagen(0, &e).unwrap();
    assert_eq!((s.ancho, s.alto), (200, 100));
    assert!(s.rgba[0] > 180 && s.rgba[1] < 80);
    d.girar_elemento(0, &e).unwrap();
    let g = imagen(&d, 0);
    cerca(g.zona.w, 50.0, 0.5);
    cerca(g.zona.x + g.zona.w / 2.0, 350.0, 0.5);
    let azul = Mapa { ancho: 2, alto: 2, rgba: [0, 0, 255, 255].repeat(4) };
    d.cambiar_imagen(0, &g, &azul.png().unwrap()).unwrap();
    assert!(pixel(&d.dibujar(0, 1.0, Tono::Papel).unwrap(), 1.0, 350.0, 525.0)[2] > 200);
    d.cambiar_imagen(0, &imagen(&d, 0), &azul.jpeg(90).unwrap()).unwrap();
    d.borrar(0, &imagen(&d, 0)).unwrap();
    assert!(d.elementos(0).unwrap().iter().all(|e| e.tipo != Tipo::Imagen));
}

#[test]
fn firma_transparente() {
    let _t = turno();
    let mut d = abrir("carta.pdf");
    let f = firma_de_texto("Ana Muñoz", [20, 30, 120]).unwrap();
    let (w, h) = medidas(&f).unwrap();
    assert!(w > h * 1.5);
    // encima del título: lo de abajo debe seguir viéndose
    let antes = d.dibujar(0, 2.0, Tono::Papel).unwrap();
    d.agregar_imagen(0, &f, Rect::new(72.0, 60.0, 200.0, 200.0 * h / w)).unwrap();
    let m = reabrir(&d).dibujar(0, 2.0, Tono::Papel).unwrap();
    let blancos = |m: &Mapa| m.rgba.chunks(4).filter(|p| p[0] > 250).count() as f32;
    assert!(blancos(&m) < blancos(&antes) && blancos(&m) > blancos(&antes) * 0.97);
}

#[test]
fn marca_anota_y_aplana_igual() {
    let _t = turno();
    let mut d = abrir("carta.pdf");
    let z = d.buscar("buena humedad", 0).unwrap().remove(0).zonas;
    d.marcar(0, Tipo::Resaltado, &z, [255, 230, 0]).unwrap();
    d.marcar(0, Tipo::Subrayado, &renglon(&d, 0, "sesenta").zona.pipe(|r| vec![r]), [200, 0, 0]).unwrap();
    d.dibujar_trazos(0, &[vec![(300.0, 600.0), (400.0, 650.0), (450.0, 600.0)]], [0, 120, 0], 3.0).unwrap();
    d.anotar(0, 500.0, 100.0, "Revisar ñ").unwrap();
    let d2 = reabrir(&d);
    let v = d2.elementos(0).unwrap();
    for t in [Tipo::Resaltado, Tipo::Subrayado, Tipo::Trazo, Tipo::Nota] {
        assert!(v.iter().any(|e| e.tipo == t), "{t:?}");
    }
    assert!(v.iter().any(|e| e.texto == "Revisar ñ"));
    let p = (z[0].x + 1.0, z[0].y + 1.5);
    let antes = pixel(&d.dibujar(0, 2.0, Tono::Papel).unwrap(), 2.0, p.0, p.1);
    assert!(antes[2] < 60, "se ve el resaltado: {antes:?}");
    d.aplanar().unwrap();
    let d = reabrir(&d);
    assert!(d.elementos(0).unwrap().iter().all(|e| !e.tipo.es_marca()));
    let m = d.dibujar(0, 2.0, Tono::Papel).unwrap();
    assert!(pixel(&m, 2.0, p.0, p.1)[2] < 60, "el resaltado quedó en la página");
    let t = pixel(&m, 2.0, 350.0, 625.0);
    assert!(t[0] < 90 && t[1] > 90, "el trazo quedó en la página: {t:?}");
    assert!(d.texto(0).unwrap().contains("buena humedad"));
}

trait Pipe: Sized { fn pipe<T>(self, f: impl FnOnce(Self) -> T) -> T { f(self) } }
impl<T> Pipe for T {}

#[test]
fn llena_formularios() {
    let _t = turno();
    let mut d = abrir("carta.pdf");
    let c = d.campos(2).unwrap();
    assert_eq!(c.len(), 3, "{c:?}");
    assert_eq!(c[0].nombre, "Nombre completo");
    // Lo escrito se tiene que ver en la página, no solo quedar guardado.
    let z = c[0].zona;
    let oscuros = |d: &Documento| {
        let m = d.dibujar(2, 2.0, Tono::Papel).unwrap();
        let (x0, x1) = ((z.x * 2.0) as usize + 4, (z.derecha() * 2.0) as usize - 4);
        ((z.y * 2.0) as usize + 4..(z.abajo() * 2.0) as usize - 4)
            .flat_map(|y| (x0..x1).map(move |x| (y * m.ancho + x) * 4)).filter(|k| m.rgba[*k] < 90).count()
    };
    assert_eq!(oscuros(&d), 0);
    d.llenar(2, &c[0], "Sofía Ñáñez").unwrap();
    d.llenar(2, &c[1], "").unwrap();
    d.llenar(2, &c[2], "Oscuro").unwrap();
    let mut d = reabrir(&d);
    let c = d.campos(2).unwrap();
    assert_eq!(c[0].valor, "Sofía Ñáñez");
    let n = oscuros(&d);
    assert!(n > 50, "{n}");
    assert!(c[1].marcado);
    assert_eq!(c[2].valor, "Oscuro");
    d.aplanar().unwrap();
    assert!(d.campos(2).unwrap().is_empty());
    assert!(d.texto(2).unwrap().contains("Ñáñez"));
}

#[test]
fn organiza_paginas() {
    let _t = turno();
    let mut d = abrir("carta.pdf");
    let otro = abrir("escaneado.pdf");
    d.insertar(&otro, None, 1).unwrap(); // carta1, escan, carta2, carta3
    d.mover_paginas(&[0], 4).unwrap(); // escan, carta2, carta3, carta1
    assert!(d.texto(3).unwrap().contains("Informe"));
    d.mover_paginas(&[3, 1], 0).unwrap(); // carta2, carta1, escan, carta3
    assert!(d.texto(0).unwrap().contains("girada") && d.texto(1).unwrap().contains("Informe"));
    d.rotar_paginas(&[1], 1).unwrap();
    assert_eq!(d.tamanos()[1], (792.0, 612.0));
    d.pagina_en_blanco(4).unwrap();
    d.borrar_paginas(&[2, 0]).unwrap();
    let d = reabrir(&d);
    assert_eq!(d.paginas(), 3);
    assert!(d.texto(0).unwrap().contains("Informe"));
    let x = d.extraer(&[0]).unwrap();
    assert_eq!(x.paginas(), 1);
    assert!(abrir("carta.pdf").borrar_paginas(&[0, 1, 2]).is_err());
}

#[test]
fn deshace_y_no_engorda() {
    let _t = turno();
    let mut d = abrir("carta.pdf");
    let original = d.bytes();
    for k in 0..20 {
        let e = renglon(&d, 0, "El café");
        let s = if k % 2 == 0 { "El café de la casa llegó." } else { "El café de la finca llegó." };
        d.editar_renglon(0, &e, &texto(s)).unwrap();
    }
    assert!(d.cambiado());
    assert!(d.bytes().len() < original.len() * 2, "{} -> {}", original.len(), d.bytes().len());
    while d.deshacer().unwrap() {}
    assert!(!d.cambiado());
    assert!(d.rehacer().unwrap());
    assert!(d.texto(0).unwrap().contains("casa"));
}

#[test]
fn ocr_deja_buscar_un_escaneado() {
    let _t = turno();
    let mut d = abrir("escaneado.pdf");
    assert_eq!(d.texto(0).unwrap().trim(), "");
    let antes = d.dibujar(0, 1.0, Tono::Papel).unwrap();
    let p = motor::ocr::leer(&d.dibujar(0, motor::ocr::PUNTOS / 72.0, Tono::Papel).unwrap(), "spa").unwrap();
    d.capa_texto(&[(0, p)]).unwrap();
    let d = reabrir(&d);
    let h = d.buscar("habitación", 0).unwrap();
    assert_eq!(h.len(), 1, "{}", d.texto(0).unwrap());
    cerca(h[0].zonas[0].y, 72.0 * 290.0 / 150.0, 8.0);
    assert!(d.texto(0).unwrap().contains("El señor Muñoz recibe la habitación"), "{}", d.texto(0).unwrap());
    assert_eq!(antes.rgba, d.dibujar(0, 1.0, Tono::Papel).unwrap().rgba, "se ve igual");
}

#[test]
fn imagenes_a_pdf_y_errores_claros() {
    let _t = turno();
    let m = Mapa { ancho: 300, alto: 150, rgba: [9, 99, 200, 255].repeat(45000) };
    let d = Documento::de_imagenes(&[m.png().unwrap(), m.jpeg(80).unwrap()]).unwrap();
    assert_eq!((d.paginas(), d.tamanos()[0]), (2, (144.0, 72.0)));
    assert!(Documento::de_bytes(b"hola".to_vec(), None).err().unwrap().to_string().contains("no es un PDF"));
    assert!(Documento::de_imagenes(&[b"hola".to_vec()]).is_err());
}

#[test]
fn encaja_el_texto_largo() {
    let _t = turno();
    let mut d = abrir("carta.pdf");
    let e = renglon(&d, 0, "martes");
    let c = Cambio { texto: Some("El café de la finca llegó el martes de la semana con buena humedad.".into()), encajar: true, ..Default::default() };
    d.editar_renglon(0, &e, &c).unwrap();
    let n = renglon(&reabrir(&d), 0, "semana");
    cerca(n.zona.derecha(), e.zona.derecha(), 1.5);
}

#[test]
fn noche_invierte_el_papel() {
    let _t = turno();
    let d = abrir("carta.pdf");
    let m = d.dibujar(0, 1.0, Tono::Noche).unwrap();
    assert!(m.rgba[0] < 60, "el papel queda oscuro");
}
