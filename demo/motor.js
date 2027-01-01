// Motor de la demo: el mismo PDFium de Folio, compilado a WebAssembly.
// Sigue la lógica de motor/src/editar.rs, recortada a lo que usa esta página.

let M, tablaGuardar, trozos = [], formInfo = 0;
const ttf = {};

/** Baja PDFium avisando cuánto va (de 0 a 1) y lo deja listo. */
export async function iniciar(aviso) {
  const r = await fetch('pdfium.wasm');
  if (!r.ok) throw new Error('No se pudo bajar el motor de PDF');
  const TOTAL = 5627481, partes = [], lector = r.body.getReader();
  for (let n = 0; ;) {
    const { done, value } = await lector.read();
    if (done) break;
    partes.push(value); n += value.length; aviso(Math.min(n / TOTAL, 1));
  }
  const wasm = new Uint8Array(await new Blob(partes).arrayBuffer());
  await new Promise((ok, mal) => {
    window.Module = { wasmBinary: wasm, onRuntimeInitialized: ok, onAbort: mal, print() {}, printErr() {} };
    const s = document.createElement('script');
    s.src = 'pdfium.js'; s.onerror = () => mal(new Error('No se pudo cargar PDFium'));
    document.head.append(s);
  });
  M = window.Module;
  M._FPDF_InitLibrary();
  tablaGuardar = M.addFunction((_, datos, n) => { trozos.push(mem().slice(datos, datos + n)); return 1; }, 'iiii');
  // Avisos que PDFium exige para pintar formularios; aquí no hace falta atenderlos.
  formInfo = M._calloc(1, 256);
  const pon = (en, tipo) => poner(formInfo + en, M.addFunction(() => 0, tipo), 'i32');
  poner(formInfo, 1, 'i32');
  pon(8, 'viidddd'); pon(16, 'vii'); pon(20, 'iiii'); pon(24, 'vii'); pon(28, 'vii');
  pon(36, 'iiii'); pon(40, 'iii'); pon(44, 'iii'); pon(48, 'vii');
}

const TIPO = { i16: 'Int16', i32: 'Int32', float: 'Float32', double: 'Float64' };
const poner = (p, v, t) => new DataView(M.HEAPU8.buffer)['set' + TIPO[t]](p, v, true);
const sacar = (p, t) => new DataView(M.HEAPU8.buffer)['get' + TIPO[t]](p, true);

// La memoria de WebAssembly puede crecer y dejar vistas viejas: se pide cada vez.
const mem = () => M.HEAPU8;
const cadena = p => { const h = mem(); return new TextDecoder().decode(h.slice(p, h.indexOf(0, p))); };
const f32 = p => sacar(p, 'float');

/** Reserva n bytes solo mientras dura f. */
function con(n, f) { const p = M._calloc(1, n); try { return f(p); } finally { M._free(p); } }
function conTexto(s, f) { // UTF-16, como lo pide PDFium
  return con(2 * s.length + 2, p => { for (let i = 0; i < s.length; i++) poner(p + 2 * i, s.charCodeAt(i), 'i16'); return f(p); });
}
function copiar(b) { const p = M._malloc(b.length || 1); mem().set(b, p); return p; }

export async function cargarLetra(n) {
  if (ttf[n]) return;
  let r = await fetch(`fuentes/Liberation${n}.ttf`).catch(() => null);
  if (!r?.ok) r = await fetch(`../motor/fuentes/Liberation${n}.ttf`);
  if (!r.ok) throw new Error('No se pudo bajar la letra');
  ttf[n] = new Uint8Array(await r.arrayBuffer());
}

const unir = (a, b) => {
  if (!a) return b;
  const x = Math.min(a.x, b.x), y = Math.min(a.y, b.y);
  return { x, y, w: Math.max(a.x + a.w, b.x + b.w) - x, h: Math.max(a.y + a.h, b.y + b.h) - y };
};

export class Documento {
  #doc = 0; #datos = 0; #bytes; #clave; #form = 0;
  atras = []; adelante = [];

  constructor(bytes, clave = '') { this.#clave = clave; this.#abrir(bytes); }

  static nuevo() { // un documento vacío, para armar el ejemplo
    const d = M._FPDF_CreateNewDocument();
    M._FPDFPage_Delete(d, 0);
    const p = M._FPDFPage_New(d, 0, 612, 792); M._FPDFPage_GenerateContent(p); M._FPDF_ClosePage(p);
    const b = serializar(d); M._FPDF_CloseDocument(d);
    return new Documento(b);
  }

  #abrir(b) {
    const p = copiar(b), clave = new TextEncoder().encode(this.#clave + '\0');
    const k = copiar(clave), d = M._FPDF_LoadMemDocument(p, b.length, k);
    M._free(k);
    if (!d) {
      const e = M._FPDF_GetLastError(); M._free(p);
      throw Object.assign(new Error(e === 4 ? 'El PDF tiene contraseña' : 'Ese archivo no es un PDF que se pueda abrir'), { clave: e === 4 });
    }
    this.cerrar();
    this.#doc = d; this.#datos = p; this.#bytes = b;
    if (M._FPDF_GetFormType(d)) this.#form = M._FPDFDOC_InitFormFillEnvironment(d, formInfo);
  }
  cerrar() {
    if (this.#form) M._FPDFDOC_ExitFormFillEnvironment(this.#form);
    if (this.#doc) { M._FPDF_CloseDocument(this.#doc); M._free(this.#datos); }
    this.#doc = this.#form = 0;
  }

  get bytes() { return this.#bytes; }
  get paginas() { return M._FPDF_GetPageCount(this.#doc); }

  /** Hace un cambio, lo escribe y vuelve a abrir el resultado: deshacer es volver a los bytes de antes. */
  aplicar(f) {
    const antes = this.#bytes;
    try { const r = f(this.#doc); const b = serializar(this.#doc); this.#abrir(b); this.atras.push(antes); if (this.atras.length > 25) this.atras.shift(); this.adelante = []; return r; }
    catch (e) { this.#abrir(antes); throw e; }
  }
  deshacer() { if (this.atras.length) { this.adelante.push(this.#bytes); this.#abrir(this.atras.pop()); } }
  rehacer() { if (this.adelante.length) { this.atras.push(this.#bytes); this.#abrir(this.adelante.pop()); } }

  #pagina(i, f) {
    const p = M._FPDF_LoadPage(this.#doc, i);
    if (!p) throw new Error('No se pudo leer la página');
    try { return f(p, new Paso(p)); } finally { M._FPDF_ClosePage(p); }
  }
  #editar(i, f) {
    return this.aplicar(() => this.#pagina(i, (p, paso) => {
      const r = f(p, paso);
      if (!M._FPDFPage_GenerateContent(p)) throw new Error('No se pudo escribir la página');
      return r;
    }));
  }

  tamano(i) { return this.#pagina(i, p => ({ w: M._FPDF_GetPageWidthF(p), h: M._FPDF_GetPageHeightF(p) })); }

  dibujar(i, ancho, tono = 'papel') {
    return this.#pagina(i, p => {
      const w = M._FPDF_GetPageWidthF(p), h = M._FPDF_GetPageHeightF(p);
      const k = Math.min(ancho / w, Math.sqrt(8e6 / (w * h))), W = Math.max(1, Math.round(w * k)), H = Math.max(1, Math.round(h * k));
      const buf = M._malloc(W * H * 4);
      if (!buf) throw new Error('No hay memoria para dibujar la página');
      mem().fill(255, buf, buf + W * H * 4);
      const b = M._FPDFBitmap_CreateEx(W, H, 4, buf, W * 4);
      M._FPDF_RenderPageBitmap(b, p, 0, 0, W, H, 0, 0x11);
      if (this.#form) { M._FORM_OnAfterLoadPage(p, this.#form); M._FPDF_FFLDraw(this.#form, b, p, 0, 0, W, H, 0, 0x11); M._FORM_OnBeforeClosePage(p, this.#form); }
      M._FPDFBitmap_Destroy(b);
      const px = new Uint8ClampedArray(mem().slice(buf, buf + W * H * 4).buffer);
      M._free(buf);
      tenir(px, tono);
      return new ImageData(px, W, H);
    });
  }

  // ── Leer lo que hay ──────────────────────────────────────────────

  #renglones(t, paso) {
    const n = M._FPDFText_CountChars(t), v = []; let g = { letras: [], objs: [] }, ult = null;
    const corta = () => { v.push(g); g = { letras: [], objs: [] }; ult = null; };
    con(16, q => {
      for (let k = 0; k < n; k++) {
        let c = String.fromCodePoint(M._FPDFText_GetUnicode(t, k) || 0xfffd);
        if (c === '\ufffe' || c === '\u0002') c = '-';
        M._FPDFText_GetLooseCharBox(t, k, q); // izquierda, arriba, derecha, abajo
        const r = paso.ver(f32(q), f32(q + 12), f32(q + 8), f32(q + 4));
        if (ult && r.w > 0 && r.x < ult.x && r.y > ult.y + .6 * ult.h) corta();
        if (c === '\r' || c === '\n') { corta(); continue; }
        const o = M._FPDFText_IsGenerated(t, k) === 1 ? 0 : M._FPDFText_GetTextObject(t, k);
        if (o) {
          if (ult && g.objs.at(-1) !== o && r.x - ult.x - ult.w > 1.5 * Math.max(ult.h, r.h)) corta();
          if (!g.objs.includes(o)) g.objs.push(o);
          if (c !== ' ') ult = r;
        }
        g.letras.push({ c, r, o });
      }
    });
    v.push(g);
    const out = [];
    for (const g of v) {
      while (g.letras.length && !g.letras.at(-1).o) g.letras.pop();
      while (g.letras.length && !g.letras[0].o) g.letras.shift();
      if (!g.objs.length) continue;
      const u = out.at(-1);
      if (u?.objs.some(o => g.objs.includes(o))) { u.letras.push(...g.letras); g.objs.forEach(o => u.objs.includes(o) || u.objs.push(o)); }
      else out.push(g);
    }
    return out;
  }
  #texto(p, f) { const t = M._FPDFText_LoadPage(p); try { return f(t); } finally { M._FPDFText_ClosePage(t); } }

  /** Textos e imágenes que se pueden tocar, del fondo hacia el frente. */
  elementos(i) {
    return this.#pagina(i, (p, paso) => {
      const objs = objetos(p), v = [];
      objs.forEach((o, k) => {
        if (M._FPDFPageObj_GetType(o) !== 3) return;
        const zona = paso.zona(o);
        if (zona.w > 2 && zona.h > 2) v.push({ tipo: 'imagen', zona, objetos: [k] });
      });
      this.#texto(p, t => {
        for (const g of this.#renglones(t, paso)) {
          const o = g.objs[0], texto = g.letras.map(l => l.c).join('');
          if (M._FPDFTextObj_GetTextRenderMode(o) === 3 || !texto.trim()) continue;
          const ks = g.objs.map(o => objs.indexOf(o));
          v.push({ tipo: 'texto', texto, objetos: ks, fijo: ks.includes(-1), zona: g.letras.reduce((z, l) => l.o ? unir(z, l.r) : z, null), tam: tamVisible(o), color: color(o) });
        }
      });
      return v;
    });
  }

  buscar(frase) {
    const plano = s => s.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase(), q = plano(frase.trim()), v = [];
    if (q) for (let i = 0; i < this.paginas; i++) for (const e of this.elementos(i)) if (e.tipo === 'texto' && plano(e.texto).includes(q)) v.push({ pagina: i, zona: e.zona });
    return v;
  }

  // ── Cambiar ──────────────────────────────────────────────────────

  /** Corrige un renglón. Devuelve true si tuvo que usar una letra parecida. */
  cambiarTexto(i, e, { texto = e.texto, tam, tinta }) {
    return this.#editar(i, (p, paso) => {
      const todos = objetos(p), objs = e.objetos.map(k => todos[k]);
      let vivos = [...objs], prestada = false;
      if (!texto.trim()) { objs.forEach(o => quitar(p, o)); return false; }
      if (texto !== e.texto) this.#texto(p, t => {
        const gs = this.#renglones(t, paso), g = gs.find(g => g.objs.length === objs.length && g.objs.every((o, k) => o === objs[k]));
        if (!g) throw new Error('El texto cambió; vuelve a tocarlo');
        prestada = this.#reescribir(p, gs, g, texto, vivos);
      });
      if (tinta) vivos.forEach(o => M._FPDFPageObj_SetFillColor(o, ...tinta, 255));
      if (tam) {
        const k = tam / Math.max(tamVisible(vivos[0]), .1), m = matriz(vivos[0]);
        vivos.forEach(o => M._FPDFPageObj_Transform(o, k, 0, 0, k, m[4] * (1 - k), m[5] * (1 - k)));
      }
      return prestada;
    });
  }

  #reescribir(p, gs, g, nuevoTexto, vivos) {
    const viejo = g.letras.map(l => l.c), nuevo = [...nuevoTexto];
    let pre = 0, suf = 0;
    while (pre < viejo.length && viejo[pre] === nuevo[pre]) pre++;
    while (suf < Math.min(viejo.length, nuevo.length) - pre && viejo.at(-1 - suf) === nuevo.at(-1 - suf)) suf++;
    // Solo se reescriben los objetos que cambiaron, completos.
    const q = viejo.length - suf, toc = new Set(g.letras.slice(pre, q).map(l => l.o).filter(Boolean));
    if (!toc.size) toc.add((g.letras.slice(0, pre).reverse().find(l => l.o) || g.letras.find(l => l.o)).o);
    const ini = Math.min(pre, g.letras.findIndex(l => toc.has(l.o))), fin = Math.max(q, g.letras.findLastIndex(l => toc.has(l.o)) + 1);
    const s = [...viejo.slice(ini, pre), ...nuevo.slice(pre, nuevo.length - suf), ...viejo.slice(q, fin)].join('');

    const primero = g.letras.slice(ini, fin).find(l => l.o).o, m = matriz(primero), largo = Math.hypot(m[0], m[1]) || 1;
    const dx = m[0] / largo, dy = m[1] / largo, cambian = new Set(g.letras.slice(ini, fin).map(l => l.o).filter(Boolean));
    const ext = (o, lejos) => { const [l, b, r, t] = limites(o); return Math[lejos ? 'max' : 'min'](l * dx + b * dy, r * dx + b * dy, l * dx + t * dy, r * dx + t * dy); };
    const izq = Math.min(...[...cambian].map(o => ext(o, false))), der = Math.max(...[...cambian].map(o => ext(o, true)));
    const fuente = M._FPDFTextObj_GetFont(primero), tam = con(4, q => (M._FPDFTextObj_GetFontSize(primero, q), f32(q))), c = color(primero);
    const nombre = con(200, q => (M._FPDFFont_GetBaseFontName(fuente, q, 200), cadena(q))).toLowerCase();
    const dibuja = new Set(gs.flatMap(g => g.letras).filter(l => l.o && M._FPDFTextObj_GetFont(l.o) === fuente).map(l => l.c));
    const lugar = objetos(p).indexOf(primero);
    let nuevos = [], prestada = false;
    if ([...s].every(x => x === ' ' || dibuja.has(x))) {
      const espacio = !s.includes(' ') || dibuja.has(' ');
      if (espacio) {
        const pr = this.#objTexto(fuente, tam, m, c, viejo.slice(ini, fin).join(''));
        const k = Math.min(1.25, Math.max(.85, (der - izq) / Math.max(.1, ext(pr, true) - ext(pr, false))));
        M._FPDFPageObj_Destroy(pr);
        nuevos.push(this.#objTexto(fuente, tam, [m[0] * k, m[1] * k, ...m.slice(2)], c, s));
      } else { // letras sin espacio propio, como en LaTeX: cada palabra por su lado
        let x = m[4], y = m[5];
        for (const w of s.split(' ').filter(Boolean)) {
          const o = this.#objTexto(fuente, tam, [...m.slice(0, 4), x, y], c, w), av = ext(o, true) - (x * dx + y * dy) + .28 * tam * largo;
          x += av * dx; y += av * dy; nuevos.push(o);
        }
      }
      nuevos.forEach(o => M._FPDFPage_InsertObjectAtIndex(p, o, lugar));
      // Lo que PDFium lee del texto nuevo tiene que ser lo que se pidió.
      const leido = new Map();
      this.#texto(p, t => {
        for (let k = 0, n = M._FPDFText_CountChars(t); k < n; k++) {
          const o = M._FPDFText_GetTextObject(t, k), u = M._FPDFText_GetUnicode(t, k) || 63, x = u === 0xfffe || u === 2 ? '-' : String.fromCodePoint(u);
          if (nuevos.includes(o) && x.trim()) leido.set(o, (leido.get(o) || '') + x);
        }
      });
      if (nuevos.map(o => leido.get(o) || '').join('') !== s.replace(/\s/g, '')) { nuevos.forEach(o => quitar(p, o)); nuevos = []; }
    }
    if (!nuevos.length) {
      prestada = true;
      const sans = /sans|arial|helv|calibri|inter|roboto/.test(nombre), f = this.#letra((sans ? 'Sans-' : 'Serif-') + (/bold|black|semi/.test(nombre) ? 'Bold' : 'Regular'));
      const o = this.#objTexto(f, tam, m, c, s);
      M._FPDFPage_InsertObjectAtIndex(p, o, lugar); M._FPDFFont_Close(f); nuevos.push(o);
    }
    const corre = Math.max(...nuevos.map(o => ext(o, true))) - der, movidos = new Set(cambian);
    for (const { o } of g.letras.slice(fin)) if (o && !movidos.has(o)) { movidos.add(o); M._FPDFPageObj_Transform(o, 1, 0, 0, 1, corre * dx, corre * dy); }
    cambian.forEach(o => quitar(p, o));
    vivos.splice(0, vivos.length, ...nuevos, ...vivos.filter(o => !cambian.has(o)));
    return prestada;
  }

  #letra(n) {
    if (!ttf[n]) throw new Error('La letra todavía se está bajando; intenta de nuevo');
    const p = copiar(ttf[n]), f = M._FPDFText_LoadFont(this.#doc, p, ttf[n].length, 2, 1);
    M._free(p);
    if (!f) throw new Error('No se pudo usar la letra');
    return f;
  }
  #objTexto(fuente, tam, m, c, s) {
    const o = M._FPDFPageObj_CreateTextObj(this.#doc, fuente, tam);
    conTexto(s, q => M._FPDFText_SetText(o, q));
    M._FPDFPageObj_SetFillColor(o, ...c, 255); ponMatriz(o, m);
    return o;
  }

  escribir(i, x, y, s, { tam = 14, tinta = [20, 24, 32], letra = 'Sans-Regular' } = {}) {
    return this.#editar(i, (p, paso) => {
      const f = this.#letra(letra);
      s.split('\n').forEach((l, k) => l && M._FPDFPage_InsertObject(p, this.#objTexto(f, tam, paso.base(x, y + tam * (.9 + 1.3 * k)), tinta, l)));
      M._FPDFFont_Close(f);
    });
  }

  /** Pone una imagen (ImageData) en la zona dada, en puntos de la página. */
  imagen(i, im, z) {
    return this.#editar(i, (p, paso) => {
      const n = im.width * im.height, buf = M._malloc(n * 4), h = mem(), d = im.data;
      for (let k = 0, a = buf; k < n * 4; k += 4, a += 4) { h[a] = d[k + 2]; h[a + 1] = d[k + 1]; h[a + 2] = d[k]; h[a + 3] = d[k + 3]; }
      const b = M._FPDFBitmap_CreateEx(im.width, im.height, 4, buf, im.width * 4), o = M._FPDFPageObj_NewImageObj(this.#doc);
      M._FPDFImageObj_SetBitmap(0, 0, o, b);
      const a = paso.pdf(z.x, z.y + z.h), u = paso.pdf(z.x + z.w, z.y + z.h), v = paso.pdf(z.x, z.y);
      ponMatriz(o, [u[0] - a[0], u[1] - a[1], v[0] - a[0], v[1] - a[1], ...a]);
      M._FPDFPage_InsertObject(p, o); M._FPDFBitmap_Destroy(b); M._free(buf);
    });
  }

  /** Lleva un elemento de su zona a otra: sirve para mover y para cambiar el tamaño. */
  colocar(i, e, z) {
    return this.#editar(i, (p, paso) => {
      const A = e.zona, a = paso.pdf(A.x, A.y), b = paso.pdf(A.x + A.w, A.y + A.h), c = paso.pdf(z.x, z.y), d = paso.pdf(z.x + z.w, z.y + z.h);
      const kx = (d[0] - c[0]) / (b[0] - a[0]), ky = (d[1] - c[1]) / (b[1] - a[1]), todos = objetos(p);
      e.objetos.forEach(k => M._FPDFPageObj_Transform(todos[k], kx, 0, 0, ky, c[0] - kx * a[0], c[1] - ky * a[1]));
    });
  }
  borrar(i, e) { return this.#editar(i, p => { const t = objetos(p); e.objetos.map(k => t[k]).forEach(o => quitar(p, o)); }); }

  resaltar(i, z, c = [255, 221, 87]) {
    return this.#editar(i, (p, paso) => {
      const a = M._FPDFPage_CreateAnnot(p, 9), q = (x, y) => paso.pdf(x, y), [x1, y1, x2, y2] = [z.x, z.y, z.x + z.w, z.y + z.h];
      const pts = [q(x1, y1), q(x2, y1), q(x1, y2), q(x2, y2)].flat();
      M._FPDFAnnot_SetColor(a, 0, ...c, 255);
      con(32, r => {
        const xs = [pts[0], pts[6]].sort((a, b) => a - b), ys = [pts[1], pts[7]].sort((a, b) => a - b);
        [xs[0], ys[1], xs[1], ys[0]].forEach((v, k) => poner(r + 4 * k, v, 'float')); M._FPDFAnnot_SetRect(a, r);
        pts.forEach((v, k) => poner(r + 4 * k, v, 'float')); M._FPDFAnnot_AppendAttachmentPoints(a, r);
      });
      M._FPDFAnnot_SetFlags(a, 4); M._FPDFPage_CloseAnnot(a);
    });
  }
  /** Quita el resaltado que esté bajo ese punto; dice si había alguno. */
  quitarResaltado(i, x, y) {
    const k = this.#pagina(i, (p, paso) => con(16, r => {
      for (let k = M._FPDFPage_GetAnnotCount(p) - 1; k >= 0; k--) {
        const a = M._FPDFPage_GetAnnot(p, k), es = M._FPDFAnnot_GetSubtype(a) === 9; M._FPDFAnnot_GetRect(a, r); M._FPDFPage_CloseAnnot(a);
        const z = paso.ver(f32(r), f32(r + 12), f32(r + 8), f32(r + 4));
        if (es && x >= z.x && x <= z.x + z.w && y >= z.y && y <= z.y + z.h) return k;
      }
      return -1;
    }));
    if (k >= 0) this.#editar(i, p => M._FPDFPage_RemoveAnnot(p, k));
    return k >= 0;
  }

  // ── Páginas ──────────────────────────────────────────────────────
  girar(i) { this.aplicar(() => this.#pagina(i, p => M._FPDFPage_SetRotation(p, (M._FPDFPage_GetRotation(p) + 1) % 4))); }
  quitarPagina(i) { if (this.paginas < 2) throw new Error('El documento necesita al menos una página'); this.aplicar(d => M._FPDFPage_Delete(d, i)); }
  mover(i, a) { this.aplicar(d => con(4, q => { poner(q, i, 'i32'); if (!M._FPDF_MovePages(d, q, 1, a)) throw new Error('No se pudo mover la página'); })); }
  agregarPagina(i) { this.aplicar(d => { const p = M._FPDFPage_New(d, i, 612, 792); M._FPDFPage_GenerateContent(p); M._FPDF_ClosePage(p); }); }
}

/** Pasa entre puntos vistos (desde arriba a la izquierda) y coordenadas del PDF, aunque la página esté girada. */
class Paso {
  constructor(p) {
    const w = M._FPDF_GetPageWidthF(p), h = M._FPDF_GetPageHeightF(p), E = 1000;
    const d = (x, y) => con(16, q => (M._FPDF_DeviceToPage(p, 0, 0, Math.round(w * E), Math.round(h * E), 0, x * E, y * E, q, q + 8), [sacar(q, 'double'), sacar(q + 8, 'double')]));
    const o = d(0, 0), x = d(1000, 0), y = d(0, 1000);
    this.m = [(x[0] - o[0]) / 1000, (x[1] - o[1]) / 1000, (y[0] - o[0]) / 1000, (y[1] - o[1]) / 1000, ...o];
  }
  pdf(x, y) { const m = this.m; return [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]]; }
  al(x, y) { const [a, b, c, d, e, f] = this.m, k = a * d - b * c; x -= e; y -= f; return [(d * x - c * y) / k, (a * y - b * x) / k]; }
  ver(l, b, r, t) { const p = this.al(l, b), q = this.al(r, t); return { x: Math.min(p[0], q[0]), y: Math.min(p[1], q[1]), w: Math.abs(p[0] - q[0]), h: Math.abs(p[1] - q[1]) }; }
  zona(o) { const [l, b, r, t] = limites(o); return this.ver(l, b, r, t); }
  base(x, y) { const m = this.m; return [m[0], m[1], -m[2], -m[3], ...this.pdf(x, y)]; }
}

const objetos = p => Array.from({ length: M._FPDFPage_CountObjects(p) }, (_, k) => M._FPDFPage_GetObject(p, k));
const limites = o => con(16, q => (M._FPDFPageObj_GetBounds(o, q, q + 4, q + 8, q + 12), [0, 4, 8, 12].map(k => f32(q + k))));
const matriz = o => con(24, q => (M._FPDFPageObj_GetMatrix(o, q), [0, 4, 8, 12, 16, 20].map(k => f32(q + k))));
const ponMatriz = (o, m) => con(24, q => { m.forEach((v, k) => poner(q + 4 * k, v, 'float')); M._FPDFPageObj_SetMatrix(o, q); });
const color = o => con(16, q => (M._FPDFPageObj_GetFillColor(o, q, q + 4, q + 8, q + 12), [0, 4, 8].map(k => sacar(q + k, 'i32') & 255)));
const tamVisible = o => { const m = matriz(o); return con(4, q => (M._FPDFTextObj_GetFontSize(o, q), f32(q))) * Math.hypot(m[2], m[3]); };
const quitar = (p, o) => { if (!M._FPDFPage_RemoveObject(p, o)) throw new Error('Este texto está dentro de un gráfico y no se puede cambiar'); M._FPDFPageObj_Destroy(o); };

function serializar(d) {
  trozos = [];
  const ok = con(8, w => { poner(w, 1, 'i32'); poner(w + 4, tablaGuardar, 'i32'); return M._FPDF_SaveAsCopy(d, w, 2 | 8); });
  if (!ok) throw new Error('No se pudo guardar');
  const b = new Uint8Array(trozos.reduce((n, t) => n + t.length, 0)); let n = 0;
  for (const t of trozos) { b.set(t, n); n += t.length; }
  trozos = [];
  return b;
}

function tenir(p, tono) {
  if (tono === 'sepia') for (let i = 0; i < p.length; i += 4) { p[i] = p[i] * 246 / 255; p[i + 1] = p[i + 1] * 236 / 255; p[i + 2] = p[i + 2] * 214 / 255; }
  if (tono !== 'noche') return;
  let luz = 0, n = 0;
  for (let i = 1; i < p.length; i += 148) { luz += p[i]; n++; }
  if (luz < 128 * n) return; // una portada oscura se deja igual
  for (let i = 0; i < p.length; i += 4) {
    const s = 255 - Math.max(p[i], p[i + 1], p[i + 2]) - Math.min(p[i], p[i + 1], p[i + 2]);
    for (let k = 0; k < 3; k++) p[i + k] = 30 + Math.max(0, Math.min(255, p[i + k] + s)) * 200 / 255;
  }
}
