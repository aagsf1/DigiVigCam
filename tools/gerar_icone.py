"""Desenha assets/icon.ico (precisa do Pillow). Uso: python3 tools/gerar_icone.py"""
from PIL import Image, ImageDraw

N = 1024
im = Image.new("RGBA", (N, N))
d = ImageDraw.Draw(im)
d.rounded_rectangle((32, 32, 992, 992), 210, fill="#12363a")
# Corpo da câmera, suporte e lente.
d.rounded_rectangle((180, 310, 760, 620), 90, fill="#e8edef")
d.polygon([(740, 390), (860, 330), (860, 600), (740, 540)], fill="#e8edef")
d.rectangle((420, 600, 500, 770), fill="#e8edef")
d.rounded_rectangle((300, 750, 620, 820), 35, fill="#e8edef")
d.ellipse((250, 365, 450, 565), fill="#12363a")
d.ellipse((300, 415, 400, 515), fill="#5cc3b0")
d.ellipse((620, 385, 680, 445), fill="#e2574c")
im.resize((256, 256), Image.LANCZOS).save("assets/icon.ico", sizes=[(s, s) for s in (16, 20, 24, 32, 40, 48, 64, 128, 256)])
