#!/usr/bin/env python3
"""Cap Rig v1 pack builder.

Turns either raw raster PNG layers (with optional chroma-key / white-matte
de-fringing) or full-canvas SVG layers into a pixel-aligned Cap Rig v1
character pack (`rig.json` + tightly cropped RGBA `parts/*.png`).
"""

from __future__ import annotations

import argparse
import json
import math
import subprocess
import tempfile
from pathlib import Path
from PIL import Image


def remove_matte(img: Image.Image, mode: str) -> Image.Image:
    rgba = img.convert("RGBA")
    if mode == "none":
        return rgba
    pixels = rgba.load()
    w, h = rgba.size
    for y in range(h):
        for x in range(w):
            r, g, b, a = pixels[x, y]
            if a == 0:
                continue
            if mode == "green":
                spill = g - max(r, b)
                if g > 140 and spill > 35:
                    alpha = max(0, min(255, int((90 - spill) * 4.5)))
                    new_g = min(g, max(r, b))
                    pixels[x, y] = (r, new_g, b, min(a, alpha))
                elif spill > 10:
                    pixels[x, y] = (r, max(r, b), b, a)
            elif mode == "white":
                lum = (r + g + b) / 3.0
                sat = max(r, g, b) - min(r, g, b)
                if lum > 240 and sat < 18:
                    alpha = max(0, min(255, int((252 - lum) * 20)))
                    pixels[x, y] = (r, g, b, min(a, alpha))
    return rgba


def tight_crop(img: Image.Image, pad: int, alpha_threshold: int = 2) -> tuple[Image.Image, list[int]]:
    w, h = img.size
    alpha = img.getchannel("A")
    mask = alpha.point(lambda p: 255 if p >= alpha_threshold else 0)
    bbox = mask.getbbox()
    if bbox is None:
        cropped = Image.new("RGBA", (4, 4), (0, 0, 0, 0))
        return cropped, [0, 0, 4, 4]
    x0 = max(0, bbox[0] - pad)
    y0 = max(0, bbox[1] - pad)
    x1 = min(w, bbox[2] + pad)
    y1 = min(h, bbox[3] + pad)
    cropped = img.crop((x0, y0, x1, y1))
    return cropped, [x0, y0, x1 - x0, y1 - y0]


def rasterize_svg(svg_path: Path, width: int, height: int, out_png: Path) -> None:
    subprocess.run(
        [
            "rsvg-convert",
            "-w",
            str(width),
            "-h",
            str(height),
            "-o",
            str(out_png),
            str(svg_path),
        ],
        check=True,
    )


def build_pack(recipe_path: Path, input_dir: Path, out_dir: Path, matte: str, pad: int) -> None:
    recipe = json.loads(recipe_path.read_text(encoding="utf-8"))
    canvas_w = int(recipe["canvas"]["width"])
    canvas_h = int(recipe["canvas"]["height"])
    parts_out = out_dir / "parts"
    parts_out.mkdir(parents=True, exist_ok=True)

    manifest_parts = []
    with tempfile.TemporaryDirectory() as tmp:
        tmp_dir = Path(tmp)
        for part in recipe["parts"]:
            pid = part["id"]
            src_name = part.get("sourceFile", f"{pid}.png")
            src_path = input_dir / src_name
            if not src_path.exists():
                svg_candidate = input_dir / f"{pid}.svg"
                if svg_candidate.exists():
                    src_path = svg_candidate
                else:
                    raise FileNotFoundError(f"Missing layer source for part '{pid}': {src_path}")

            if src_path.suffix.lower() == ".svg":
                tmp_png = tmp_dir / f"{pid}.png"
                rasterize_svg(src_path, canvas_w, canvas_h, tmp_png)
                img = Image.open(tmp_png).convert("RGBA")
            else:
                img = Image.open(src_path).convert("RGBA")
                if img.size != (canvas_w, canvas_h):
                    img = img.resize((canvas_w, canvas_h), Image.Resampling.LANCZOS)

            cleaned = remove_matte(img, part.get("matte", matte))
            cropped, bounds = tight_crop(cleaned, pad=pad)
            rel_src = f"parts/{pid}.png"
            cropped.save(out_dir / rel_src, format="PNG", optimize=True)

            bx, by, bw, bh = bounds
            default_pivot = [
                round((bx + bw * 0.5) / canvas_w, 6),
                round((by + bh * 0.5) / canvas_h, 6),
            ]
            entry = {
                "id": pid,
                "role": part["role"],
                "src": rel_src,
                "zIndex": int(part["zIndex"]),
                "bounds": bounds,
                "pivot": part.get("pivot", default_pivot),
                "mesh": part.get("mesh", [8, 8]),
                "parallax": part.get("parallax", [0.0, 0.0]),
                "opacity": float(part.get("opacity", 1.0)),
                "overBangsAlpha": float(part.get("overBangsAlpha", 0.0)),
                "anchorTop": bool(part.get("anchorTop", True)),
                "headAttached": bool(part.get("headAttached", True)),
            }
            if part.get("clipBy"):
                entry["clipBy"] = part["clipBy"]
            if part.get("physicsChain"):
                entry["physicsChain"] = part["physicsChain"]
            manifest_parts.append(entry)

    manifest = {
        "schemaVersion": 1,
        "id": recipe["id"],
        "name": recipe["name"],
        "nameZh": recipe.get("nameZh"),
        "canvas": {"width": canvas_w, "height": canvas_h},
        "pivots": recipe["pivots"],
        "framing": recipe.get(
            "framing",
            {
                "bubble": [0.15, 0.05, 0.70, 0.70],
                "split": [0.04, 0.02, 0.92, 0.96],
            },
        ),
        "backdrop": recipe.get("backdrop", [243, 239, 233, 255]),
        "physics": recipe.get("physics", []),
        "parts": manifest_parts,
    }
    (out_dir / "rig.json").write_text(
        json.dumps(manifest, indent=2, ensure_ascii=False) + "\n",
        encoding="utf-8",
    )
    print(f"Built Cap Rig v1 pack '{manifest['id']}' ({len(manifest_parts)} parts) -> {out_dir}")


def main() -> None:
    parser = argparse.ArgumentParser(description="Build a Cap Rig v1 avatar pack")
    parser.add_argument("--recipe", type=Path, required=True)
    parser.add_argument("--input-dir", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--matte", choices=["none", "green", "white"], default="none")
    parser.add_argument("--pad", type=int, default=4)
    args = parser.parse_args()
    build_pack(args.recipe, args.input_dir, args.out, args.matte, args.pad)


if __name__ == "__main__":
    main()
