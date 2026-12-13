#!/usr/bin/env python3
"""
Generate Oxide browser branding: "th" in VCR OSD style
Phosphor green on black, scanline effect, pixel-perfect monospace
"""

from PIL import Image, ImageDraw, ImageFont
import os

# Canvas settings
WIDTH = 1024
HEIGHT = 512
BG_COLOR = (10, 10, 10)  # Deep charcoal, not pure black
PHOSPHOR_GREEN = (0, 255, 65)  # Classic VCR phosphor green
SCANLINE_COLOR = (0, 40, 10, 40)  # Subtle scanlines

# Create image
img = Image.new('RGBA', (WIDTH, HEIGHT), BG_COLOR)
draw = ImageDraw.Draw(img)

# VCR OSD style pixel font - 8x8 bitmap for "t" and "h"
# Each char is 8x8 pixels, scaled up
SCALE = 16  # 8px * 16 = 128px per character
CHAR_W = 8 * SCALE
CHAR_H = 8 * SCALE
SPACING = 4 * SCALE  # Space between chars

# 8x8 bitmap font for lowercase "t" and "h"
# 1 = pixel on, 0 = pixel off
FONT_8x8 = {
    't': [
        "00111100",
        "00011000",
        "00011000",
        "00011000",
        "00011000",
        "00011000",
        "00011000",
        "00011000",
    ],
    'h': [
        "00000000",
        "11000000",
        "11000000",
        "11111100",
        "11001100",
        "11001100",
        "11001100",
        "11001100",
    ],
}

# Calculate total width of "th"
total_width = CHAR_W * 2 + SPACING
start_x = (WIDTH - total_width) // 2
start_y = (HEIGHT - CHAR_H) // 2

def draw_char(char, x, y):
    """Draw a single 8x8 character scaled up"""
    bitmap = FONT_8x8.get(char, [])
    for row_idx, row in enumerate(bitmap):
        for col_idx, pixel in enumerate(row):
            if pixel == '1':
                px = x + col_idx * SCALE
                py = y + row_idx * SCALE
                # Draw scaled pixel as rectangle
                draw.rectangle(
                    [px, py, px + SCALE - 1, py + SCALE - 1],
                    fill=PHOSPHOR_GREEN
                )

# Draw "t"
draw_char('t', start_x, start_y)
# Draw "h"
draw_char('h', start_x + CHAR_W + SPACING, start_y)

# Add scanline effect
for y in range(0, HEIGHT, 2 * SCALE // 8):  # Every 2 pixels at original scale
    draw.line([(0, y), (WIDTH, y)], fill=SCANLINE_COLOR[:3], width=1)

# Add subtle vignette
vignette = Image.new('RGBA', (WIDTH, HEIGHT), (0, 0, 0, 0))
vignette_draw = ImageDraw.Draw(vignette)
for i in range(50):
    alpha = int(15 * (i / 50) ** 2)
    vignette_draw.rectangle(
        [i, i, WIDTH - i, HEIGHT - i],
        outline=(0, 0, 0, alpha)
    )
img = Image.alpha_composite(img, vignette)

# Add a single "dead pixel" artifact - signature of authenticity
img.putpixel((WIDTH - 20, 20), (255, 0, 0, 255))

# Save
output_path = os.path.join(os.path.dirname(__file__), "oxide-branding-th.png")
img.save(output_path, "PNG")
print(f"Saved branding to {output_path}")

# Also create a favicon version (32x32)
favicon_img = Image.new('RGBA', (32, 32), BG_COLOR)
favicon_draw = ImageDraw.Draw(favicon_img)
FAV_SCALE = 2  # 8*2 = 16px per char
FAV_CHAR_W = 8 * FAV_SCALE
FAV_START_X = (32 - (FAV_CHAR_W * 2 + 2 * FAV_SCALE)) // 2
FAV_START_Y = (32 - 8 * FAV_SCALE) // 2

def draw_char_fav(char, x, y):
    bitmap = FONT_8x8.get(char, [])
    for row_idx, row in enumerate(bitmap):
        for col_idx, pixel in enumerate(row):
            if pixel == '1':
                px = x + col_idx * FAV_SCALE
                py = y + row_idx * FAV_SCALE
                favicon_draw.rectangle(
                    [px, py, px + FAV_SCALE - 1, py + FAV_SCALE - 1],
                    fill=PHOSPHOR_GREEN
                )

draw_char_fav('t', FAV_START_X, FAV_START_Y)
draw_char_fav('h', FAV_START_X + FAV_CHAR_W + 2 * FAV_SCALE, FAV_START_Y)

favicon_path = os.path.join(os.path.dirname(__file__), "favicon.png")
favicon_img.save(favicon_path, "PNG")
print(f"Saved favicon to {favicon_path}")

print("Done!")