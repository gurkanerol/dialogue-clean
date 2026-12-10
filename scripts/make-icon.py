"""Dialogue Clean app icon: waveform bars on dark rounded square."""
from PIL import Image, ImageDraw

SIZE = 1024
img = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
d = ImageDraw.Draw(img)
d.rounded_rectangle([48, 48, SIZE - 48, SIZE - 48], radius=180, fill=(20, 24, 26, 255))
d.rounded_rectangle([48, 48, SIZE - 48, SIZE - 48], radius=180, outline=(216, 196, 106, 255), width=10)

bars = [
    (210, 300, (216, 196, 106)),
    (330, 470, (216, 196, 106)),
    (450, 640, (216, 196, 106)),
    (570, 420, (127, 211, 166)),
    (690, 560, (127, 211, 166)),
    (810, 340, (127, 211, 166)),
]
w = 58
for x, h, color in bars:
    y0 = SIZE // 2 - h // 2
    y1 = SIZE // 2 + h // 2
    d.rounded_rectangle([x - w // 2, y0, x + w // 2, y1], radius=w // 2, fill=color + (255,))

import os
os.makedirs("src-tauri/icons", exist_ok=True)
img.save("src-tauri/icons/icon.png")
img.save("src-tauri/icons/icon.ico", sizes=[(256, 256), (128, 128), (64, 64), (48, 48), (32, 32), (16, 16)])
print("icons written")
