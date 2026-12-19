---
metadata:
  created_on: 2026-12-18 16:04
  last_modified: 2026-12-18 16:04
  status: current
---

# Native Ink Art Authoring

Use this reference before creating illustrations, paintings, geometric artwork, or custom `.rm` scenes.

## Choose the right pipeline

- **Organic illustrations, paintings, landscapes, portraits**: never hand-plot raw vector polylines. Generate or obtain a raster reference image matching the page aspect ratio (3:4 portrait or 4:3 landscape for Paper Pro / rM2), then decompose it with `remarkable stroke trace <image> -o <out.rm> --preset <preset> --profile <profile>`:
  - `painterly` (Paper Pro / Paper Pro Move): five coarse-to-fine opaque tapered `paintbrush` passes with structure-tensor flow, dark-silhouette `calligraphy` contours, and Gallery 3 reflective color calibration.
  - `pencil-sketch` (rM2 grayscale or monochrome studies): multi-scale tonal `pencil` modeling with clean highlight exclusion.
  - `color-wash`: quantized translucent `shader` / `highlighter` washes with crisp ink outlines.
  - `line-art`: Sobel/hysteresis thinned centerlines with curvature and edge-strength pressure modulation.
- **Geometric, architectural, pattern, diagram, or procedural art**: author a declarative `InkScene` JSON (`remarkable stroke compile`) with named brushes, primitives, symmetry/grid groups, and procedural fills (`parallel-hatch`, `cross-hatch`, `contour-hatch`, `stipple`, `shader-wash`). Iterate one layer without touching siblings via `--layer <name> --patch <existing.rm>`.

## Offline QA and cloud publishing loop

1. Always render locally before any cloud write:
   `AGENT=1 remarkable stroke render <file.rm> -o <preview.png> --profile <profile> --dpi 140`
   (add `--grid`, `--margins`, `--layer <name>`, or `--crop x,y,w,h` to inspect alignment or isolate layers).
2. Visually open and inspect the rendered PNG. Fix framing, color separation, or stroke density locally before pushing.
3. Create a blank native notebook once—no dummy PDF or mapping file needed:
   `AGENT=1 remarkable doc create --title "<title>" --pages <n> --orientation <portrait|landscape> --evidence <path>`
4. Push or iterate individual 0-based pages directly:
   `AGENT=1 remarkable doc push <doc-id> <file.rm> --page <index> [--replace]`
   Verify the destination page index before passing `--replace`.

## Verified Paper Pro hardware physics

Empirically verified on physical reMarkable Paper Pro hardware (keep local renders and scenes aligned):

- **Full 24-bit BGRA works on every opaque brush**: `paintbrush`, `marker`, `calligraphy`, `pencil`, `mechanical-pencil`, `ballpoint`, and `fineliner` all render arbitrary custom `[0x84, 0x01, B, G, R, A]` colors on stock firmware **only when `PenColor` is `Highlight` (`9`)**. Any other base `PenColor` (e.g. `Black = 0`) ignores the extension and renders the base pen color. Keep alpha in `1..=254` (`254` for opaque); `0` and `255` trigger fallback opacity. `stroke compile` and `stroke trace` apply this automatically for `InkColor::Rgba` on color profiles while keeping `remarkable2` strictly grayscale.
- **Opaque `SourceOver` vs. subtractive `Multiply`**: all opaque brushes composite `SourceOver` (light strokes cover dark ones cleanly with zero overlap rings—paint glowing suns, mist, or highlights directly over darker underpainting). `shader` and `highlighter` composite with subtractive `Multiply` between separate strokes, causing dark overlap bands and muddy shadows; use opaque tapered `paintbrush` for multi-pass color layering, or use a **single continuous serpentine `shader` stroke** for a flat translucent fill with zero self-overlap bands.
- **Real per-point dynamics**: hardware honors per-point width, pressure, and tangent/tilt angle cleanly down to hairline tips (including variable-width `shader`). Taper entry/exit widths and pressures for painterly brushwork rather than blunt constant-width strokes.
- **Gallery 3 reflective e-ink color**: matte CMYW capsules shift muted slate-teals toward lavender-grey under warm room light and compress bright highlight contrast against warm midtones. `stroke trace --preset painterly` compensates automatically (anti-lavender cyan-green shift on cool hues + highlight shoulder lift above `L = 0.78`). When choosing manual RGBA colors in `InkScene`, boost cool teal/cyan chroma slightly greener and push bright focal highlights closer to warm paper-cream.
- **Coordinates and budgets**: native X is centered (`[-width/2, +width/2]`), Y runs `0..height` top-down (`paper-pro` `1620x2160@229`, `paper-pro-move` `954x1696@264`, `remarkable2` `1404x1872@226`). Keep artwork within ~`8,000` strokes / `120,000` points (~`1 MB`) for fast opening and editing on the tablet.
