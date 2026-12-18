---
metadata:
  created_on: 2026-10-07 07:04
  last_modified: 2026-12-18 12:45
  status: current
---

## `remarkable stroke`

Local v6 `.rm` operations; offline, requiring no cloud credentials or network access.

## `remarkable stroke inspect <file.rm>`

Print key-value lines `File`, `File Size`, `Total Blocks`, `Lines`, `Points`, tool/color counts in alphabetical tool and color order.

## `remarkable stroke export <file.rm>`

Convert to layered SVG on raw stdout, or write `--output` and emit `OK:`.

| Flag | Short | Type | Default | Behavior |
| --- | --- | --- | --- | --- |
| `--output` | `-o` | `string` | `""` | Write SVG to this path instead of stdout; overwrite an existing file. |
| `--width` | — | `float64` | `0` | Set canvas width in points only when both width and height are positive; otherwise 447.874 pt. |
| `--height` | — | `float64` | `0` | Set canvas height in points only when both width and height are positive; otherwise 595.275 pt. |

## `remarkable stroke compile <scene.json>`

Compile a declarative `InkScene` JSON file into a `.rm` file, or patch one named layer into an existing `.rm`. Emit `output`, optional `layer`, `layers`, `strokes`, `points`, `bytes`, `within_budget`.

| Flag | Short | Type | Default | Behavior |
| --- | --- | --- | --- | --- |
| `--output` | `-o` | `string` | — | Required destination `.rm` path (creates parent directories; overwrites existing). |
| `--layer` | — | `string` | — | Named layer to compile and patch into `--patch`; requires `--patch`. |
| `--patch` | — | `string` | — | Existing `.rm` file whose sibling layers are preserved verbatim; requires `--layer`. |

## `remarkable stroke render <file.rm>`

Render a local `.rm` file directly to PNG without PDF background or PDFium. Emit `OK:` plus `output`, `width`, `height`, `bytes`.

| Flag | Short | Type | Default | Behavior |
| --- | --- | --- | --- | --- |
| `--output` | `-o` | `string` | — | Required destination PNG path (creates parent directories; overwrites existing). |
| `--profile` | — | `string` | `remarkable2` | Hardware canvas (`remarkable2`, `paper-pro`, `paper-pro-move`). |
| `--orientation` | — | `string` | `portrait` | Page orientation (`portrait`, `landscape`). |
| `--dpi` | — | `int` | — | Positive output DPI; omit for profile native DPI (226, 229, or 264). |
| `--background` | — | `string` | `paper` | Canvas fill (`paper`, `white`, `transparent`). |
| `--grid` | — | `bool` | `false` | Overlay native coordinate grid and tick labels. |
| `--margins` | — | `bool` | `false` | Overlay page safe-margin guides. |
| `--layer` | — | `string` | — | Isolate named layer; repeatable to include multiple layers (default: visible layers). |
| `--crop` | — | `string` | — | Native coordinate crop `x,y,w,h` (`x` centered, `y` from top, `w`/`h` > 0). |

## `remarkable stroke swatch`

Generate a hardware calibration swatch `.rm` file. Emit `output`, `profile`, `orientation`, `layers`, `layer_names`, `strokes`, `points`, `bytes`.

| Flag | Short | Type | Default | Behavior |
| --- | --- | --- | --- | --- |
| `--output` | `-o` | `string` | — | Required destination `.rm` path (creates parent directories; overwrites existing). |
| `--profile` | — | `string` | — | Required hardware profile (`remarkable2`, `paper-pro`, `paper-pro-move`). |
| `--orientation` | — | `string` | `portrait` | Page orientation (`portrait`, `landscape`). |

## `remarkable stroke trace <image>`

Decompose a PNG, JPEG, or WebP raster image into layered native `.rm` strokes. Emit `output`, `preset`, `profile`, `orientation`, `layers`, `layer_names`, `strokes`, `points`, `bytes`, `within_budget`.

| Flag | Short | Type | Default | Behavior |
| --- | --- | --- | --- | --- |
| `--output` | `-o` | `string` | — | Required destination `.rm` path (creates parent directories; overwrites existing). |
| `--preset` | — | `string` | `pencil-sketch` | Decomposition preset (`line-art`, `pencil-sketch`, `painterly`, `color-wash`). |
| `--profile` | — | `string` | `remarkable2` | Target hardware profile (`remarkable2`, `paper-pro`, `paper-pro-move`). |
| `--orientation` | — | `string` | `portrait` | Page orientation (`portrait`, `landscape`). |
| `--fit` | — | `string` | `contain` | Image framing inside page margins (`contain`, `cover`). |
| `--max-strokes` | — | `int` | — | Override preset maximum stroke budget (`>= 1`). |
| `--max-points` | — | `int` | — | Override preset maximum point budget (`>= 1`). |
| `--seed` | — | `int` | — | Override deterministic unsigned 64-bit RNG seed. |
