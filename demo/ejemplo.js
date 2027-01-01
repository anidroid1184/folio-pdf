// Documento inventado, armado en el momento con el propio motor.
import { Documento } from './motor.js';

function paisaje(w, h, sol = true) {
  const c = document.createElement('canvas'); c.width = w; c.height = h; const g = c.getContext('2d');
  const s = g.createLinearGradient(0, 0, 0, h); s.addColorStop(0, '#123c3a'); s.addColorStop(1, '#7aa37c'); g.fillStyle = s; g.fillRect(0, 0, w, h);
  if (sol) { g.fillStyle = '#fae2a0'; g.beginPath(); g.arc(w * .76, h * .24, Math.min(w, h) * .12, 0, 7); g.fill(); }
  ['#467860', '#33634f', '#22493e', '#10342c'].forEach((t, k) => {
    g.fillStyle = t; g.beginPath(); g.moveTo(0, h);
    for (let x = 0; x <= w; x += 4) g.lineTo(x, h * (.46 + .14 * k) + Math.sin(x / w * (5 + 5 * k) + k * 2) * h * .045 + Math.sin(x / w * (11 + 7 * k)) * h * .015);
    g.lineTo(w, h); g.fill();
  });
  return g.getImageData(0, 0, w, h);
}

export function ejemplo() {
  const d = Documento.nuevo(), verde = [16, 52, 44], negro = [28, 31, 38], blanco = [255, 255, 255];
  const t = (i, x, y, s, tam, tinta, letra = 'Serif-Regular') => d.escribir(i, x, y, s, { tam, tinta, letra });
  d.imagen(0, paisaje(900, 1165), { x: 0, y: 0, w: 612, h: 792 });
  t(0, 52, 90, 'Guía del café\nde altura', 42, blanco, 'Serif-Bold');
  t(0, 54, 212, 'Del árbol a la taza', 17, blanco);
  t(0, 54, 735, 'Equipo Ladera', 12, blanco);
  d.agregarPagina(1);
  t(1, 66, 60, 'El origen del sabor', 24, verde, 'Serif-Bold');
  t(1, 66, 104, 'El café de altura madura despacio. Entre los 1.600 y los 2.000 metros\nlas noches frías frenan el crecimiento del grano, y ese tiempo extra\nconcentra azúcares y acidez en la semilla.', 14, negro);
  d.imagen(1, paisaje(960, 420), { x: 66, y: 182, w: 480, h: 210 });
  t(1, 66, 416, 'Una misma variedad cambia por completo según la ladera donde crece.\nEl suelo volcánico aporta minerales, la sombra regula la temperatura\ny la lluvia decide cuándo florece la planta.', 14, negro);
  t(1, 66, 500, 'La cosecha', 24, verde, 'Serif-Bold');
  t(1, 66, 544, 'Recoger solo los granos maduros es la decisión que más pesa en la taza.\nLas familias recolectoras hacen hasta cinco pasadas por el mismo árbol.', 14, negro);
  d.agregarPagina(2);
  t(2, 66, 60, 'Pedido de muestra', 24, verde, 'Serif-Bold');
  t(2, 66, 112, 'Nombre:  Juana Ríos\nFinca:  La Esperanza\nCantidad:  2 libras, tueste medio', 15, negro);
  t(2, 66, 200, 'Con mi firma confirmo que los datos son correctos.', 14, negro);
  t(2, 66, 330, '_______________________________', 14, negro);
  t(2, 66, 352, 'Firma', 13, negro);
  d.atras = [];
  return d;
}
