#!/usr/bin/env python3
"""Portrait-to-Cap-Rig-v1 automated 2.5D decomposer.

Supports two workflows:
  1. `anime-pair`: a gflow/Nano-Banana master portrait + pixel-aligned expression plate
     (closed happy eyes + open speaking mouth).
  2. `repo-persona`: an existing transparent cutout portrait (e.g. `hanfu-smile.webp`)
     + an open-mouth reference photo (`blazer-surprise.webp` / `sweater-surprise.webp`),
     using Apple Vision landmarks to transfer the real open mouth and synthesize
     skin-matched closed eyelids.
"""

from __future__ import annotations

import argparse
import json
import subprocess
from collections import deque
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw, ImageFilter

CANVAS = 896


def load_on_square_canvas(path: Path, size: int = CANVAS, top_pad_ratio: float = 0.03) -> Image.Image:
    im = Image.open(path).convert("RGBA")
    w, h = im.size
    if w == h:
        return im.resize((size, size), Image.Resampling.LANCZOS)
    target_h = int(round(size * (1.0 - top_pad_ratio)))
    scale = min(size / w, target_h / h)
    nw = max(1, int(round(w * scale)))
    nh = max(1, int(round(h * scale)))
    resized = im.resize((nw, nh), Image.Resampling.LANCZOS)
    canvas = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    ox = (size - nw) // 2
    oy = size - nh
    canvas.paste(resized, (ox, oy), resized)
    return canvas


def remove_white_bg_floodfill(im: Image.Image, threshold: int = 232) -> Image.Image:
    arr = np.array(im, dtype=np.uint8)
    h, w, _ = arr.shape
    if arr[:, :, 3].min() < 200:
        return im

    rgb = arr[:, :, :3].astype(np.int16)
    is_white = (
        (rgb[:, :, 0] >= threshold)
        & (rgb[:, :, 1] >= threshold)
        & (rgb[:, :, 2] >= threshold)
        & ((rgb.max(axis=2) - rgb.min(axis=2)) <= 22)
    )
    bg = np.zeros((h, w), dtype=bool)
    q: deque[tuple[int, int]] = deque()
    for x in range(w):
        if is_white[0, x] and not bg[0, x]:
            bg[0, x] = True
            q.append((0, x))
        if is_white[h - 1, x] and not bg[h - 1, x]:
            bg[h - 1, x] = True
            q.append((h - 1, x))
    for y in range(h):
        if is_white[y, 0] and not bg[y, 0]:
            bg[y, 0] = True
            q.append((y, 0))
        if is_white[y, w - 1] and not bg[y, w - 1]:
            bg[y, w - 1] = True
            q.append((y, w - 1))

    while q:
        cy, cx = q.popleft()
        for ny, nx in ((cy - 1, cx), (cy + 1, cx), (cy, cx - 1), (cy, cx + 1)):
            if 0 <= ny < h and 0 <= nx < w and not bg[ny, nx] and is_white[ny, nx]:
                bg[ny, nx] = True
                q.append((ny, nx))

    alpha = np.where(bg, 0, 255).astype(np.uint8)
    alpha_im = Image.fromarray(alpha, mode="L").filter(ImageFilter.GaussianBlur(radius=0.8))
    alpha_arr = np.array(alpha_im, dtype=np.float32) / 255.0
    alpha_arr = np.clip((alpha_arr - 0.12) / 0.88, 0.0, 1.0)
    out = arr.copy()
    edge = (alpha_arr > 0.01) & (alpha_arr < 0.98)
    for c in range(3):
        ch = out[:, :, c].astype(np.float32)
        defringe = np.clip((ch - 255.0 * (1.0 - alpha_arr)) / np.maximum(alpha_arr, 0.25), 0.0, 255.0)
        out[:, :, c] = np.where(edge, defringe, ch).astype(np.uint8)
    out[:, :, 3] = np.round(alpha_arr * 255.0).astype(np.uint8)
    return Image.fromarray(out, mode="RGBA")


def align_expression(master: Image.Image, expr: Image.Image) -> Image.Image:
    m_gray = np.array(master.convert("L"), dtype=np.float32)
    e_gray = np.array(expr.convert("L"), dtype=np.float32)
    m_alpha = np.array(master.getchannel("A"), dtype=np.float32) > 200
    h, w = m_gray.shape
    mask = m_alpha.copy()
    mask[int(h * 0.30) : int(h * 0.62), int(w * 0.34) : int(w * 0.66)] = False
    if mask.sum() < 5000:
        mask = m_alpha

    best_shift = (0, 0)
    best_score = float("inf")
    for dy in range(-18, 19, 2):
        for dx in range(-18, 19, 2):
            y0m, y1m = max(0, -dy), min(h, h - dy)
            x0m, x1m = max(0, -dx), min(w, w - dx)
            y0e, y1e = max(0, dy), min(h, h + dy)
            x0e, x1e = max(0, dx), min(w, w + dx)
            sub_mask = mask[y0m:y1m, x0m:x1m]
            if sub_mask.sum() < 1000:
                continue
            diff = np.abs(m_gray[y0m:y1m, x0m:x1m] - e_gray[y0e:y1e, x0e:x1e])[sub_mask].mean()
            if diff < best_score:
                best_score = diff
                best_shift = (dx, dy)

    bx, by = best_shift
    for dy in range(by - 2, by + 3):
        for dx in range(bx - 2, bx + 3):
            y0m, y1m = max(0, -dy), min(h, h - dy)
            x0m, x1m = max(0, -dx), min(w, w - dx)
            y0e, y1e = max(0, dy), min(h, h + dy)
            x0e, x1e = max(0, dx), min(w, w + dx)
            sub_mask = mask[y0m:y1m, x0m:x1m]
            if sub_mask.sum() < 1000:
                continue
            diff = np.abs(m_gray[y0m:y1m, x0m:x1m] - e_gray[y0e:y1e, x0e:x1e])[sub_mask].mean()
            if diff < best_score:
                best_score = diff
                best_shift = (dx, dy)

    dx, dy = best_shift
    aligned = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    aligned.paste(expr, (-dx, -dy))
    print(f"  Aligned expr shift=({-dx}, {-dy}), L1={best_score:.2f}")
    return aligned


def detect_vision_landmarks(im: Image.Image, tmp_dir: Path, tag: str) -> dict | None:
    tmp_path = tmp_dir / f"_tmp_{tag}.png"
    im.save(tmp_path)
    swift_script = Path(__file__).resolve().parent / "detect_face.swift"
    res = subprocess.run(
        ["swift", str(swift_script), str(tmp_path)],
        capture_output=True,
        text=True,
        check=True,
    )
    tmp_path.unlink(missing_ok=True)
    data = json.loads(res.stdout)
    return data if data.get("found") else None


def box_from_pts(pts: list[list[float]], pad_x: float, pad_y: float) -> list[float]:
    xs = [p[0] for p in pts]
    ys = [p[1] for p in pts]
    cx = (min(xs) + max(xs)) * 0.5
    cy = (min(ys) + max(ys)) * 0.5
    rw = max((max(xs) - min(xs)) * pad_x, 22.0)
    rh = max((max(ys) - min(ys)) * pad_y, 16.0)
    return [cx, cy, rw, rh]


def detect_anchors(master: Image.Image, expr: Image.Image | None, vision: dict | None) -> dict:
    w, h = master.size
    if vision and vision.get("leftEye") and vision.get("rightEye") and vision.get("outerLips"):
        el_pts = vision["leftEye"]
        er_pts = vision["rightEye"]
        el = box_from_pts(el_pts, 0.85, 1.35)
        er = box_from_pts(er_pts, 0.85, 1.35)
        if el[0] > er[0]:
            el, er = er, el
            el_pts, er_pts = er_pts, el_pts
        mouth = box_from_pts(vision["outerLips"], 0.84, 1.55)
        contour = vision.get("faceContour", [])
        chin_y = max((p[1] for p in contour), default=mouth[1] + 82.0)
        head_cx = (el[0] + er[0]) * 0.5
        head_cy = (el[1] + chin_y) * 0.5
        neck_y = chin_y + 38.0
        jaw_half_w = (
            max((max(p[0] for p in contour) - min(p[0] for p in contour)) * 0.52, 110.0)
            if contour
            else 125.0
        )
        return {
            "eye_l": el,
            "eye_r": er,
            "eye_l_pts": el_pts,
            "eye_r_pts": er_pts,
            "mouth": mouth,
            "head": [head_cx, head_cy],
            "neck": [head_cx, neck_y],
            "chin_y": chin_y,
            "jaw_half_w": jaw_half_w,
        }

    assert expr is not None
    m = np.array(master, dtype=np.float32)
    e = np.array(expr, dtype=np.float32)
    diff = np.abs(m[:, :, :3] - e[:, :, :3]).mean(axis=2)
    valid = (m[:, :, 3] > 200) & (e[:, :, 3] > 200)
    diff = np.where(valid, diff, 0.0)

    def hotspot(x0: float, x1: float, y0: float, y1: float, default: list[float]) -> list[float]:
        ix0, ix1 = int(w * x0), int(w * x1)
        iy0, iy1 = int(h * y0), int(h * y1)
        sub = diff[iy0:iy1, ix0:ix1]
        thresh = max(float(sub.max()) * 0.25, 14.0)
        ys, xs = np.where(sub >= thresh)
        if len(xs) < 25:
            return default
        cx = ix0 + float(np.median(xs))
        cy = iy0 + float(np.median(ys))
        rw = max(min(float(np.percentile(xs, 95) - np.percentile(xs, 5)) * 0.68, 72.0), 36.0)
        rh = max(min(float(np.percentile(ys, 95) - np.percentile(ys, 5)) * 0.65, 58.0), 28.0)
        return [cx, cy, rw, rh]

    eye_l = hotspot(0.28, 0.49, 0.30, 0.54, [w * 0.40, h * 0.43, 60.0, 48.0])
    eye_r = hotspot(0.51, 0.72, 0.30, 0.54, [w * 0.60, h * 0.43, 60.0, 48.0])
    eye_y = (eye_l[1] + eye_r[1]) * 0.5
    eye_l[1] = eye_y
    eye_r[1] = eye_y
    mouth_y0 = min(0.50, (eye_y + 52.0) / h)
    mouth = hotspot(0.38, 0.62, mouth_y0, 0.64, [w * 0.50, eye_y + 92.0, 52.0, 40.0])
    head_cx = (eye_l[0] + eye_r[0]) * 0.5
    chin_y = mouth[1] + max(mouth[3] * 1.42, 68.0)
    return {
        "eye_l": eye_l,
        "eye_r": eye_r,
        "mouth": mouth,
        "head": [head_cx, (eye_y + chin_y) * 0.48],
        "neck": [head_cx, chin_y + 38.0],
        "chin_y": chin_y,
        "jaw_half_w": abs(eye_r[0] - eye_l[0]) * 0.92,
    }


def make_ellipse_patch(
    master: Image.Image,
    expr: Image.Image,
    center: list[float],
    rx: float,
    ry: float,
    color_match: bool = True,
) -> Image.Image:
    w, h = master.size
    cx, cy = center
    yy, xx = np.mgrid[0:h, 0:w]
    dist = np.sqrt(((xx - cx) / max(rx, 1.0)) ** 2 + ((yy - cy) / max(ry, 1.0)) ** 2)
    alpha = np.clip((1.0 - dist) / 0.38, 0.0, 1.0)
    alpha = alpha * alpha * (3.0 - 2.0 * alpha)

    m_arr = np.array(master, dtype=np.float32)
    e_arr = np.array(expr, dtype=np.float32)
    out = e_arr.copy()

    if color_match:
        ring = (dist >= 0.72) & (dist <= 1.05) & (m_arr[:, :, 3] > 200) & (e_arr[:, :, 3] > 200)
        if ring.sum() > 40:
            for c in range(3):
                delta = float(np.median(m_arr[:, :, c][ring] - e_arr[:, :, c][ring]))
                delta = max(-22.0, min(22.0, delta))
                out[:, :, c] = np.clip(out[:, :, c] + delta, 0.0, 255.0)

    out[:, :, 3] = np.round(np.minimum(m_arr[:, :, 3], e_arr[:, :, 3]) * alpha)
    return Image.fromarray(out.astype(np.uint8), mode="RGBA")


def synthesize_closed_eyelid(master: Image.Image, eye_box: list[float], eye_pts: list[list[float]]) -> Image.Image:
    """Synthesizes a soft photographic closed eyelid directly from the subject's own upper-lid skin."""
    w, h = master.size
    m_arr = np.array(master, dtype=np.float32)
    cx, cy, rx, ry = eye_box
    xs = [p[0] for p in eye_pts]
    ys = [p[1] for p in eye_pts]
    eye_w = max(max(xs) - min(xs), 26.0)
    eye_h = max(max(ys) - min(ys), 10.0)

    # Sample upper lid skin right above the eye and lower cheek skin right below
    up_y0, up_y1 = max(0, int(min(ys) - eye_h * 1.1)), max(1, int(min(ys) - 2))
    lo_y0, lo_y1 = min(h - 1, int(max(ys) + 3)), min(h, int(max(ys) + eye_h * 1.1))
    x0, x1 = max(0, int(min(xs))), min(w, int(max(xs)))
    upper_skin = np.median(m_arr[up_y0:up_y1, x0:x1, :3].reshape(-1, 3), axis=0)
    lower_skin = np.median(m_arr[lo_y0:lo_y1, x0:x1, :3].reshape(-1, 3), axis=0)

    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
    patch_rx = eye_w * 0.72
    patch_ry = eye_h * 1.25
    dist = np.sqrt(((xx - cx) / patch_rx) ** 2 + ((yy - cy) / patch_ry) ** 2)
    alpha = np.clip((1.0 - dist) / 0.42, 0.0, 1.0)
    alpha = alpha * alpha * (3.0 - 2.0 * alpha)

    v = np.clip((yy - (cy - patch_ry)) / (2.0 * patch_ry), 0.0, 1.0)
    out = np.zeros((h, w, 4), dtype=np.float32)
    for c in range(3):
        lid = upper_skin[c] * (1.0 - v) + lower_skin[c] * v
        # Subtle soft crease shading slightly above the lashline
        crease = np.exp(-((yy - (cy - eye_h * 0.35)) / max(eye_h * 0.25, 2.5)) ** 2) * 14.0
        out[:, :, c] = np.clip(lid - crease, 0.0, 255.0)
    out[:, :, 3] = np.round(alpha * 255.0)

    lid_im = Image.fromarray(out.astype(np.uint8), mode="RGBA")
    # Draw natural gently-curved closed eyelashes on a separate crisp stroke layer
    lash = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    draw = ImageDraw.Draw(lash)
    lx0 = min(xs) - 2.5
    lx1 = max(xs) + 2.5
    ly_mid = cy + eye_h * 0.28
    curve_pts = []
    for i in range(17):
        t = i / 16.0
        px = lx0 + (lx1 - lx0) * t
        arc = (1.0 - (t * 2.0 - 1.0) ** 2)
        py = ly_mid + arc * (eye_h * 0.18)
        curve_pts.append((px, py))
    draw.line(curve_pts, fill=(46, 32, 28, 235), width=max(2, int(round(eye_h * 0.22))), joint="curve")
    lash = lash.filter(ImageFilter.GaussianBlur(radius=0.6))
    return Image.alpha_composite(lid_im, lash)


def transfer_open_mouth(
    master: Image.Image,
    master_vision: dict,
    ref_im: Image.Image,
    ref_vision: dict,
    mouth_anchor: list[float],
) -> Image.Image:
    """Warps the real open mouth from a surprise/speaking photo onto the master portrait's mouth."""
    m_lips = box_from_pts(master_vision["outerLips"], 0.88, 1.4)
    r_lips = box_from_pts(ref_vision["outerLips"], 0.88, 1.4)
    scale = m_lips[2] / max(r_lips[2], 1.0)
    w, h = master.size
    scaled_w = max(1, int(round(ref_im.width * scale)))
    scaled_h = max(1, int(round(ref_im.height * scale)))
    ref_scaled = ref_im.resize((scaled_w, scaled_h), Image.Resampling.LANCZOS)

    dx = int(round(m_lips[0] - r_lips[0] * scale))
    dy = int(round((m_lips[1] + 5.0) - r_lips[1] * scale))
    warped = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    warped.paste(ref_scaled, (dx, dy))

    return make_ellipse_patch(
        master,
        warped,
        [mouth_anchor[0], mouth_anchor[1] + mouth_anchor[3] * 0.14],
        mouth_anchor[2] * 1.15,
        mouth_anchor[3] * 1.32,
        color_match=True,
    )


def split_head_and_torso(
    master: Image.Image,
    anchors: dict,
    hair_split: bool,
) -> tuple[Image.Image, Image.Image, Image.Image, Image.Image, Image.Image]:
    arr = np.array(master, dtype=np.uint8)
    h, w, _ = arr.shape
    cx, _ = anchors["head"]
    chin_y = anchors["chin_y"]
    jaw_hw = anchors["jaw_half_w"]
    neck_hw = jaw_hw * 0.44

    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
    dx_norm = np.abs(xx - cx) / max(jaw_hw, 1.0)
    jaw_curve = np.where(
        dx_norm <= 1.05,
        chin_y + 4.0 - 40.0 * (dx_norm ** 2),
        chin_y - 40.0 + 86.0 * np.clip((dx_norm - 1.05) / 0.65, 0.0, 1.0),
    )

    head_w = np.clip((jaw_curve + 10.0 - yy) / 20.0, 0.0, 1.0)
    head_w = head_w * head_w * (3.0 - 2.0 * head_w)

    hair_l_mask = np.zeros((h, w), dtype=np.float32)
    hair_r_mask = np.zeros((h, w), dtype=np.float32)
    if hair_split:
        outer_hair = (
            (yy >= chin_y - 34.0)
            & (np.abs(xx - cx) >= jaw_hw * 0.98)
            & (arr[:, :, 3] > 30)
        )
        crown = arr[int(h * 0.14) : int(h * 0.25), int(max(0, cx - 70)) : int(min(w, cx + 70))]
        crown_valid = crown[crown[:, :, 3] > 200]
        if len(crown_valid) > 100:
            hair_rgb = np.median(crown_valid[:, :3], axis=0).astype(np.float32)
            rgb = arr[:, :, :3].astype(np.float32)
            color_dist = np.linalg.norm(rgb - hair_rgb[None, None, :], axis=2)
            is_hair_tone = color_dist < 58.0
            side_l = outer_hair & is_hair_tone & (xx < cx) & (yy < h * 0.86)
            side_r = outer_hair & is_hair_tone & (xx > cx) & (yy < h * 0.86)
            root_fade = np.clip((yy - (chin_y - 34.0)) / 42.0, 0.0, 1.0)
            hl_im = Image.fromarray(
                np.round(side_l.astype(np.float32) * root_fade * 255.0).astype(np.uint8), "L"
            ).filter(ImageFilter.GaussianBlur(radius=3.0))
            hr_im = Image.fromarray(
                np.round(side_r.astype(np.float32) * root_fade * 255.0).astype(np.uint8), "L"
            ).filter(ImageFilter.GaussianBlur(radius=3.0))
            hair_l_mask = np.array(hl_im, dtype=np.float32) / 255.0
            hair_r_mask = np.array(hr_im, dtype=np.float32) / 255.0

    # Keep torso fully opaque below the overlap band so src-over compositing
    # with head_face and swaying hair_side locks never creates translucent seams.
    torso_arr = arr.copy()
    torso_keep = np.clip((yy - (jaw_curve - 36.0)) / 18.0, 0.0, 1.0)

    neck_sample_y = int(min(h - 10, max(10, round(chin_y + 24.0))))
    neck_row = arr[neck_sample_y, :, :].copy()
    ext_top = int(max(0, round(chin_y - 52.0)))
    for y in range(ext_top, neck_sample_y):
        t = (y - ext_top) / max(1.0, float(neck_sample_y - ext_top))
        for x in range(int(max(0, cx - neck_hw)), int(min(w, cx + neck_hw))):
            if neck_row[x, 3] > 200:
                edge_x = 1.0 - max(0.0, (abs(x - cx) - neck_hw * 0.78) / max(neck_hw * 0.22, 1.0))
                a = np.clip(t * 2.5, 0.0, 1.0) * np.clip(edge_x, 0.0, 1.0)
                if a > torso_keep[y, x]:
                    torso_arr[y, x, :3] = (neck_row[x, :3].astype(np.float32) * 0.94).astype(np.uint8)
                    torso_arr[y, x, 3] = max(torso_arr[y, x, 3], int(round(a * 255.0)))
                    torso_keep[y, x] = max(torso_keep[y, x], a)
    torso_arr[:, :, 3] = np.round(torso_arr[:, :, 3].astype(np.float32) * torso_keep).astype(np.uint8)

    head_arr = arr.copy()
    head_arr[:, :, 3] = np.round(head_arr[:, :, 3].astype(np.float32) * head_w).astype(np.uint8)

    shadow = np.zeros((h, w, 4), dtype=np.uint8)
    s_dist = np.sqrt(((xx - cx) / max(neck_hw * 0.95, 1.0)) ** 2 + ((yy - (chin_y + 10.0)) / 24.0) ** 2)
    s_alpha = np.clip(1.0 - s_dist, 0.0, 1.0) ** 1.6 * 0.38
    shadow[:, :, 0] = 68
    shadow[:, :, 1] = 44
    shadow[:, :, 2] = 44
    shadow[:, :, 3] = np.round(s_alpha * (torso_arr[:, :, 3].astype(np.float32) / 255.0) * 255.0).astype(np.uint8)

    def masked(mask_f: np.ndarray) -> Image.Image:
        out = arr.copy()
        out[:, :, 3] = np.round(out[:, :, 3].astype(np.float32) * mask_f).astype(np.uint8)
        return Image.fromarray(out, mode="RGBA")

    return (
        Image.fromarray(torso_arr, mode="RGBA"),
        Image.fromarray(shadow, mode="RGBA"),
        Image.fromarray(head_arr, mode="RGBA"),
        masked(hair_l_mask),
        masked(hair_r_mask),
    )


def tight_crop(im: Image.Image, pad: int = 4) -> tuple[Image.Image, list[int]]:
    w, h = im.size
    alpha = im.getchannel("A")
    bbox = alpha.point(lambda p: 255 if p >= 3 else 0).getbbox()
    if bbox is None:
        return Image.new("RGBA", (4, 4), (0, 0, 0, 0)), [0, 0, 4, 4]
    x0 = max(0, bbox[0] - pad)
    y0 = max(0, bbox[1] - pad)
    x1 = min(w, bbox[2] + pad)
    y1 = min(h, bbox[3] + pad)
    return im.crop((x0, y0, x1, y1)), [x0, y0, x1 - x0, y1 - y0]


def save_rig_pack(
    rig_id: str,
    name: str,
    name_zh: str,
    out_dir: Path,
    anchors: dict,
    backdrop: list[int],
    torso: Image.Image,
    neck_shadow: Image.Image,
    head_face: Image.Image,
    eye_l_closed: Image.Image,
    eye_r_closed: Image.Image,
    mouth_open: Image.Image,
    hair_l: Image.Image,
    hair_r: Image.Image,
    hair_split: bool,
    bubble_crop: list[float] | None = None,
    split_crop: list[float] | None = None,
) -> None:
    parts_dir = out_dir / "parts"
    parts_dir.mkdir(parents=True, exist_ok=True)
    # Remove any stale PNGs from previous rig generations
    for old in list(parts_dir.glob("*.png")) + list(parts_dir.glob("*.webp")):
        old.unlink()

    el = anchors["eye_l"]
    er = anchors["eye_r"]
    mo = anchors["mouth"]

    b_arr = np.zeros((CANVAS, CANVAS, 4), dtype=np.uint8)
    yy, xx = np.mgrid[0:CANVAS, 0:CANVAS].astype(np.float32)
    cheek_y = (el[1] + mo[1]) * 0.52
    for cx_b in (el[0] - 14.0, er[0] + 14.0):
        d = np.sqrt(((xx - cx_b) / 42.0) ** 2 + ((yy - cheek_y) / 22.0) ** 2)
        a = np.clip(1.0 - d, 0.0, 1.0) ** 2 * 0.24
        b_arr[:, :, 0] = 242
        b_arr[:, :, 1] = 128
        b_arr[:, :, 2] = 138
        b_arr[:, :, 3] = np.maximum(b_arr[:, :, 3], np.round(a * 255.0).astype(np.uint8))
    blush = Image.fromarray(b_arr, mode="RGBA")

    layer_specs = [
        ("torso", "torso", 2, torso, [10, 12], [0.0, 0.0], None, False, True),
        ("neck_shadow", "neckShadow", 3, neck_shadow, [6, 6], [0.0, 0.0], None, False, True),
        ("face_base", "faceBase", 6, head_face, [14, 14], [0.18, 0.14], None, True, True),
        ("blush", "blush", 8, blush, [6, 4], [0.18, 0.14], None, True, True),
        ("eye_l_closed", "eyeClosedL", 16, eye_l_closed, [8, 6], [0.18, 0.14], None, True, True),
        ("eye_r_closed", "eyeClosedR", 17, eye_r_closed, [8, 6], [0.18, 0.14], None, True, True),
        ("mouth_lip_open", "mouthLipOpen", 32, mouth_open, [8, 6], [0.18, 0.14], None, True, True),
    ]
    if hair_split and np.array(hair_l.getchannel("A")).max() > 30:
        layer_specs.append(
            ("hair_side_l", "hairSideL", 40, hair_l, [8, 12], [0.22, 0.16], "hair_side_l", True, True)
        )
    if hair_split and np.array(hair_r.getchannel("A")).max() > 30:
        layer_specs.append(
            ("hair_side_r", "hairSideR", 41, hair_r, [8, 12], [0.22, 0.16], "hair_side_r", True, True)
        )

    parts_json = []
    for pid, role, z, img, mesh, parallax, phys, head_attached, anchor_top in layer_specs:
        cropped, bounds = tight_crop(img, pad=4)
        rel = f"parts/{pid}.webp"
        cropped.save(out_dir / rel, format="WEBP", quality=92, method=4)
        bx, by, bw, bh = bounds
        entry = {
            "id": pid,
            "role": role,
            "src": rel,
            "zIndex": z,
            "bounds": bounds,
            "pivot": [round((bx + bw * 0.5) / CANVAS, 6), round((by + bh * 0.5) / CANVAS, 6)],
            "mesh": mesh,
            "parallax": parallax,
            "opacity": 1.0,
            "overBangsAlpha": 0.0,
            "anchorTop": anchor_top,
            "headAttached": head_attached,
        }
        if phys:
            entry["physicsChain"] = phys
        parts_json.append(entry)

    head_cx, head_cy = anchors["head"]
    neck_cx, neck_cy = anchors["neck"]
    default_bubble = [
        round(max(0.0, (head_cx / CANVAS) - 0.38), 4),
        round(max(0.0, (head_cy / CANVAS) - 0.46), 4),
        0.76,
        0.76,
    ]
    manifest = {
        "schemaVersion": 1,
        "id": rig_id,
        "name": name,
        "nameZh": name_zh,
        "canvas": {"width": CANVAS, "height": CANVAS},
        "pivots": {
            "neck": [round(neck_cx / CANVAS, 5), round(neck_cy / CANVAS, 5)],
            "head": [round(head_cx / CANVAS, 5), round(head_cy / CANVAS, 5)],
            "eyeL": [round(el[0] / CANVAS, 5), round(el[1] / CANVAS, 5)],
            "eyeR": [round(er[0] / CANVAS, 5), round(er[1] / CANVAS, 5)],
            "mouth": [round(mo[0] / CANVAS, 5), round(mo[1] / CANVAS, 5)],
        },
        "framing": {
            "bubble": bubble_crop or default_bubble,
            "split": split_crop or [0.04, 0.02, 0.92, 0.96],
        },
        "backdrop": backdrop,
        "physics": [
            {"id": "body", "segments": 1, "stiffness": 18.0, "damping": 5.8, "gain": 0.40, "gravity": 0.12, "driver": "voice"},
            {"id": "hair_side_l", "segments": 2, "stiffness": 22.0, "damping": 4.8, "gain": 1.10, "gravity": 0.38, "driver": "head"},
            {"id": "hair_side_r", "segments": 2, "stiffness": 22.0, "damping": 4.8, "gain": 1.10, "gravity": 0.38, "driver": "head"},
        ],
        "parts": parts_json,
    }
    (out_dir / "rig.json").write_text(
        json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    print(f"  Saved '{rig_id}' ({len(parts_json)} parts) -> {out_dir}")


def build_anime_pair(
    rig_id: str,
    name: str,
    name_zh: str,
    master_path: Path,
    expr_path: Path,
    out_dir: Path,
    backdrop: list[int],
    hair_split: bool = True,
    bubble_crop: list[float] | None = None,
) -> None:
    print(f"[anime-pair] Building '{rig_id}'...")
    out_dir.mkdir(parents=True, exist_ok=True)
    master = remove_white_bg_floodfill(load_on_square_canvas(master_path))
    expr = remove_white_bg_floodfill(load_on_square_canvas(expr_path))
    expr_aligned = align_expression(master, expr)
    vision = detect_vision_landmarks(master, out_dir, f"{rig_id}_m")
    anchors = detect_anchors(master, expr_aligned, vision)

    torso, neck_shadow, head_face, hair_l, hair_r = split_head_and_torso(
        master, anchors, hair_split=hair_split
    )
    el, er, mo = anchors["eye_l"], anchors["eye_r"], anchors["mouth"]
    eye_l_closed = make_ellipse_patch(master, expr_aligned, [el[0], el[1]], el[2] * 1.18, el[3] * 1.18)
    eye_r_closed = make_ellipse_patch(master, expr_aligned, [er[0], er[1]], er[2] * 1.18, er[3] * 1.18)
    mouth_open = make_ellipse_patch(master, expr_aligned, [mo[0], mo[1] + mo[3] * 0.08], mo[2] * 1.28, mo[3] * 1.28)
    save_rig_pack(
        rig_id, name, name_zh, out_dir, anchors, backdrop,
        torso, neck_shadow, head_face, eye_l_closed, eye_r_closed, mouth_open,
        hair_l, hair_r, hair_split, bubble_crop=bubble_crop,
    )


def build_repo_persona(
    rig_id: str,
    name: str,
    name_zh: str,
    master_path: Path,
    open_mouth_ref_path: Path,
    out_dir: Path,
    backdrop: list[int],
    hair_split: bool = True,
) -> None:
    print(f"[repo-persona] Building '{rig_id}'...")
    out_dir.mkdir(parents=True, exist_ok=True)
    master = load_on_square_canvas(master_path, top_pad_ratio=0.04)
    ref_im = load_on_square_canvas(open_mouth_ref_path, top_pad_ratio=0.04)
    m_vision = detect_vision_landmarks(master, out_dir, f"{rig_id}_m")
    r_vision = detect_vision_landmarks(ref_im, out_dir, f"{rig_id}_r")
    if not m_vision or not r_vision:
        raise RuntimeError(f"Apple Vision failed to detect face on {master_path} or {open_mouth_ref_path}")

    anchors = detect_anchors(master, None, m_vision)
    torso, neck_shadow, head_face, hair_l, hair_r = split_head_and_torso(
        master, anchors, hair_split=hair_split
    )
    eye_l_closed = synthesize_closed_eyelid(master, anchors["eye_l"], anchors["eye_l_pts"])
    eye_r_closed = synthesize_closed_eyelid(master, anchors["eye_r"], anchors["eye_r_pts"])
    mouth_open = transfer_open_mouth(master, m_vision, ref_im, r_vision, anchors["mouth"])
    bubble = [
        round(max(0.0, (anchors["head"][0] / CANVAS) - 0.33), 4),
        round(max(0.0, (anchors["head"][1] / CANVAS) - 0.36), 4),
        0.66,
        0.66,
    ]
    save_rig_pack(
        rig_id, name, name_zh, out_dir, anchors, backdrop,
        torso, neck_shadow, head_face, eye_l_closed, eye_r_closed, mouth_open,
        hair_l, hair_r, hair_split, bubble_crop=bubble,
    )


def main() -> None:
    parser = argparse.ArgumentParser(description="Build Cap Rig v1 packs from portraits")
    parser.add_argument("--mode", choices=["anime-pair", "repo-persona"], required=True)
    parser.add_argument("--id", required=True)
    parser.add_argument("--name", required=True)
    parser.add_argument("--name-zh", required=True)
    parser.add_argument("--master", type=Path, required=True)
    parser.add_argument("--expr", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--backdrop", default="243,239,233,255")
    parser.add_argument("--no-hair-split", action="store_true")
    args = parser.parse_args()
    backdrop = [int(x) for x in args.backdrop.split(",")]
    if args.mode == "anime-pair":
        build_anime_pair(
            args.id, args.name, args.name_zh, args.master, args.expr, args.out, backdrop,
            hair_split=not args.no_hair_split,
        )
    else:
        build_repo_persona(
            args.id, args.name, args.name_zh, args.master, args.expr, args.out, backdrop,
            hair_split=not args.no_hair_split,
        )


if __name__ == "__main__":
    main()
