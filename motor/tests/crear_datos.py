"""Crea los PDF de prueba. Uso: python3 motor/tests/crear_datos.py (necesita reportlab y pillow)."""
import io, os
from PIL import Image, ImageDraw
from reportlab.lib.utils import ImageReader
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.ttfonts import TTFont
from reportlab.pdfgen import canvas

aqui = os.path.dirname(os.path.abspath(__file__))
fuentes = os.path.join(aqui, "..", "fuentes")
pdfmetrics.registerFont(TTFont("Serif", os.path.join(fuentes, "LiberationSerif-Regular.ttf")))
pdfmetrics.registerFont(TTFont("SerifB", os.path.join(fuentes, "LiberationSerif-Bold.ttf")))

c = canvas.Canvas(os.path.join(aqui, "datos", "carta.pdf"), pagesize=(612, 792), invariant=1)
c.setTitle("Carta de prueba"); c.setAuthor("Folio")
c.bookmarkPage("uno"); c.addOutlineEntry("Primera sección", "uno", 0)
c.setFont("SerifB", 22); c.drawString(72, 700, "Informe de la cosecha")
c.setFont("Serif", 12)
c.drawString(72, 660, "El café de la finca llegó el martes con buena humedad.")
c.drawString(72, 644, "Cada saco pesa sesenta kilos y se guarda en la bodega.")
t = c.beginText(72, 610); t.setFont("Serif", 12); t.textOut("Total: "); t.setFont("SerifB", 12); t.textOut("1200"); t.setFont("Serif", 12); t.textOut(" pesos por kilo"); c.drawText(t)
im = Image.new("RGB", (200, 100), (200, 40, 40)); ImageDraw.Draw(im).ellipse((60, 10, 140, 90), fill=(255, 220, 80))
c.drawImage(ImageReader(im), 72, 450, 200, 100)
c.linkURL("https://example.com", (72, 400, 200, 420)); c.setFont("Helvetica", 12); c.drawString(72, 405, "Visita example.com")
c.showPage()
c.bookmarkPage("dos"); c.addOutlineEntry("Segunda sección", "dos", 0)
c.setPageRotation(90); c.setFont("Serif", 14); c.drawString(100, 500, "Página girada con texto"); c.showPage()
c.setPageRotation(0); c.setFont("Serif", 12); c.drawString(72, 740, "Formulario")
f = c.acroForm
f.textfield(name="nombre", tooltip="Nombre completo", x=72, y=690, width=250, height=22, value="")
f.checkbox(name="acepto", tooltip="Acepto", x=72, y=650, size=18, checked=False)
f.choice(name="tueste", tooltip="Tueste", x=72, y=610, width=120, height=22, options=["Claro", "Medio", "Oscuro"], value="Claro")
c.showPage(); c.save()

# Página escaneada: solo una imagen, sin texto.
from PIL import ImageFont
im = Image.new("L", (1275, 1650), 250); d = ImageDraw.Draw(im)
f = ImageFont.truetype(os.path.join(fuentes, "LiberationSerif-Regular.ttf"), 44)
for i, s in enumerate(["Contrato de arrendamiento", "El señor Muñoz recibe la habitación", "el primer día del año, en buen estado."]):
    d.text((150, 200 + i * 80), s, font=f, fill=20)
im.convert("RGB").save(os.path.join(aqui, "datos", "escaneado.pdf"), resolution=150, quality=60)
