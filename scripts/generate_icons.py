"""
Generates every icon asset Syntax Uninstaller needs for Windows, macOS,
and the web frontend from the transparent 3D master emblem at
`src/assets/icon-master.png`.

Usage:
    python scripts/generate_icons.py
"""

from __future__ import annotations

import os
from PIL import Image


def main() -> None:
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    master_path = os.path.join(root, "src", "assets", "icon-master.png")
    icons_dir = os.path.join(root, "src-tauri", "icons")
    os.makedirs(icons_dir, exist_ok=True)

    master = Image.open(master_path).convert("RGBA")

    outputs = {
        "32x32.png": 32,
        "64x64.png": 64,
        "128x128.png": 128,
        "128x128@2x.png": 256,
        "icon.png": 512,
        "Square30x30Logo.png": 30,
        "Square44x44Logo.png": 44,
        "Square71x71Logo.png": 71,
        "Square89x89Logo.png": 89,
        "Square107x107Logo.png": 107,
        "Square142x142Logo.png": 142,
        "Square150x150Logo.png": 150,
        "Square284x284Logo.png": 284,
        "Square310x310Logo.png": 310,
        "StoreLogo.png": 50,
    }

    for name, px in outputs.items():
        master.resize((px, px), Image.LANCZOS).save(os.path.join(icons_dir, name), optimize=True)

    master.save(
        os.path.join(icons_dir, "icon.ico"),
        format="ICO",
        sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)],
    )

    master.resize((512, 512), Image.LANCZOS).save(
        os.path.join(root, "public", "logo.png"), optimize=True
    )

    print(f"Wrote {len(outputs) + 2} transparent 3D icon files from {master_path}")


if __name__ == "__main__":
    main()
