"""Animiertes GIF für die README aus den Screenshots (docs/screenshots/*.png):
blendet zwischen den Looks (dunkel, hell, Taskleistenfarbe, Einstellungen) über.

Braucht Pillow:  python -m pip install pillow
Aufruf aus dem Projektordner:  python tools/readme/make-tour-gif.py
"""

from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
SHOTS = ROOT / "docs" / "screenshots"
ORDER = [
    "panel-dark-de",
    "panel-taskbar-de",
    "panel-light-en",
    "panel-taskbar-teal",
    "settings-dark-en",
]
SIZE = (380, 600)  # Originalgröße des Panels; die Screenshots sind doppelt so groß
HOLD_MS = 1800  # so lange steht jedes Bild
FADE_STEPS = 6  # Zwischenbilder pro Überblendung
FADE_MS = 60


def load(name: str) -> Image.Image:
    image = Image.open(SHOTS / f"{name}.png").convert("RGB")
    return image.resize(SIZE, Image.Resampling.LANCZOS)


def main() -> None:
    images = [load(name) for name in ORDER]
    frames, durations = [], []
    for index, image in enumerate(images):
        frames.append(image)
        durations.append(HOLD_MS)
        following = images[(index + 1) % len(images)]
        for step in range(1, FADE_STEPS + 1):
            frames.append(Image.blend(image, following, step / (FADE_STEPS + 1)))
            durations.append(FADE_MS)

    # Gemeinsame Palette aus allen Bildern, damit die Farben nicht flackern.
    sheet = Image.new("RGB", (SIZE[0], SIZE[1] * len(images)))
    for index, image in enumerate(images):
        sheet.paste(image, (0, SIZE[1] * index))
    palette = sheet.quantize(colors=255, method=Image.Quantize.MEDIANCUT)
    quantized = [frame.quantize(palette=palette, dither=Image.Dither.NONE) for frame in frames]

    out = SHOTS / "panel-tour.gif"
    quantized[0].save(
        out,
        save_all=True,
        append_images=quantized[1:],
        duration=durations,
        loop=0,
        optimize=True,
        disposal=1,
    )
    print(f"{out} ({out.stat().st_size // 1024} KB, {len(frames)} Bilder)")


if __name__ == "__main__":
    main()
