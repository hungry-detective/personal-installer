"""Draws the Vibetool icon: indigo-violet rounded tile, white down-arrow into a tray."""
from PIL import Image, ImageDraw
import os
here = os.path.dirname(os.path.abspath(__file__))
S = 1024
def tile():
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    grad = Image.new("RGBA", (S, S))
    gp = grad.load()
    a, b = (99, 102, 241), (168, 85, 247)
    for y in range(S):
        for x in range(S):
            t = (x + y) / (2 * S)
            gp[x, y] = tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3)) + (255,)
    mask = Image.new("L", (S, S), 0)
    ImageDraw.Draw(mask).rounded_rectangle((40, 40, S - 40, S - 40), radius=230, fill=255)
    img.paste(grad, (0, 0), mask)
    d = ImageDraw.Draw(img)
    w = 86
    # arrow shaft + head
    d.rounded_rectangle((S/2 - w/2, 230, S/2 + w/2, 600), radius=w/2, fill="white")
    d.line([(S/2 - 190, 440), (S/2, 630)], fill="white", width=w, joint="curve")
    d.line([(S/2 + 190, 440), (S/2, 630)], fill="white", width=w, joint="curve")
    for p in [(S/2 - 190, 440), (S/2 + 190, 440), (S/2, 630)]:
        d.ellipse((p[0]-w/2, p[1]-w/2, p[0]+w/2, p[1]+w/2), fill="white")
    # tray
    d.line([(270, 640), (270, 770), (S - 270, 770), (S - 270, 640)], fill="white", width=w, joint="curve")
    for p in [(270, 640), (S-270, 640), (270, 770), (S-270, 770)]:
        d.ellipse((p[0]-w/2, p[1]-w/2, p[0]+w/2, p[1]+w/2), fill="white")
    return img
img = tile()
img.save(os.path.join(here, "icon.ico"), sizes=[(16,16),(24,24),(32,32),(48,48),(64,64),(128,128),(256,256)])
img.resize((256, 256), Image.LANCZOS).save(os.path.join(here, "icon.png"))
small = img.resize((64, 64), Image.LANCZOS)
open(os.path.join(here, "icon_64.rgba"), "wb").write(small.tobytes())
print("ok")
