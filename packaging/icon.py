"""Draws the application icon (original artwork): a snow peak and a playhead. Run from the repository root."""
from PIL import Image, ImageDraw

S = 2048
grad = Image.new("RGBA", (1, S))
for y in range(S):
    t = y / S
    grad.putpixel((0, y), (int(24 + 36 * t), int(38 + 40 * t), int(78 + 78 * t), 255))
img = grad.resize((S, S))
d = ImageDraw.Draw(img)
d.polygon([(80, 1700), (720, 820), (900, 1030), (1150, 640), (1968, 1700)], fill=(214, 225, 242, 255))
d.polygon([(1150, 640), (1968, 1700), (1330, 1700)], fill=(150, 170, 205, 255))
d.polygon([(720, 820), (900, 1030), (1050, 1700), (620, 1700)], fill=(170, 188, 220, 255))
d.rectangle([0, 1700, S, S], fill=(20, 28, 52, 255))
d.rectangle([1130, 190, 1170, 1900], fill=(235, 82, 70, 255))
d.polygon([(1030, 180), (1270, 180), (1270, 300), (1150, 420), (1030, 300)], fill=(235, 82, 70, 255))
mask = Image.new("L", (S, S), 0)
ImageDraw.Draw(mask).rounded_rectangle([96, 96, S - 96, S - 96], radius=420, fill=255)
img.putalpha(mask)
icon = img.resize((1024, 1024), Image.LANCZOS)
icon.save("assets/icon.png")
icon.resize((256, 256), Image.LANCZOS).save("assets/icon-256.png")
icon.save("assets/icon.ico", sizes=[(n, n) for n in (16, 24, 32, 48, 64, 128, 256)])
icon.save("assets/icon.icns")
