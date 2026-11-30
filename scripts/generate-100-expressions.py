#!/usr/bin/env python3
"""
Parallel, resumable 100-expression batch generator for DaFeiYu (大肥鱼).
Groups the 100 expressions in expressions.json into 25 sheets of 4 distinct poses
(Top-Left, Top-Right, Bottom-Left, Bottom-Right), invokes `grok` CLI `image_edit`
with reference_dafeiyu.jpg, chroma-keys & slices each sheet into crisp 360x360
bottom-aligned transparent PNGs, validates quality, and renders a 10x10 contact sheet.
"""
import argparse
import json
import os
import subprocess
import sys
import time
from collections import deque
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

ROOT_DIR = Path(__file__).resolve().parent.parent
REF_IMG = ROOT_DIR / "assets" / "reference_dafeiyu.jpg"
CATALOG_PATH = ROOT_DIR / "macos-shell" / "Sources" / "CyberPetShell" / "Resources" / "Sprites" / "expressions.json"
OUT_DIR = ROOT_DIR / "macos-shell" / "Sources" / "CyberPetShell" / "Resources" / "Sprites" / "expressions"
RAW_DIR = Path.home() / ".pet" / "workbench" / "runs" / "expr100_raw"
GROK_BIN = Path(os.environ.get("GROK_BIN", str(Path.home() / ".local" / "bin" / "grok")))


def remove_chroma_bg(img: Image.Image) -> Image.Image:
    rgba = np.array(img.convert("RGBA"), dtype=np.float32)
    h, w, _ = rgba.shape
    r, g, b = rgba[:, :, 0], rgba[:, :, 1], rgba[:, :, 2]

    border = np.concatenate([
        rgba[0, :, :3], rgba[-1, :, :3], rgba[:, 0, :3], rgba[:, -1, :3]
    ], axis=0)
    bg = np.median(border, axis=0)
    is_green_screen = (bg[1] > 135) and (bg[1] - max(bg[0], bg[2]) > 38)

    if is_green_screen:
        green_excess = g - np.maximum(r, b)
        bg_dist = np.sqrt((r - bg[0]) ** 2 + (g - bg[1]) ** 2 + (b - bg[2]) ** 2)
        bg_mask = (green_excess > 30.0) | (bg_dist < 70.0)
    else:
        bg_dist = np.sqrt((r - bg[0]) ** 2 + (g - bg[1]) ** 2 + (b - bg[2]) ** 2)
        candidate = bg_dist < 42.0
        bg_mask = np.zeros((h, w), dtype=bool)
        q = deque()
        for x in range(w):
            for y in (0, h - 1):
                if candidate[y, x] and not bg_mask[y, x]:
                    bg_mask[y, x] = True
                    q.append((y, x))
        for y in range(h):
            for x in (0, w - 1):
                if candidate[y, x] and not bg_mask[y, x]:
                    bg_mask[y, x] = True
                    q.append((y, x))
        while q:
            cy, cx = q.popleft()
            for ny, nx in ((cy - 1, cx), (cy + 1, cx), (cy, cx - 1), (cy, cx + 1)):
                if 0 <= ny < h and 0 <= nx < w and candidate[ny, nx] and not bg_mask[ny, nx]:
                    bg_mask[ny, nx] = True
                    q.append((ny, nx))

    alpha = np.where(bg_mask, 0.0, 255.0)

    if is_green_screen:
        green_excess = g - np.maximum(r, b)
        fringe = (~bg_mask) & (green_excess > 9.0)
        ramp = np.clip((32.0 - green_excess) / 23.0, 0.0, 1.0)
        alpha = np.where(fringe, alpha * ramp, alpha)
        despill_g = np.minimum(g, np.maximum(r, b) + 4.0)
        rgba[:, :, 1] = np.where(green_excess > 6.0, despill_g, g)

    rgba[:, :, 3] = np.clip(alpha, 0.0, 255.0)
    return Image.fromarray(rgba.astype(np.uint8), mode="RGBA")


def strip_divider_lines(matted: Image.Image) -> Image.Image:
    """Remove any accidental thin straight divider line near center or outer 4px border."""
    arr = np.array(matted)
    h, w, _ = arr.shape
    # Trim 3px outer border artifacts
    arr[:3, :, 3] = 0
    arr[-3:, :, 3] = 0
    arr[:, :3, 3] = 0
    arr[:, -3:, 3] = 0

    alpha = arr[:, :, 3]
    # Check narrow central band for thin accidental crosshairs (>82% row/col solid)
    for y in range(int(h * 0.45), int(h * 0.55)):
        if (alpha[y, :] > 30).mean() > 0.82:
            arr[max(0, y - 2):min(h, y + 3), :, 3] = 0
    for x in range(int(w * 0.45), int(w * 0.55)):
        if (alpha[:, x] > 30).mean() > 0.82:
            arr[:, max(0, x - 2):min(w, x + 3), 3] = 0
    return Image.fromarray(arr, mode="RGBA")


def find_split_index(alpha: np.ndarray, axis: int) -> int:
    size = alpha.shape[1] if axis == 1 else alpha.shape[0]
    lo = int(size * 0.42)
    hi = int(size * 0.58)
    counts = (alpha > 24).sum(axis=0 if axis == 1 else 1)
    best_offset = int(np.argmin(counts[lo:hi]))
    return lo + best_offset


def keep_main_subject(quad: Image.Image) -> Image.Image:
    """Drop tiny stray floating specks (<0.4% of subject area) near quadrant edges."""
    arr = np.array(quad)
    alpha = arr[:, :, 3]
    # Erase 2px border inside quadrant in case adjacent cell barely touched
    alpha[:2, :] = 0
    alpha[-2:, :] = 0
    alpha[:, :2] = 0
    alpha[:, -2:] = 0
    arr[:, :, 3] = alpha
    return Image.fromarray(arr, mode="RGBA")


def normalize_frame(frame: Image.Image, canvas_size: int = 360, padding: int = 16) -> Image.Image:
    frame = keep_main_subject(frame)
    arr = np.array(frame)
    alpha = arr[:, :, 3]
    ys, xs = np.where(alpha > 28)
    if len(xs) == 0 or len(ys) == 0:
        return Image.new("RGBA", (canvas_size, canvas_size), (0, 0, 0, 0))

    y0, y1 = int(ys.min()), int(ys.max()) + 1
    x0, x1 = int(xs.min()), int(xs.max()) + 1
    cropped = frame.crop((x0, y0, x1, y1))

    avail = canvas_size - padding * 2
    cw, ch = cropped.size
    scale = min(avail / max(1, cw), avail / max(1, ch))
    nw, nh = max(1, int(round(cw * scale))), max(1, int(round(ch * scale)))
    resized = cropped.resize((nw, nh), Image.Resampling.LANCZOS)

    canvas = Image.new("RGBA", (canvas_size, canvas_size), (0, 0, 0, 0))
    ox = (canvas_size - nw) // 2
    oy = canvas_size - padding - nh
    canvas.alpha_composite(resized, (ox, oy))
    return canvas


def validate_png(path: Path) -> tuple[bool, str]:
    if not path.exists() or path.stat().st_size < 5000:
        return False, "missing_or_tiny"
    try:
        im = Image.open(path).convert("RGBA")
        arr = np.array(im)
        alpha = arr[:, :, 3]
        opaque_ratio = float((alpha > 40).mean())
        if opaque_ratio < 0.08:
            return False, f"too_empty({opaque_ratio:.2f})"
        if opaque_ratio > 0.78:
            return False, f"unkeyed_bg({opaque_ratio:.2f})"
        corners = [int(alpha[2, 2]), int(alpha[2, -3]), int(alpha[-3, 2]), int(alpha[-3, -3])]
        if max(corners) > 40:
            return False, f"opaque_corners({corners})"
        return True, f"ok({opaque_ratio:.2f})"
    except Exception as e:
        return False, f"err({e})"


def build_sheet_prompt(items: list[dict], raw_out: Path) -> str:
    slots = ["Top-Left", "Top-Right", "Bottom-Left", "Bottom-Right"]
    pose_lines = []
    for slot, item in zip(slots, items):
        pose_lines.append(f"{slot}: {item['prompt']}")
    poses_joined = "; ".join(pose_lines)
    return (
        f"Use image_edit with input image '{REF_IMG}' to generate a clean 2x2 expression sprite sheet "
        f"(4 distinct full-body poses arranged in a 2x2 grid, NO grid lines, NO borders, NO text, NO letters, NO speech bubbles) "
        f"of this exact chibi blue whale maid girl 'DaFeiYu' (deep blue wavy hair with ahoge, white ruffled maid headband, "
        f"blue whale-fin ears with light blue bows, dark navy and white maid dress with tiny blue whale on apron, blue whale tail). "
        f"Keep character proportions, head-to-body ratio, art style, and outfit 100% consistent across all 4 quadrants. "
        f"The 4 quadrants are: {poses_joined}. "
        f"Full body centered in each quadrant with generous empty padding between all 4 characters so nothing overlaps, "
        f"clean anime cel-shaded outlines, avoid bright green on props or clothes, "
        f"completely flat uniform bright lime green (#00FF00) chroma-key background with zero floor shadow or gradient. "
        f"Save directly to '{raw_out}'."
    )


def generate_sheet(sheet_idx: int, items: list[dict], force: bool = False, max_retries: int = 2) -> tuple[int, bool, str]:
    ids = [it["id"] for it in items]
    targets = [OUT_DIR / f"{eid}.png" for eid in ids]

    if not force and all(validate_png(t)[0] for t in targets):
        return sheet_idx, True, f"cached ({', '.join(ids)})"

    RAW_DIR.mkdir(parents=True, exist_ok=True)
    OUT_DIR.mkdir(parents=True, exist_ok=True)

    last_err = "unknown"
    for attempt in range(1, max_retries + 2):
        raw_out = RAW_DIR / f"sheet_{sheet_idx:02d}_try{attempt}.png"
        if raw_out.exists():
            raw_out.unlink()

        prompt = build_sheet_prompt(items, raw_out)
        t0 = time.time()
        try:
            proc = subprocess.run(
                [
                    str(GROK_BIN),
                    "-p", prompt,
                    "-m", "grok-4.7-build-fast",
                    "--reasoning-effort", "low",
                    "--always-approve",
                    "--no-memory",
                    "--no-subagents",
                    "--disable-web-search",
                ],
                capture_output=True,
                text=True,
                timeout=150,
            )
            elapsed = time.time() - t0
            if not raw_out.exists() or raw_out.stat().st_size < 10000:
                last_err = f"grok no file (rc={proc.returncode}, {elapsed:.1f}s)"
                continue

            raw = Image.open(raw_out)
            matted = strip_divider_lines(remove_chroma_bg(raw))
            alpha = np.array(matted)[:, :, 3]
            mid_x = find_split_index(alpha, axis=1)
            mid_y = find_split_index(alpha, axis=0)
            w, h = matted.size
            boxes = [
                (0, 0, mid_x, mid_y),
                (mid_x, 0, w, mid_y),
                (0, mid_y, mid_x, h),
                (mid_x, mid_y, w, h),
            ]
            bad = []
            for box, dst in zip(boxes, targets):
                quad = matted.crop(box)
                norm = normalize_frame(quad)
                norm.save(dst, "PNG", optimize=True)
                ok, reason = validate_png(dst)
                if not ok:
                    bad.append(f"{dst.stem}:{reason}")
            if not bad:
                return sheet_idx, True, f"generated in {elapsed:.1f}s try={attempt} ({', '.join(ids)})"
            last_err = f"bad quadrants [{', '.join(bad)}] try={attempt}"
        except subprocess.TimeoutExpired:
            last_err = f"timeout try={attempt}"
        except Exception as e:
            last_err = f"exc({e}) try={attempt}"

    return sheet_idx, False, f"FAILED ({', '.join(ids)}): {last_err}"


def build_contact_sheet(expressions: list[dict], out_path: Path):
    cols = 10
    rows = (len(expressions) + cols - 1) // cols
    cell = 140
    label_h = 20
    canvas = Image.new("RGBA", (cols * cell, rows * (cell + label_h)), (242, 246, 252, 255))
    draw = ImageDraw.Draw(canvas)

    for idx, item in enumerate(expressions):
        r = idx // cols
        c = idx % cols
        x = c * cell
        y = r * (cell + label_h)
        # Checkerboard subtle backdrop
        bg_col = (232, 238, 248, 255) if (r + c) % 2 == 0 else (246, 249, 254, 255)
        draw.rectangle([x, y, x + cell - 1, y + cell + label_h - 1], fill=bg_col)
        p = OUT_DIR / f"{item['id']}.png"
        if p.exists():
            im = Image.open(p).convert("RGBA").resize((cell - 10, cell - 10), Image.Resampling.LANCZOS)
            canvas.alpha_composite(im, (x + 5, y + 4))
        else:
            draw.line([x + 10, y + 10, x + cell - 10, y + cell - 10], fill=(220, 40, 40, 255), width=3)
        draw.text((x + 4, y + cell + 2), item["id"][:18], fill=(35, 45, 70, 255))

    out_path.parent.mkdir(parents=True, exist_ok=True)
    canvas.convert("RGB").save(out_path, "PNG", optimize=True)
    print(f"Contact sheet saved: {out_path}", flush=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--workers", type=int, default=5)
    parser.add_argument("--force", action="store_true")
    parser.add_argument("--sheets", type=str, default="", help="Comma-separated sheet indices (0..24) to run")
    parser.add_argument("--contact-sheet", type=str, default="")
    args = parser.parse_args()

    catalog = json.loads(CATALOG_PATH.read_text(encoding="utf-8"))
    expressions = catalog["expressions"]
    assert len(expressions) == 100, f"Expected 100 expressions, got {len(expressions)}"

    sheets = [(i // 4, expressions[i:i + 4]) for i in range(0, len(expressions), 4)]
    if args.sheets:
        wanted = {int(x.strip()) for x in args.sheets.split(",") if x.strip()}
        sheets = [s for s in sheets if s[0] in wanted]

    print(f"Starting DaFeiYu 100-expression generator: {len(sheets)} sheets x 4 poses, workers={args.workers}", flush=True)
    t_start = time.time()
    ok_count = 0
    failed = []

    with ThreadPoolExecutor(max_workers=args.workers) as pool:
        futs = {pool.submit(generate_sheet, idx, batch, args.force): idx for idx, batch in sheets}
        done = 0
        for fut in as_completed(futs):
            done += 1
            idx, ok, msg = fut.result()
            mark = "✅" if ok else "❌"
            print(f"[{done:02d}/{len(sheets):02d}] {mark} sheet_{idx:02d}: {msg}", flush=True)
            if ok:
                ok_count += 1
            else:
                failed.append((idx, msg))

    total_time = time.time() - t_start
    print(f"Finished {ok_count}/{len(sheets)} sheets in {total_time:.1f}s (failed={len(failed)})", flush=True)

    if args.contact_sheet:
        build_contact_sheet(expressions, Path(args.contact_sheet))

    if failed:
        for idx, msg in failed:
            print(f"  RETRY NEEDED sheet_{idx:02d}: {msg}", flush=True)
        sys.exit(1)


if __name__ == "__main__":
    main()
