// Ventana de la demo: páginas, toques y botones. Lo que sabe de PDF está en motor.js.
import { iniciar, cargarLetra, Documento } from './motor.js';
import { ejemplo } from './ejemplo.js';

const $ = id => document.getElementById(id);
const I = { // iconos de línea, 24 × 24
  deshacer: 'M9 14 4 9l5-5M4 9h10a6 6 0 0 1 0 12h-3', rehacer: 'm15 14 5-5-5-5M20 9H10a6 6 0 0 0 0 12h3', buscar: 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14M16 16l5 5', tono: 'M20 14A8.5 8.5 0 1 1 10 4a7 7 0 0 0 10 10z',
  sig: 'm6 9 6 6 6-6', fin: 'M6 6l12 12M18 6 6 18', menos: 'M5 12h14', mas: 'M12 5v14M5 12h14', corregir: 'M4 20h4L19 9l-4-4L4 16zM13 7l4 4', texto: 'M5 7V4h14v3M12 4v16M9 20h6', firmar: 'M3 17c4-12 8-10 6-2s5-7 7-2 2 1 5 0M3 21h18', resaltar: 'm9 14 8-9 4 4-9 8H9zM4 21h10', bajar: 'M12 4v11M7 11l5 5 5-5M5 20h14', paginas: 'M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z', imagen: 'M4 5h16v14H4zM4 16l5-5 4 4 2-2 5 5M15 9h.01', abrir: 'M3 19V5h6l2 3h10v11z', girar: 'M20 11A8 8 0 1 0 18 17M20 4v7h-7', borrar: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13', izq: 'm15 6-6 6 6 6', der: 'm9 6 6 6-6 6',
};
const svg = k => `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${I[k]}"/></svg>`;
for (const k of ['deshacer', 'rehacer', 'buscar', 'tono', 'sig', 'fin', 'menos', 'mas']) $(k).innerHTML = svg(k);

$('bajar').innerHTML = svg('bajar') + '<span>Descargar</span>';

let doc, nombre = 'ejemplo.pdf', modo = 'corregir', tono = 'papel', zoom = 1, cambiado = false;
let sel = null, hallazgos = [], cual = 0, hojas = [], caja, descargas = null;
const TONOS = ['papel', 'sepia', 'noche'], TINTAS = [[20, 24, 32], [36, 73, 184], [179, 38, 30], [22, 110, 70], [255, 255, 255]];

let reloj;
function avisar(s) { $('aviso').textContent = s; $('aviso').classList.add('ver'); clearTimeout(reloj); reloj = setTimeout(() => $('aviso').classList.remove('ver'), 3200); }
/** Corre un cambio; si falla, lo dice y el documento queda como estaba. */
function probar(f) { try { return [f()]; } catch (e) { avisar(e.message); return null; } }

// ── Páginas a la vista ─────────────────────────────────────────────

const mira = new IntersectionObserver(es => es.forEach(e => { const h = hojas[e.target.dataset.i]; if (!h) return; h.cerca = e.isIntersecting; h.cerca ? pintar(h) : vaciar(h); }), { root: $('hojas'), rootMargin: '900px 0px' });
function vaciar(h) { h.el.querySelector('canvas')?.remove(); h.hecha = ''; }

function armar() { // tras abrir o cambiar: conserva el lugar y solo vuelve a pintar lo cercano
  const arriba = $('hojas').scrollTop, n = doc.paginas;
  if (caja !== $('hojas').querySelector('#pila')) caja = null;
  if (!caja) { caja = document.createElement('div'); caja.id = 'pila'; $('hojas').replaceChildren(caja); hojas = []; }
  while (hojas.length > n) { const h = hojas.pop(); mira.unobserve(h.el); h.el.remove(); }
  for (let i = 0; i < n; i++) {
    let h = hojas[i];
    if (!h) { const el = document.createElement('div'); el.className = 'pag'; el.dataset.i = i; caja.append(el); h = hojas[i] = { el, i }; }
    Object.assign(h, doc.tamano(i), { elems: null, hecha: '' });
  }
  medir();
  hojas.forEach(h => h.cerca === undefined ? mira.observe(h.el) : h.cerca && pintar(h));
  $('hojas').scrollTop = arriba;
  estado();
}
function medir() {
  const ancho = Math.min($('hojas').clientWidth - 24, 820) * zoom;
  const mayor = Math.max(...hojas.map(h => h.w));
  for (const h of hojas) { h.k = ancho / mayor; h.el.style.width = h.w * h.k + 'px'; h.el.style.height = h.h * h.k + 'px'; }
  $('por').textContent = Math.round(zoom * 100) + ' %';
}
function pintar(h) {
  const px = Math.round(h.w * h.k * Math.min(devicePixelRatio || 1, 2.5)), clave = px + tono;
  if (h.hecha !== clave) {
    const r = probar(() => doc.dibujar(h.i, px, tono)); if (!r) return;
    const c = document.createElement('canvas'); c.width = r[0].width; c.height = r[0].height; c.getContext('2d').putImageData(r[0], 0, 0);
    h.el.querySelector('canvas')?.remove(); h.el.prepend(c); h.hecha = clave;
  }
  zonas(h);
}
const poner = (d, z, k) => Object.assign(d.style, { left: z.x * k + 'px', top: z.y * k + 'px', width: z.w * k + 'px', height: z.h * k + 'px' });
function zonas(h) {
  h.el.querySelectorAll('.zona').forEach(z => z.remove());
  hallazgos.forEach((a, n) => { if (a.pagina !== h.i) return; const d = document.createElement('div'); d.className = 'zona hallado' + (n === cual ? ' este' : ''); poner(d, a.zona, h.k); h.el.append(d); });
  if (modo === 'corregir' || modo === 'resaltar') {
    h.elems ??= (probar(() => doc.elementos(h.i)) || [[]])[0];
    for (const e of h.elems) {
      if (modo === 'resaltar' && e.tipo !== 'texto') continue;
      const d = document.createElement('div'); d.className = 'zona toca ' + e.tipo; poner(d, e.zona, h.k); d.e = e; h.el.append(d);
    }
  }
  if (sel?.pagina === h.i) marco(h);
}
function estado() {
  $('nombre').textContent = nombre.replace(/\.pdf$/i, '');
  $('estado').textContent = `${doc.paginas} ${doc.paginas === 1 ? 'página' : 'páginas'}${cambiado ? ' · con cambios' : ''}`;
  $('deshacer').disabled = !doc.atras.length; $('rehacer').disabled = !doc.adelante.length;
}
function cambio() { cambiado = true; armar(); if (modo === 'paginas') rejilla(); if (!$('busqueda').hidden) buscar(false); }

// ── Elegir, mover y cambiar tamaño ─────────────────────────────────

function soltar() { const h = sel && hojas[sel.pagina]; sel = null; $('hoja').hidden = true; if (h?.cerca) zonas(h); }
function elegir(pagina, e, abrir = true) { const h0 = sel && hojas[sel.pagina]; sel = { pagina, e }; if (h0?.cerca) zonas(h0); zonas(hojas[pagina]); if (abrir) panel(); }
/** Después de un cambio los índices se mueven: busca el elemento por su tipo y lugar. */
function reelegir(pagina, tipo, z, abrir) {
  const h = hojas[pagina]; h.elems = doc.elementos(pagina);
  const d = e => Math.hypot(e.zona.x - z.x, e.zona.y - z.y), e = h.elems.filter(e => e.tipo === tipo).sort((a, b) => d(a) - d(b))[0];
  if (e && d(e) < 30) elegir(pagina, e, abrir); else soltar();
}
function marco(h) {
  const { e } = sel, d = document.createElement('div'); d.className = 'zona sel'; poner(d, e.zona, h.k);
  const a = document.createElement('div'); a.className = 'asa'; d.append(a); h.el.append(d);
  d.onpointerdown = ev => {
    ev.preventDefault(); ev.stopPropagation(); d.setPointerCapture(ev.pointerId);
    const x0 = ev.clientX, y0 = ev.clientY, z = e.zona, crece = ev.target === a; let n = null;
    d.onpointermove = m => {
      const dx = (m.clientX - x0) / h.k, dy = (m.clientY - y0) / h.k;
      if (!n && Math.hypot(dx, dy) * h.k < 6) return;
      if (crece) { const f = Math.max(.15, (z.w + dx) / z.w); n = { ...z, w: z.w * f, h: z.h * f }; } else n = { ...z, x: z.x + dx, y: z.y + dy };
      poner(d, n, h.k);
    };
    d.onpointerup = d.onpointercancel = () => {
      d.onpointermove = d.onpointerup = d.onpointercancel = null;
      if (!n) { if ($('hoja').hidden) panel(); return; }
      if (e.fijo) { avisar('Este texto está dentro de un gráfico y no se puede mover'); return zonas(h); }
      if (probar(() => doc.colocar(h.i, e, n))) { cambio(); reelegir(h.i, e.tipo, n, !$('hoja').hidden); } else zonas(h);
    };
  };
}

function panel() {
  const { pagina, e } = sel, h = $('hoja'); let tinta = null, tam = e.tam;
  h.innerHTML = e.tipo === 'imagen'
    ? `<div class="fila"><b>Imagen</b><small>Arrástrala, o usa la esquina para el tamaño</small><span class="sep"></span><button class="peligro" data-a="borrar">${svg('borrar')}Borrar</button><button class="gris" data-a="listo">Listo</button></div>`
    : `<input id="renglon" aria-label="Texto del renglón" autocomplete="off"><div class="fila"><button class="gris" data-a="chico" aria-label="Letra más pequeña">A−</button><output id="tam"></output><button class="gris" data-a="grande" aria-label="Letra más grande">A+</button><span class="sep"></span>${TINTAS.map((c, k) => `<button class="tinta" data-t="${k}" aria-label="Color ${['negro', 'azul', 'rojo', 'verde', 'blanco'][k]}"><i style="background:rgb(${c})"></i></button>`).join('')}</div><div class="fila"><button class="peligro" data-a="borrar" aria-label="Borrar">${svg('borrar')}</button><span class="sep"></span><button class="gris" data-a="listo">Cancelar</button><button class="fuerte" data-a="aplicar">Aplicar</button></div>`;
  h.hidden = false; $('aviso').classList.remove('ver');
  const r = $('renglon'), ver = () => { if (r) $('tam').textContent = Math.round(tam * 10) / 10; };
  if (r) { r.value = e.texto; r.onkeydown = k => { if (k.key === 'Enter') hacer('aplicar'); }; }
  ver();
  const hacer = a => {
    if (a === 'listo') return soltar();
    if (a === 'chico' || a === 'grande') { tam = Math.max(4, tam * (a === 'grande' ? 1.1 : 1 / 1.1)); return ver(); }
    if (e.fijo) return avisar('Este texto está dentro de un gráfico y no se puede cambiar');
    if (a === 'borrar') { if (probar(() => doc.borrar(pagina, e))) { sel = null; h.hidden = true; cambio(); } return; }
    const k = probar(() => doc.cambiarTexto(pagina, e, { texto: r.value, tinta, tam: Math.abs(tam - e.tam) > .05 ? tam : null }));
    if (!k) return;
    sel = null; h.hidden = true; cambio(); avisar(k[0] ? 'Listo. La letra original no traía esos caracteres; usé una parecida' : 'Listo, con la misma letra del documento');
  };
  h.onclick = ev => {
    const b = ev.target.closest('button'); if (!b) return;
    if (b.dataset.t) { tinta = TINTAS[b.dataset.t]; h.querySelectorAll('.tinta').forEach(x => x.setAttribute('aria-pressed', x === b)); } else hacer(b.dataset.a);
  };
  // Que el panel no tape lo elegido.
  const s = hojas[pagina].el.querySelector('.sel')?.getBoundingClientRect(), tope = h.getBoundingClientRect().top - 24;
  if (s && s.bottom > tope) $('hojas').scrollTop += s.bottom - tope;
}

$('hojas').onclick = ev => {
  const el = ev.target.closest('.pag'); if (!el) return;
  const h = hojas[el.dataset.i], r = el.getBoundingClientRect(), x = (ev.clientX - r.left) / h.k, y = (ev.clientY - r.top) / h.k, e = ev.target.e;
  if (ev.target.closest('.sel')) return;
  if (modo === 'corregir') return e ? elegir(h.i, e) : soltar();
  if (modo === 'resaltar') {
    const q = probar(() => doc.quitarResaltado(h.i, x, y)); if (!q) return;
    if (q[0]) return cambio();
    if (e && probar(() => doc.resaltar(h.i, e.zona))) cambio();
  }
  if (modo === 'texto') escribir(h.i, x, y);
};

function cuadro(html, alCerrar) {
  const d = $('cuadro'); d.innerHTML = html; d.onclose = () => alCerrar?.(d.returnValue); d.returnValue = ''; d.onclick = e => { if (e.target === d) d.close(); };
  d.querySelectorAll('[data-cerrar]').forEach(b => b.onclick = () => d.close(b.dataset.cerrar)); d.showModal(); return d;
}
function escribir(i, x, y) {
  cuadro(`<h2>Agregar texto</h2><textarea id="nuevo" rows="3" aria-label="Texto nuevo"></textarea><div class="fila" style="margin-top:12px"><span class="sep"></span><button data-cerrar="">Cancelar</button><button class="fuerte" data-cerrar="si">Agregar</button></div>`, v => {
    const s = $('nuevo').value; if (v !== 'si' || !s.trim() || !probar(() => doc.escribir(i, x, y, s))) return;
    irModo('corregir'); cambio(); reelegir(i, 'texto', { x, y }, false); avisar('Arrástralo para acomodarlo');
  });
  $('nuevo').focus();
}

// ── Firma e imágenes ───────────────────────────────────────────────

function visible() { const r = $('hojas').getBoundingClientRect(), m = r.top + r.height / 2; return hojas.find(h => h.el.getBoundingClientRect().bottom > m) || hojas.at(-1); }
function colocarImagen(im, ancho) {
  const h = visible(), r = h.el.getBoundingClientRect(), v = $('hojas').getBoundingClientRect(), w = Math.min(ancho, h.w * .7), al = w * im.height / im.width;
  const z = { w, h: al, x: (h.w - w) / 2, y: Math.max(0, Math.min(h.h - al, (v.top + v.height * .45 - r.top) / h.k - al / 2)) };
  if (!probar(() => doc.imagen(h.i, im, z))) return;
  irModo('corregir'); cambio(); reelegir(h.i, 'imagen', z, false); avisar('Arrástrala a su lugar');
}
/** Recorta lo transparente alrededor de un lienzo. */
function recortar(c) {
  const d = c.getContext('2d').getImageData(0, 0, c.width, c.height); let x0 = c.width, y0 = c.height, x1 = -1, y1 = -1;
  for (let y = 0; y < c.height; y++) for (let x = 0; x < c.width; x++) if (d.data[(y * c.width + x) * 4 + 3] > 8) { x0 = Math.min(x0, x); x1 = Math.max(x1, x); y0 = Math.min(y0, y); y1 = Math.max(y1, y); }
  return x1 < 0 ? null : c.getContext('2d').getImageData(x0, y0, x1 - x0 + 1, y1 - y0 + 1);
}
function firmar() {
  let escrita = false;
  const d = cuadro(`<h2>Tu firma</h2><div class="fila tabs"><button id="t1" aria-pressed="true">Dibujar</button><button id="t2" aria-pressed="false">Escribir</button></div><div id="p1"><canvas id="trazo" aria-label="Dibuja tu firma aquí"></canvas></div><div id="p2" hidden><input id="mi-nombre" placeholder="Tu nombre" autocomplete="name" aria-label="Tu nombre"><div id="letra"></div></div><p><small>Es una firma visual, como en papel. No se guarda ni sale de tu teléfono.</small></p><div class="fila"><button id="limpiar">Borrar trazo</button><span class="sep"></span><button data-cerrar="">Cancelar</button><button class="fuerte" id="usar">Usar firma</button></div>`);
  const c = $('trazo'), k = 3, g = c.getContext('2d'); c.width = c.clientWidth * k; c.height = c.clientHeight * k;
  Object.assign(g, { lineCap: 'round', lineJoin: 'round', lineWidth: 2.6 * k, strokeStyle: '#141820' });
  let u = null; const punto = e => { const r = c.getBoundingClientRect(); return [(e.clientX - r.left) * k, (e.clientY - r.top) * k]; };
  c.onpointerdown = e => { c.setPointerCapture(e.pointerId); u = punto(e); g.beginPath(); g.moveTo(...u); g.lineTo(u[0] + .1, u[1]); g.stroke(); };
  c.onpointermove = e => { if (!u) return; for (const v of e.getCoalescedEvents?.() || [e]) { const p = punto(v), m = [(u[0] + p[0]) / 2, (u[1] + p[1]) / 2]; g.quadraticCurveTo(...u, ...m); u = p; } g.stroke(); };
  c.onpointerup = c.onpointercancel = () => u = null;
  $('limpiar').onclick = () => g.clearRect(0, 0, c.width, c.height);
  const tab = n => { escrita = n; $('p1').hidden = n; $('p2').hidden = !n; $('limpiar').hidden = n; $('t1').setAttribute('aria-pressed', !n); $('t2').setAttribute('aria-pressed', n); if (n) $('mi-nombre').focus(); };
  $('t1').onclick = () => tab(false); $('t2').onclick = () => tab(true);
  $('mi-nombre').oninput = e => { $('letra').textContent = e.target.value; }; $('mi-nombre').onkeydown = e => { if (e.key === 'Enter') $('usar').click(); };
  $('usar').onclick = async () => {
    let f = c;
    if (escrita) {
      await document.fonts.load('160px Caveat'); f = document.createElement('canvas'); const x = f.getContext('2d'), s = $('mi-nombre').value.trim();
      x.font = '160px Caveat, cursive'; f.width = Math.ceil(x.measureText(s).width) + 120; f.height = 300; x.font = '160px Caveat, cursive'; x.fillStyle = '#141820'; x.fillText(s, 60, 190);
    }
    const im = recortar(f); if (!im) return avisar(escrita ? 'Escribe tu nombre' : 'Dibuja tu firma primero');
    d.close(); colocarImagen(im, 170);
  };
}
$('foto').onchange = async e => {
  const f = e.target.files[0]; e.target.value = ''; if (!f) return;
  try {
    const b = await createImageBitmap(f, { imageOrientation: 'from-image' }), k = Math.min(1, 1600 / Math.max(b.width, b.height)), c = document.createElement('canvas');
    c.width = b.width * k; c.height = b.height * k; c.getContext('2d').drawImage(b, 0, 0, c.width, c.height); colocarImagen(c.getContext('2d').getImageData(0, 0, c.width, c.height), 260);
  } catch { avisar('Esa imagen no se pudo abrir'); }
};

// ── Ordenar páginas ────────────────────────────────────────────────

function rejilla() {
  const ol = document.createElement('ol'), n = doc.paginas;
  for (let i = 0; i < n; i++) {
    const li = document.createElement('li'), r = probar(() => doc.dibujar(i, 260)); if (!r) continue;
    const c = document.createElement('canvas'); c.width = r[0].width; c.height = r[0].height; c.getContext('2d').putImageData(r[0], 0, 0);
    const b = (k, t, f, no) => { const b = document.createElement('button'); b.innerHTML = svg(k); b.setAttribute('aria-label', `${t}, página ${i + 1}`); b.disabled = !!no; b.onclick = () => probar(f) && cambio(); return b; };
    const f = document.createElement('div'); f.className = 'fila';
    f.append(b('izq', 'Mover antes', () => doc.mover(i, i - 1), !i), b('girar', 'Girar', () => doc.girar(i)), b('borrar', 'Borrar', () => doc.quitarPagina(i), n < 2), b('der', 'Mover después', () => doc.mover(i, i + 1), i === n - 1));
    const s = document.createElement('small'); s.textContent = i + 1; li.append(c, s, f); ol.append(li);
  }
  const mas = document.createElement('li'); mas.innerHTML = `<button class="gris">${svg('mas')}Página en blanco</button>`; mas.firstChild.onclick = () => probar(() => doc.agregarPagina(n)) && cambio(); ol.append(mas);
  const y = $('rejilla').scrollTop; $('rejilla').replaceChildren(ol); $('rejilla').scrollTop = y;
}

// ── Modos y barra ──────────────────────────────────────────────────

const MODOS = [['corregir', 'Corregir', 'Toca un texto o una imagen'], ['texto', 'Texto', 'Toca donde quieres escribir'], ['firmar', 'Firmar'], ['resaltar', 'Resaltar', 'Toca un renglón; otra vez para quitarlo'], ['imagen', 'Imagen'], ['paginas', 'Páginas'], ['abrir', 'Abrir']];
$('modos').innerHTML = MODOS.map(([k, t]) => `<button id="m-${k}" class="${k === 'abrir' ? 'solo-movil' : ''}" disabled>${svg(k)}${t}</button>`).join('');
function irModo(m) {
  modo = m; sel = null; $('aviso').classList.remove('ver'); $('hoja').hidden = true;
  MODOS.forEach(([k]) => $('m-' + k).setAttribute('aria-pressed', k === m));
  const p = m === 'paginas'; $('rejilla').hidden = !p; $('hojas').hidden = p; $('zoom').hidden = p;
  if (p) rejilla(); else { medir(); hojas.filter(h => h.cerca).forEach(pintar); }
}
$('modos').onclick = e => {
  const k = e.target.closest('button')?.id.slice(2); if (!k) return;
  if (k === 'abrir') return $('archivo').click();
  if ((k === 'firmar' || k === 'imagen') && modo === 'paginas') irModo('corregir');
  if (k === 'firmar') return firmar(); if (k === 'imagen') return $('foto').click();
  irModo(k); const t = MODOS.find(m => m[0] === k)[2]; if (t) avisar(t);
};
$('deshacer').onclick = () => { soltar(); doc.deshacer(); cambiado = doc.atras.length > 0; armar(); if (modo === 'paginas') rejilla(); };
$('rehacer').onclick = () => { soltar(); doc.rehacer(); cambio(); };
$('tono').onclick = () => { tono = TONOS[(TONOS.indexOf(tono) + 1) % 3]; $('hojas').className = tono; hojas.filter(h => h.cerca).forEach(pintar); avisar('Fondo ' + tono); };
function acercar(f) { const c = $('hojas'), y = (c.scrollTop + c.clientHeight / 2) / c.scrollHeight; zoom = Math.max(.5, Math.min(4, zoom * f)); medir(); c.scrollTop = y * c.scrollHeight - c.clientHeight / 2; c.scrollLeft = (c.scrollWidth - c.clientWidth) / 2; hojas.filter(h => h.cerca).forEach(pintar); }
$('mas').onclick = () => acercar(1.25); $('menos').onclick = () => acercar(.8);
let espera; addEventListener('resize', () => { clearTimeout(espera); espera = setTimeout(() => { if (doc && modo !== 'paginas') { medir(); hojas.filter(h => h.cerca).forEach(pintar); } }, 150); });

function buscar(ir = true) {
  hallazgos = (probar(() => doc.buscar($('frase').value)) || [[]])[0]; cual = Math.min(ir ? 0 : cual, Math.max(0, hallazgos.length - 1)); saltar(0, ir);
}
function saltar(d, ir = true) {
  const n = hallazgos.length; if (n) cual = (cual + d + n) % n;
  $('cuenta').textContent = $('frase').value.trim() ? (n ? `${cual + 1} de ${n}` : 'Nada') : '';
  hojas.filter(h => h.cerca).forEach(zonas);
  if (n && ir) { const a = hallazgos[cual], h = hojas[a.pagina]; $('hojas').scrollTop = h.el.offsetTop - $('hojas').offsetTop + a.zona.y * h.k - $('hojas').clientHeight / 3; }
}
$('buscar').onclick = () => { if (!doc) return; if (modo === 'paginas') irModo('corregir'); $('busqueda').hidden = false; $('frase').focus(); };
$('frase').oninput = () => buscar(); $('busqueda').onsubmit = e => { e.preventDefault(); saltar(1); };
$('fin').onclick = () => { $('busqueda').hidden = true; $('frase').value = ''; hallazgos = []; hojas.filter(h => h.cerca).forEach(zonas); };

addEventListener('keydown', e => {
  if (!doc || $('cuadro').open) return; const escribe = /INPUT|TEXTAREA/.test(e.target.tagName);
  if (e.key === 'Escape') { soltar(); $('busqueda').hidden || $('fin').click(); }
  if ((e.ctrlKey || e.metaKey) && e.key === 'f') { e.preventDefault(); $('buscar').click(); }
  if (escribe) return;
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'z') { e.preventDefault(); $(e.shiftKey ? 'rehacer' : 'deshacer').click(); }
  if (e.key === 'Delete' && sel && !sel.e.fijo) { const { pagina, e: x } = sel; if (probar(() => doc.borrar(pagina, x))) { soltar(); cambio(); } }
});

// ── Abrir y descargar ──────────────────────────────────────────────

function mostrar(d, n) {
  doc?.cerrar(); doc = d; nombre = n; cambiado = false; zoom = 1; sel = null; hallazgos = []; caja = null; hojas.forEach(h => mira.unobserve(h.el));
  $('busqueda').hidden = true; $('hojas').scrollTop = 0; $('zoom').hidden = false; $('modos').querySelectorAll('button').forEach(b => b.disabled = false);
  armar(); irModo('corregir');
}
async function abrir(f, clave) {
  const b = new Uint8Array(await f.arrayBuffer());
  try { mostrar(new Documento(b, clave), f.name); }
  catch (e) {
    if (!e.clave) return avisar(e.message);
    cuadro(`<h2>Documento protegido</h2><p>${clave ? 'Esa contraseña no funcionó.' : 'Escribe la contraseña para abrirlo.'}</p><input id="clave" type="password" autocomplete="off" aria-label="Contraseña del documento"><div class="fila" style="margin-top:12px"><span class="sep"></span><button data-cerrar="">Cancelar</button><button class="fuerte" data-cerrar="si">Abrir</button></div>`, v => v === 'si' && abrir(f, $('clave').value));
  }
}
$('abrir').onclick = () => $('archivo').click();
$('archivo').onchange = e => { const f = e.target.files[0]; e.target.value = ''; if (f) abrir(f); };
addEventListener('dragover', e => e.preventDefault()); addEventListener('drop', e => { e.preventDefault(); const f = e.dataTransfer.files[0]; if (f && doc) abrir(f); });
$('bajar').onclick = async () => {
  const b = new Blob([doc.bytes], { type: 'application/pdf' }), n = nombre.replace(/\.pdf$/i, '') + ' (folio).pdf';
  if (!descargas) { const a = document.createElement('a'); a.href = URL.createObjectURL(b); a.download = n; a.click(); setTimeout(() => URL.revokeObjectURL(a.href), 6e4); return; }
  try { await descargas.save({ filename: n, data: b }); avisar('PDF descargado'); } catch { avisar('No se descargó'); }
};

$('info').onclick = () => cuadro(`<h2>Folio, para probar</h2><p>Esta página usa PDFium, el mismo motor de PDF de Folio para Ubuntu. Lo que haces aquí cambia el PDF de verdad, y tus archivos no salen de este dispositivo.</p>
<h3>Funciona aquí</h3><ul><li>Corregir, mover, agregar y borrar textos</li><li>Firmar y poner imágenes</li><li>Resaltar y buscar</li><li>Girar, mover, borrar y agregar páginas</li><li>Fondo papel, sepia y noche</li><li>Descargar el PDF con los cambios</li></ul>
<h3>Solo en Ubuntu</h3><ul><li>Biblioteca que organiza tus carpetas</li><li>EPUB y documentos de Word</li><li>Reconocer texto escaneado (OCR)</li><li>Convertir a Word, EPUB y otros formatos</li><li>Llenar formularios, notas, lápiz y aplanar</li></ul>
<h3>Instalarlo en Ubuntu 24.04 o más nuevo</h3><pre>curl -fsSL https://raw.githubusercontent.com/anidroid1184/folio-pdf/main/instalar.sh | sh</pre><p><a href="https://github.com/anidroid1184/folio-pdf">Código y documentación</a></p><div class="fila"><span class="sep"></span><button class="fuerte" data-cerrar="">Cerrar</button></div>`);

try {
  const letras = Promise.all(['Serif-Regular', 'Serif-Bold', 'Sans-Regular', 'Sans-Bold'].map(cargarLetra));
  await iniciar(v => $('barra').value = v); await letras;
  mostrar(ejemplo(), 'Guía de ejemplo.pdf');
  avisar(MODOS[0][2]);
  // En claude.ai las descargas pasan por su propio permiso; en cualquier otro sitio, por el navegador.
  if (window.claude?.use) { window.claude.use('downloads').then(d => { descargas = d; $('bajar').hidden = !d; }); } else $('bajar').hidden = false;
} catch (e) { $('carga').innerHTML = '<p>No se pudo abrir Folio</p>'; $('estado').textContent = e.message || 'Recarga la página'; }
