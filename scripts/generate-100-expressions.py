#!/usr/bin/env python3
"""
Parallel, resumable 100-expression batch generator supporting multiple Cyber-Pet skins:
- deepseek : 蓝鲸大肥鱼 · DeepSeek娘 (`assets/reference_dafeiyu.jpg` -> `Resources/Sprites/expressions/`)
- grok     : 哥特双马尾 · Grok娘 Ani (`assets/reference_grok.png` -> `Resources/Sprites/skins/grok/`)
- claude   : 暖橘大小姐 · Claude娘 小C (`assets/reference_claude.png` -> `Resources/Sprites/skins/claude/`)

Groups the 100 expressions in expressions.json into 25 sheets of 4 distinct poses
(Top-Left, Top-Right, Bottom-Left, Bottom-Right), invokes `grok` CLI `image_edit`,
chroma-keys & slices each sheet into crisp 360x360 bottom-aligned transparent PNGs,
validates quality, and renders a 10x10 contact sheet.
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
SPRITES_ROOT = ROOT_DIR / "macos-shell" / "Sources" / "CyberPetShell" / "Resources" / "Sprites"
CATALOG_PATH = SPRITES_ROOT / "expressions.json"
GROK_BIN = Path(os.environ.get("GROK_BIN", str(Path.home() / ".local" / "bin" / "grok")))

SKINS = {
    "deepseek": {
        "ref_img": ROOT_DIR / "assets" / "reference_dafeiyu.jpg",
        "out_dir": SPRITES_ROOT / "expressions",
        "raw_dir": Path.home() / ".pet" / "workbench" / "runs" / "expr100_raw_deepseek",
        "char_desc": (
            "this exact chibi blue whale maid girl 'DaFeiYu' (deep blue wavy hair with ahoge, "
            "white ruffled maid headband, blue whale-fin ears with light blue bows, dark navy and white "
            "maid dress with tiny blue whale on apron, blue whale tail)"
        ),
        "replacements": [],
    },
    "grok": {
        "ref_img": ROOT_DIR / "assets" / "reference_grok.png",
        "out_dir": SPRITES_ROOT / "skins" / "grok",
        "raw_dir": Path.home() / ".pet" / "workbench" / "runs" / "expr100_raw_grok",
        "char_desc": (
            "this exact chibi gothic-princess anime girl 'Grok-chan' (golden-blonde wavy twin-tails, "
            "ornate black-and-gold gothic mini-crown on top, black satin twin-tail bows with tiny black bat-wing hair clip, "
            "sparkling vivid blue eyes, high crimson-lined gothic collar, lavish black-and-gold embroidered gothic princess dress "
            "with white lace cuffs and crimson-red inner skirt ruffle, sheer dark socks, black gothic shoes; "
            "keep her hands free for each pose's specific gesture/prop, or optionally hold her black-and-gold X battle axe when cheering/cool)"
        ),
        "replacements": [
            ("tiny blue whale plushie", "cute chubby black-and-crimson plush bat-cat"),
            ("large fluffy blue whale tail", "long flowing golden-blonde wavy twin-tails"),
            ("soft blue whale tail", "long golden-blonde twin-tails"),
            ("her whale tail", "her golden-blonde twin-tails"),
            ("whale tail", "golden-blonde twin-tails"),
            ("drooping whale ears", "drooping black bat-wing hair clip and twin-tails"),
            ("whale ears", "black-and-gold mini-crown and bat-wing hair clip"),
            ("navy maid skirt", "black-and-gold crimson-lined gothic princess skirt"),
            ("maid outfit", "black-and-gold gothic princess dress"),
            ("maid headband", "black-and-gold gothic mini-crown"),
            ("headband", "gothic mini-crown"),
            ("apron flaring", "crimson-lined gothic skirt flaring"),
            ("her apron", "her black-and-gold gothic dress"),
            ("ahoge", "golden hair curl"),
            ("pale-blue blanket", "cozy crimson-and-black velvet blanket"),
        ],
    },
    "claude": {
        "ref_img": ROOT_DIR / "assets" / "reference_claude.png",
        "out_dir": SPRITES_ROOT / "skins" / "claude",
        "raw_dir": Path.home() / ".pet" / "workbench" / "runs" / "expr100_raw_claude",
        "char_desc": (
            "this exact chibi warm-orange literary Victorian anime girl 'Claude-chan' (lush long flowing terracotta-orange "
            "wavy hair cascading down, large warm orange-gold starburst/sunflower ornament with black-and-cream hanging ribbon bow "
            "on her head, bright warm amber-orange sparkling eyes, ornate cream-white Victorian puff-sleeve dress with terracotta-orange "
            "embroidery, black-and-orange side ribbons with mini starburst flowers, dark charcoal-and-orange layered underskirt with "
            "white lace ruffle hem, white-and-brown lace-up boots; keep her hands free for each pose's specific gesture/prop rather than always holding the book)"
        ),
        "replacements": [
            ("tiny blue whale plushie", "cute tiny blocky orange pixel-cat Clawd plushie"),
            ("large fluffy blue whale tail", "lush long flowing terracotta-orange wavy hair"),
            ("soft blue whale tail", "long warm terracotta-orange wavy hair"),
            ("her whale tail", "her long terracotta-orange wavy hair"),
            ("whale tail", "flowing terracotta-orange hair"),
            ("drooping whale ears", "drooping orange starburst ribbon ornament"),
            ("whale ears", "orange starburst hair ornament"),
            ("navy maid skirt", "cream-and-terracotta Victorian lace skirt"),
            ("maid outfit", "cream-white Victorian dress with orange-black ribbons"),
            ("maid headband", "orange starburst hair ornament"),
            ("headband", "starburst hair ornament"),
            ("apron flaring", "cream-and-orange lace skirt flaring"),
            ("her apron", "her cream Victorian dress"),
            ("ahoge", "orange hair strand"),
            ("pale-blue blanket", "cozy warm cream-and-terracotta knit blanket"),
            ("blue eyes", "warm amber-orange eyes"),
        ],
    },
    "kimi": {
        "ref_img": ROOT_DIR / "assets" / "reference_kimi.png",
        "out_dir": SPRITES_ROOT / "skins" / "kimi",
        "raw_dir": Path.home() / ".pet" / "workbench" / "runs" / "expr100_raw_kimi",
        "char_desc": (
            "this exact chibi moonlit silver-haired anime girl 'Kimi-chan' (silky silver-white wavy long hair fading "
            "to pale icy-blue tips, white ruffled lace headband, silver crescent moon hairpin with dark navy bow and tiny white star charm, "
            "sparkling lavender-violet eyes, dark navy-and-white star-chart gothic lolita dress with white puff sleeves, tiny black neck bow, "
            "square navy waist pouch with white star emblem, ruffled white underskirt, white lace socks, black Mary Jane shoes)"
        ),
        "replacements": [
            ("tiny blue whale plushie", "cute chubby glowing silver crescent-moon bunny plushie"),
            ("large fluffy blue whale tail", "long flowing silver-white wavy hair"),
            ("soft blue whale tail", "soft silver-white wavy hair"),
            ("her whale tail", "her silky silver-white wavy hair"),
            ("whale tail", "silver-white wavy hair"),
            ("drooping whale ears", "drooping silver crescent moon hairpin"),
            ("whale ears", "silver crescent moon and navy bow headband"),
            ("navy maid skirt", "dark navy-and-white starlit gothic skirt"),
            ("maid outfit", "dark navy-and-white gothic lolita dress"),
            ("maid headband", "white lace headband with silver crescent moon"),
            ("apron flaring", "white ruffled underskirt flaring"),
            ("her apron", "her navy-and-white lolita dress"),
            ("ahoge", "silver hair strand"),
            ("pale-blue blanket", "cozy lavender-silver starry blanket"),
            ("blue eyes", "sparkling lavender-violet eyes"),
        ],
    },
    "doubao": {
        "ref_img": ROOT_DIR / "assets" / "reference_doubao.png",
        "out_dir": SPRITES_ROOT / "skins" / "doubao",
        "raw_dir": Path.home() / ".pet" / "workbench" / "runs" / "expr100_raw_doubao",
        "char_desc": (
            "this exact chibi cyber-idol anime girl 'Doubao-chan' (bright violet-lavender high side-ponytail fading "
            "to glowing sky-cyan tips tied with a thick glowing cyan circular ring hair-tie, sparkling violet-purple eyes, "
            "futuristic white-violet-cyan idol outfit with wide flowing sleeves, tiny cyan ring logo on chest, ID badge lanyard, "
            "white pleated mini-skirt with violet-cyan ribbon tails, white-and-violet sneakers; keep hands free for each pose's gesture/prop)"
        ),
        "replacements": [
            ("tiny blue whale plushie", "cute tiny brown-haired chibi mascot plush doll"),
            ("large fluffy blue whale tail", "long flowing violet-to-cyan side ponytail"),
            ("soft blue whale tail", "flowing violet-cyan ponytail"),
            ("her whale tail", "her violet-cyan side ponytail"),
            ("whale tail", "violet-cyan side ponytail"),
            ("drooping whale ears", "drooping cyan ring ponytail"),
            ("whale ears", "glowing cyan ring hair-tie"),
            ("navy maid skirt", "white-and-cyan pleated cyber-idol skirt"),
            ("maid outfit", "white-violet-cyan cyber-idol outfit"),
            ("maid headband", "glowing cyan ring hair-tie"),
            ("headband", "cyan ring hair-tie"),
            ("apron flaring", "pleated cyber-idol skirt flaring"),
            ("her apron", "her white-violet idol top"),
            ("ahoge", "violet hair curl"),
            ("pale-blue blanket", "cozy glowing sky-cyan soft blanket"),
            ("blue eyes", "sparkling violet-purple eyes"),
        ],
    },
    "minimax": {
        "ref_img": ROOT_DIR / "assets" / "reference_minimax.png",
        "out_dir": SPRITES_ROOT / "skins" / "minimax",
        "raw_dir": Path.home() / ".pet" / "workbench" / "runs" / "expr100_raw_minimax",
        "char_desc": (
            "this exact chibi cheerful director anime girl 'MiniMax-chan' (bouncy coral-peach short wavy bob hair, "
            "crisp white-and-magenta captain/director beret with pink floral wave emblem and magenta bow, sparkling warm coral-amber eyes, "
            "white cropped director jacket with magenta trim over white blouse, pink ID badge lanyard, beige plaid pleated skirt, "
            "crossbody mini film clapperboard bag, tiny black handheld audio recorder at waist, white-and-magenta sneakers; "
            "keep hands free for each pose's specific gesture/prop rather than always holding the conch)"
        ),
        "replacements": [
            ("tiny blue whale plushie", "cute glowing coral-pink spiral sea conch plushie"),
            ("large fluffy blue whale tail", "bouncy coral-peach hair and pink jacket ribbons"),
            ("soft blue whale tail", "fluffy coral-peach bob hair and beret"),
            ("her whale tail", "her pink clapperboard bag and ribbon"),
            ("whale tail", "pink director jacket ribbon"),
            ("drooping whale ears", "tilted white-and-magenta beret"),
            ("whale ears", "white-and-magenta beret with pink bow"),
            ("navy maid skirt", "beige plaid pleated skirt"),
            ("maid outfit", "white-and-magenta director jacket and plaid skirt"),
            ("maid headband", "white-and-magenta director beret"),
            ("headband", "white-and-magenta beret"),
            ("apron flaring", "plaid skirt and white jacket flaring"),
            ("her apron", "her white director jacket"),
            ("ahoge", "coral-peach hair curl"),
            ("pale-blue blanket", "cozy warm strawberry-pink soft blanket"),
            ("blue eyes", "warm coral-amber eyes"),
        ],
    },
    "glm": {
        "ref_img": ROOT_DIR / "assets" / "reference_glm.png",
        "out_dir": SPRITES_ROOT / "skins" / "glm",
        "raw_dir": Path.home() / ".pet" / "workbench" / "runs" / "expr100_raw_glm",
        "char_desc": (
            "this exact chibi dark-haired scholarly maid anime girl 'GLM-chan' (lush jet-black long wavy hair fading "
            "subtly to dark indigo-blue at the tips, black-and-white ruffled maid headband with large layered black-and-white side bow "
            "and square dark emblem, calm deep amethyst-purple eyes, monochrome black-and-white gothic scholarly maid dress with white puff sleeves, "
            "black-and-white pleated apron skirt with geometric trim, white-and-black lace-up ankle boots; keep hands free for each pose's gesture/prop)"
        ),
        "replacements": [
            ("tiny blue whale plushie", "cute tiny plush monochrome black-and-white kitty"),
            ("large fluffy blue whale tail", "lush long flowing jet-black wavy hair"),
            ("soft blue whale tail", "silky jet-black wavy hair"),
            ("her whale tail", "her long jet-black wavy hair"),
            ("whale tail", "flowing jet-black hair"),
            ("drooping whale ears", "drooping black-and-white side bow"),
            ("whale ears", "black-and-white ruffled maid headband"),
            ("navy maid skirt", "monochrome black-and-white gothic maid skirt"),
            ("maid outfit", "monochrome black-and-white scholarly maid dress"),
            ("ahoge", "black hair strand"),
            ("pale-blue blanket", "cozy soft slate-gray knit blanket"),
            ("blue eyes", "calm deep amethyst-purple eyes"),
        ],
    },
    "chatgpt": {
        "ref_img": ROOT_DIR / "assets" / "reference_chatgpt.png",
        "out_dir": SPRITES_ROOT / "skins" / "chatgpt",
        "raw_dir": Path.home() / ".pet" / "workbench" / "runs" / "expr100_raw_chatgpt",
        "char_desc": (
            "this exact chibi white dragon-princess anime girl 'ChatGPT-chan' (ethereal pure snow-white wavy long hair "
            "with tiny ahoge, curved pearlescent white dragon horns, pointed elf ears, delicate silver-white rose hair ornament, "
            "translucent white dragon wings and large pearlescent white scaled dragon tail, soft lavender-violet eyes, "
            "flowing angelic white lace dragon-princess gown with draped chiffon sleeves, silver rose waist brooches, white ribbon sandals)"
        ),
        "replacements": [
            ("tiny blue whale plushie", "cute tiny glowing pale-blue cloud-spirit plushie"),
            ("large fluffy blue whale tail", "large pearlescent white scaled dragon tail"),
            ("soft blue whale tail", "pearlescent white dragon tail"),
            ("her whale tail", "her pearlescent white dragon tail"),
            ("whale tail", "pearlescent white dragon tail"),
            ("drooping whale ears", "drooping pointed elf ears and white dragon wings"),
            ("whale ears", "curved white dragon horns and silver rose"),
            ("navy maid skirt", "flowing angelic white lace gown skirt"),
            ("maid outfit", "angelic white lace dragon-princess gown"),
            ("maid headband", "pearlescent white dragon horns and silver rose"),
            ("headband", "white dragon horns"),
            ("apron flaring", "white lace gown flaring"),
            ("her apron", "her white lace gown"),
            ("pale-blue blanket", "cozy cloud-white feathery blanket"),
            ("blue eyes", "soft lavender-violet eyes"),
        ],
    },
    "gemini": {
        "ref_img": ROOT_DIR / "assets" / "reference_gemini.png",
        "out_dir": SPRITES_ROOT / "skins" / "gemini",
        "raw_dir": Path.home() / ".pet" / "workbench" / "runs" / "expr100_raw_gemini",
        "char_desc": (
            "this exact chibi cosmic fox-eared idol anime girl 'Gemini-chan' (vibrant starry indigo-blue wavy hair fading "
            "to luminous magenta-pink tips, fluffy indigo-purple fox/cat ears with soft pink inner fluff, small side hair buns, "
            "large holographic four-pointed star hairpin, sparkling heterochromia eyes with vivid magenta-purple right eye and warm golden-amber left eye, "
            "dazzling cosmic deep-purple white and gold idol dress with ruffled puff cuffs, starry ribbon sash with dangling four-pointed star charms, "
            "white lace socks, purple-gold Mary Jane shoes)"
        ),
        "replacements": [
            ("tiny blue whale plushie", "cute glowing holographic four-pointed star pillow plushie"),
            ("large fluffy blue whale tail", "lush starry indigo-to-pink wavy hair"),
            ("soft blue whale tail", "starry indigo-purple wavy hair"),
            ("her whale tail", "her starry indigo-pink wavy hair"),
            ("whale tail", "starry cosmic ribbon sash"),
            ("drooping whale ears", "drooping fluffy purple fox ears"),
            ("whale ears", "fluffy purple fox ears and holographic star hairpin"),
            ("navy maid skirt", "cosmic deep-purple and white starry idol skirt"),
            ("maid outfit", "cosmic purple-white-gold idol dress"),
            ("maid headband", "holographic four-pointed star hairpin"),
            ("headband", "star hairpin"),
            ("apron flaring", "starry purple-white skirt flaring"),
            ("her apron", "her cosmic purple idol dress"),
            ("ahoge", "indigo-purple hair curl"),
            ("pale-blue blanket", "cozy starry violet-galaxy blanket"),
            ("blue eyes", "heterochromia magenta-purple and golden-amber eyes"),
        ],
    },
    "qwen": {
        "ref_img": ROOT_DIR / "assets" / "reference_qwen.png",
        "out_dir": SPRITES_ROOT / "skins" / "qwen",
        "raw_dir": Path.home() / ".pet" / "workbench" / "runs" / "expr100_raw_qwen",
        "char_desc": (
            "this exact chibi Chinese blue-and-white porcelain anime girl 'Qwen-chan' (graceful periwinkle-blue wavy long hair "
            "with a delicate side braid, royal navy-blue and white porcelain beret with floral medallion, white lace ruffle and blue crystal tassels, "
            "sparkling sapphire-violet eyes, tiny gold earrings, exquisite Chinese blue-and-white porcelain (Qinghua ci) hanfu-lolita dress "
            "with wide royal-blue embroidered sleeves, white mandarin-collar bodice with gold frog buttons, blue porcelain waist sash with tassels, "
            "layered white ruffled lace hem, navy Mary Jane shoes; keep hands free for each pose's gesture/prop rather than always holding fan and bag)"
        ),
        "replacements": [
            ("tiny blue whale plushie", "cute tiny blue-and-white porcelain plush kitty"),
            ("large fluffy blue whale tail", "graceful periwinkle-blue wavy hair and silk tassels"),
            ("soft blue whale tail", "graceful periwinkle-blue wavy hair"),
            ("her whale tail", "her flowing periwinkle-blue hair and silk sash"),
            ("whale tail", "blue-and-white porcelain silk sash"),
            ("drooping whale ears", "tilted blue porcelain beret and tassels"),
            ("whale ears", "royal blue porcelain beret with floral medallion"),
            ("navy maid skirt", "blue-and-white porcelain hanfu-lolita skirt"),
            ("maid outfit", "blue-and-white porcelain hanfu-lolita dress"),
            ("maid headband", "blue-and-white porcelain beret"),
            ("headband", "blue porcelain beret"),
            ("apron flaring", "embroidered porcelain hanfu skirt flaring"),
            ("her apron", "her white mandarin-collar porcelain bodice"),
            ("ahoge", "periwinkle hair curl"),
            ("pale-blue blanket", "cozy embroidered sky-blue silk blanket"),
            ("blue eyes", "sparkling sapphire-violet eyes"),
        ],
    },
}


def adapt_prompt_for_skin(prompt: str, skin_cfg: dict) -> str:
    out = prompt
    for old, new in skin_cfg["replacements"]:
        out = out.replace(old, new)
    return out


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
    return Image.fromarray(rgba.astype(np.uint8))


def strip_divider_lines(matted: Image.Image) -> Image.Image:
    arr = np.array(matted)
    h, w, _ = arr.shape
    arr[:3, :, 3] = 0
    arr[-3:, :, 3] = 0
    arr[:, :3, 3] = 0
    arr[:, -3:, 3] = 0

    alpha = arr[:, :, 3]
    for y in range(int(h * 0.45), int(h * 0.55)):
        if (alpha[y, :] > 30).mean() > 0.82:
            arr[max(0, y - 2):min(h, y + 3), :, 3] = 0
    for x in range(int(w * 0.45), int(w * 0.55)):
        if (alpha[:, x] > 30).mean() > 0.82:
            arr[:, max(0, x - 2):min(w, x + 3), 3] = 0
    return Image.fromarray(arr)


def find_split_index(alpha: np.ndarray, axis: int) -> int:
    size = alpha.shape[1] if axis == 1 else alpha.shape[0]
    lo = int(size * 0.42)
    hi = int(size * 0.58)
    counts = (alpha > 24).sum(axis=0 if axis == 1 else 1)
    best_offset = int(np.argmin(counts[lo:hi]))
    return lo + best_offset


def keep_main_subject(quad: Image.Image) -> Image.Image:
    arr = np.array(quad)
    alpha = arr[:, :, 3]
    alpha[:2, :] = 0
    alpha[-2:, :] = 0
    alpha[:, :2] = 0
    alpha[:, -2:] = 0
    arr[:, :, 3] = alpha
    return Image.fromarray(arr)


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
    if not path.exists() or path.stat().st_size < 4500:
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


def build_sheet_prompt(items: list[dict], raw_out: Path, skin_cfg: dict) -> str:
    slots = ["Top-Left", "Top-Right", "Bottom-Left", "Bottom-Right"]
    pose_lines = []
    for slot, item in zip(slots, items):
        adapted = adapt_prompt_for_skin(item["prompt"], skin_cfg)
        pose_lines.append(f"{slot}: {adapted}")
    poses_joined = "; ".join(pose_lines)
    return (
        f"Use image_edit with input image '{skin_cfg['ref_img']}' to generate a clean 2x2 expression sprite sheet "
        f"(4 distinct full-body poses arranged in a 2x2 grid, NO grid lines, NO borders, NO text, NO letters, NO speech bubbles) "
        f"of {skin_cfg['char_desc']}. "
        f"Keep character proportions, head-to-body ratio, art style, hair, and outfit 100% consistent across all 4 quadrants. "
        f"The 4 quadrants are: {poses_joined}. "
        f"Full body centered in each quadrant with generous empty padding between all 4 characters so nothing overlaps, "
        f"clean anime cel-shaded outlines, avoid bright green on props or clothes, "
        f"completely flat uniform bright lime green (#00FF00) chroma-key background with zero floor shadow or gradient. "
        f"Save directly to '{raw_out}'."
    )


def generate_sheet(
    sheet_idx: int,
    items: list[dict],
    skin_cfg: dict,
    force: bool = False,
    max_retries: int = 2,
) -> tuple[int, bool, str]:
    ids = [it["id"] for it in items]
    out_dir: Path = skin_cfg["out_dir"]
    raw_dir: Path = skin_cfg["raw_dir"]
    targets = [out_dir / f"{eid}.png" for eid in ids]

    if not force and all(validate_png(t)[0] for t in targets):
        return sheet_idx, True, f"cached ({', '.join(ids)})"

    raw_dir.mkdir(parents=True, exist_ok=True)
    out_dir.mkdir(parents=True, exist_ok=True)

    last_err = "unknown"
    for attempt in range(1, max_retries + 2):
        raw_out = raw_dir / f"sheet_{sheet_idx:02d}_try{attempt}.png"
        if raw_out.exists():
            raw_out.unlink()

        prompt = build_sheet_prompt(items, raw_out, skin_cfg)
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
                timeout=120,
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
                # Immediately delete raw sheet to save disk space
                try:
                    raw_out.unlink()
                except Exception:
                    pass
                return sheet_idx, True, f"generated in {elapsed:.1f}s try={attempt} ({', '.join(ids)})"
            last_err = f"bad quadrants [{', '.join(bad)}] try={attempt}"
        except subprocess.TimeoutExpired:
            last_err = f"timeout try={attempt}"
        except Exception as e:
            last_err = f"exc({e}) try={attempt}"

    return sheet_idx, False, f"FAILED ({', '.join(ids)}): {last_err}"


def build_contact_sheet(expressions: list[dict], out_dir: Path, out_path: Path):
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
        bg_col = (232, 238, 248, 255) if (r + c) % 2 == 0 else (246, 249, 254, 255)
        draw.rectangle([x, y, x + cell - 1, y + cell + label_h - 1], fill=bg_col)
        p = out_dir / f"{item['id']}.png"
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
    parser.add_argument("--skin", type=str, default="deepseek", choices=list(SKINS.keys()))
    parser.add_argument("--workers", type=int, default=5)
    parser.add_argument("--force", action="store_true")
    parser.add_argument("--sheets", type=str, default="")
    parser.add_argument("--contact-sheet", type=str, default="")
    args = parser.parse_args()

    skin_cfg = SKINS[args.skin]
    assert skin_cfg["ref_img"].exists(), f"Missing reference image: {skin_cfg['ref_img']}"

    catalog = json.loads(CATALOG_PATH.read_text(encoding="utf-8"))
    expressions = catalog["expressions"]
    assert len(expressions) == 100, f"Expected 100 expressions, got {len(expressions)}"

    sheets = [(i // 4, expressions[i:i + 4]) for i in range(0, len(expressions), 4)]
    if args.sheets:
        wanted = {int(x.strip()) for x in args.sheets.split(",") if x.strip()}
        sheets = [s for s in sheets if s[0] in wanted]

    print(
        f"Starting [{args.skin}] 100-expression generator: {len(sheets)} sheets x 4 poses, workers={args.workers}",
        flush=True,
    )
    t_start = time.time()
    ok_count = 0
    failed = []

    with ThreadPoolExecutor(max_workers=args.workers) as pool:
        futs = {pool.submit(generate_sheet, idx, batch, skin_cfg, args.force): idx for idx, batch in sheets}
        done = 0
        for fut in as_completed(futs):
            done += 1
            idx, ok, msg = fut.result()
            mark = "✅" if ok else "❌"
            print(f"[{args.skin}] [{done:02d}/{len(sheets):02d}] {mark} sheet_{idx:02d}: {msg}", flush=True)
            if ok:
                ok_count += 1
            else:
                failed.append((idx, msg))

    total_time = time.time() - t_start
    print(f"[{args.skin}] Finished {ok_count}/{len(sheets)} sheets in {total_time:.1f}s (failed={len(failed)})", flush=True)

    if args.contact_sheet:
        build_contact_sheet(expressions, skin_cfg["out_dir"], Path(args.contact_sheet))

    # Clean empty raw dir
    try:
        if skin_cfg["raw_dir"].exists() and not any(skin_cfg["raw_dir"].iterdir()):
            skin_cfg["raw_dir"].rmdir()
    except Exception:
        pass

    if failed:
        for idx, msg in failed:
            print(f"  RETRY NEEDED [{args.skin}] sheet_{idx:02d}: {msg}", flush=True)
        sys.exit(1)


if __name__ == "__main__":
    main()
