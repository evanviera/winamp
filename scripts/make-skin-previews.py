"""Render each bundled Classic skin's 275 x 116 preview using FFmpeg."""

import json
from pathlib import Path, PurePosixPath
import struct
import subprocess
from tempfile import TemporaryDirectory
from zipfile import ZipFile

SKINS = Path(__file__).resolve().parents[1] / "frontend" / "skins"
SHEET_CROPS = (
    # sheet, left and top in the sheet, width and height, left and top on the face
    ("titlebar", 27, 0, 275, 14, 0, 0),
    ("posbar", 0, 0, 248, 10, 16, 72),
    ("posbar", 248, 0, 29, 10, 56, 72),
    ("volume", 0, 270, 68, 13, 107, 57),
    ("volume", 15, 422, 14, 11, 145, 58),
    ("shufrep", 23, 61, 23, 12, 242, 58),
    ("shufrep", 28, 0, 47, 15, 164, 89),
    ("shufrep", 0, 0, 28, 15, 210, 89),
    ("cbuttons", 0, 0, 114, 18, 16, 88),
    ("cbuttons", 114, 0, 22, 16, 136, 89),
    ("playpaus", 0, 0, 9, 9, 24, 28),
)


def render(skin_id):
    with ZipFile(SKINS / f"{skin_id}.wsz") as archive, TemporaryDirectory() as scratch:
        sheets = {
            PurePosixPath(name.replace("\\", "/")).stem.lower(): archive.read(name)
            for name in archive.namelist()
            if name.lower().endswith(".bmp")
        }
        command = ["ffmpeg", "-v", "error", "-y", "-filter_complex_threads", "1"]
        effects = ["[0:v]format=rgba,crop=275:116:0:0[face0]"]
        inputs = []

        def add_input(sheet):
            path = Path(scratch) / f"{len(inputs)}.bmp"
            path.write_bytes(sheets[sheet])
            command.extend(["-i", str(path)])
            inputs.append(sheet)
            return len(inputs) - 1

        add_input("main")
        face = 0
        for sheet, x, y, width, height, left, top in SHEET_CROPS:
            if sheet not in sheets:
                continue
            bmp_width, bmp_height = struct.unpack_from("<ii", sheets[sheet], 18)
            if x + width > bmp_width or y + height > abs(bmp_height):
                continue
            source = add_input(sheet)
            effects.extend([
                f"[{source}:v]format=rgba,crop={width}:{height}:{x}:{y}[piece{face}]",
                f"[face{face}][piece{face}]overlay={left}:{top}:format=rgb[face{face + 1}]",
            ])
            face += 1
        command.extend([
            "-filter_complex", ";".join(effects), "-map", f"[face{face}]", "-frames:v", "1",
            str(SKINS / f"{skin_id}.png"),
        ])
        subprocess.run(command, check=True)


if __name__ == "__main__":
    for skin in json.loads((SKINS / "catalog.json").read_text()):
        render(skin["id"])
