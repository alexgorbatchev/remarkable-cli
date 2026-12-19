`remarkable` is a command-line tool for reMarkable owners and automation that browse cloud documents, inspect and author native v6 ink strokes, render standalone or PDF-backed previews, and publish notebooks, strokes, tags, and view settings.

| Painterly portrait ([source](examples/mona-lisa.jpg)) | Native `.rm` on reMarkable Paper Pro | Declarative scene ([JSON](examples/celestial-astrolabe.json) · [generator](examples/celestial-astrolabe.ts)) | Calibration swatch (`--grid --margins`) |
| :---: | :---: | :---: | :---: |
| ![Mona Lisa traced to 8,757 native .rm strokes and rendered offline](docs/assets/mona-lisa.png) | ![Native .rm painterly landscape opened on physical reMarkable Paper Pro](docs/assets/painterly-paper-pro.jpg) | ![Celestial astrolabe and compass rose compiled from declarative InkScene JSON](docs/assets/celestial-astrolabe.png) | ![Paper Pro calibration swatch rendered with coordinate grid and margin guides](docs/assets/calibration-swatch-grid.png) |

# What It Does

- **Find documents:** List folders, inspect native page IDs, search PDF text, and examine hyperlinks.
- **Export pages:** Download original PDF/RM bytes, render SVG/PNG previews, or save a verified native ZIP snapshot.
- **Author and preview native ink offline:** Compile declarative `InkScene` JSON (with per-layer patching), trace PNG/JPEG/WebP images into Gallery 3-calibrated painterly or pencil strokes, generate hardware calibration swatches, and render local `.rm` files directly to PNG with optional coordinate grids, margins, layer isolation, and crops—without cloud credentials or PDFium.
- **Transfer content:** Create blank native notebooks or PDFs with recovery evidence, push single-page strokes with compare-and-swap replacement or batch-import native strokes into initialized pages, and transfer mapped tags and viewport settings.
- **Automate:** Use `AGENT=1` for escaped TSV, key-value lines, explicit write states, and an embedded skill with topic references (including Paper Pro art authoring guidance).

# How It Works

- Read the embedded skill and the reference for the command you intend to run (`ink-art` covers native art workflows and Paper Pro brush/color physics).
- Author, trace, compile, inspect, and render `.rm` stroke files completely offline with `remarkable stroke` before touching the cloud.
- Pair with your desktop connection code for cloud operations, then identify documents by UUID, exact name, or folder path.
- Create blank native notebooks with `doc create` and push individual zero-based pages with `doc push`, or provide explicit mappings for multi-page stroke and settings transfers.
- Inspect exit status, stdout write state, and saved upload evidence before recovering a failed write.

# How it Really Works

- Credentials resolve from `--config`, `REMARKABLE_CONFIG`, an existing `$XDG_CONFIG_HOME/remarkable-cli/credentials`, then `~/.rmapi`. They are rmapi `key: value` lines; JSON is rejected. Pairing writes them with mode `0600`. Cloud operations can renew credentials.
- Downloads use hash-named files in `blobs/` beneath `--cache-dir`, `REMARKABLE_CACHE_DIR`, or `$XDG_CACHE_HOME/remarkable-cli` (`~/.cache/remarkable-cli` by default). The cache is never pruned automatically. Downloaded and cached bytes are checked against their content address, and a corrupt entry is downloaded again. `--no-cache` bypasses the cache; mutation verification downloads fresh bytes.
- Cloud operations make network requests; there is no local subscription or billing logic. Immutable blob requests recover at most three times. Root commits/authentication writes receive one transport attempt. Redirects, 90-second per-hop deadlines, command cancellation, and generation guards follow the embedded `global` reference.
- PDF operations use PDFium 8066, embedded in the executable. The first use extracts it to `pdfium-8066/` beneath `PDFIUM_BUNDLED_CACHE_DIR`, `$XDG_CACHE_HOME/pdfium-bundled`, or `~/.cache/pdfium-bundled`, and every use checks its SHA-256. `PDFIUM_LIB_PATH` selects an existing copy of the same release instead. Offline `stroke` commands (`inspect`, `export`, `compile`, `render`, `swatch`, `trace`) run purely in memory without PDFium, credentials, or network access.
- `stroke render` matches physical reMarkable Paper Pro ink behavior: opaque brushes (`paintbrush`, `marker`, `calligraphy`, `pencil`, `fineliner`) honor arbitrary 24-bit BGRA color overrides when their base color slot is `Highlight` (`9`) and composite with `SourceOver`, while `shader` and `highlighter` composite with subtractive `Multiply`. `stroke trace --preset painterly` applies Gallery 3 reflective color calibration (countering lavender drift on cool teals and lifting luminous highlights) automatically on color profiles and maps strictly to grayscale on `remarkable2`.
- PDF text extraction is text-layer extraction; handwriting and images are not OCR inputs. SVG exports contain handwriting only; PNG previews composite the background and strokes. Previews do not establish tablet editability.
- `doc sync` skips any existing output path. `--force` overwrites it; a skipped file does not establish freshness. Documents named with nothing, `.` or `..` are rejected, because their name is the export directory. PNG export needs a background PDF.
- Archives publish atomically into a new path, readable only by its owner, after checksum and root checks. Uploads durably save credential-free recovery evidence before staging and committing. Imports preserve destination PDF/content; settings transfers preserve all files except destination content.
- Normal data and write progress go to stdout; binary `doc cat` output stays binary. Returned errors print once on stderr; `--debug` traces each physical HTTP attempt on stderr. Agent help begins with an alert to read the embedded skill.
- Exit codes are `0` success, `1` invocation/other failure, `3` missing item/file/page, `4` missing/rejected credentials, `5` network/deadline/cloud failure, and `6` an uncertain or committed write failure. Typed joined causes prefer `6`, then `4`, `5`, `3`, `1`. Status `2` is unassigned; an unrecovered Rust panic exits `101`.

# Installation

Download the prebuilt archive for Linux, macOS, or Windows (amd64 or arm64) from [GitHub Releases](https://github.com/alexgorbatchev/remarkable-cli/releases/latest) and place `remarkable` on your `PATH`. For example, on macOS Apple Silicon:

```sh
curl -fsSL https://github.com/alexgorbatchev/remarkable-cli/releases/download/v1.6.0/remarkable_1.6.0_darwin_arm64.tar.gz | tar -xz -C ~/.local/bin remarkable
```

# Setup

- A reMarkable account and [desktop connection code](https://my.remarkable.com/device/desktop/connect) are required for pairing and cloud access. Supply your code to `remarkable auth pair`; keep the resulting credentials private.

# Quick Start

```sh
AGENT=1 remarkable skill
AGENT=1 remarkable skill reference cat documents
remarkable auth status
remarkable doc list --type DocumentType --query Daily --limit 10
remarkable doc inspect "2026 - Daily" --pages
remarkable doc cat "2026 - Daily" --page 0 --format pdf > daily.pdf
remarkable doc render "2026 - Daily" --page 0 --output page.png
```

Local native ink authoring, offline PNG preview, and cloud publishing:

```sh
remarkable stroke swatch -o swatch.rm --profile paper-pro
remarkable stroke render swatch.rm -o swatch.png --profile paper-pro --dpi 140 --grid --margins
remarkable stroke trace examples/mona-lisa.jpg -o mona-lisa.rm --preset painterly --profile paper-pro --fit cover
remarkable stroke render mona-lisa.rm -o preview.png --profile paper-pro --dpi 140
remarkable stroke compile examples/celestial-astrolabe.json -o astrolabe.rm
remarkable stroke compile examples/celestial-astrolabe.json -o astrolabe.rm --layer starfield --patch astrolabe.rm
remarkable doc create --title "Sketchbook" --pages 3 --orientation portrait --evidence create.json
remarkable doc push "Sketchbook" mona-lisa.rm --page 0 --replace
```

Local fixture inspection:

```sh
remarkable stroke inspect tests/fixtures/sample.rm
```

Sample Output:

```text
File: tests/fixtures/sample.rm
File Size: 258 bytes
Total Blocks: 3
Lines: 2
Points: 5
Tool: Ballpoint: 1 lines
Tool: Highlighter: 1 lines
Color: Black: 1 lines
Color: Highlight: 1 lines
```

# Options & Flags

Global options apply to every command except `--version`, which applies to the root.
Boolean options accept `--flag` and `--flag=false`. Integers accept decimal, `0x`, `0o`, `0b`, and leading-zero octal. A repeated option keeps its last value. Page indexes start at zero.

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--config <path>` | `-c` | `""` | Override credential file resolution. |
| `--cache-dir <path>` | — | `""` | Override download cache resolution. |
| `--debug` | — | `false` | Trace each HTTP attempt. |
| `--no-cache` | — | `false` | Bypass the download cache. |
| `--version` | `-v` | `false` | Print the raw version and newline. |
| `--help` | `-h` | `false` | Print command help. |

Each command's complete positional arguments, flag types/defaults, outputs, and side effects are embedded in exactly one reference. Run `AGENT=1 remarkable skill reference list` to select it, then `AGENT=1 remarkable skill reference cat <topic>`. These references are also readable under [skills/remarkable/references](./skills/remarkable/references).

`remarkable doc list`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--folder <id>` | — | `""` | Filter by parent folder ID. |
| `--type <type>` | — | `""` | Filter by native item type. |
| `--query <text>` | `-q` | `""` | Filter case-insensitive title substring. |
| `--limit <integer>` | — | `0` | Maximum items; nonpositive selects all. |

`remarkable doc inspect`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--pages` | — | `false` | Include native page IDs and stroke sizes. |

`remarkable doc search`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--word` | — | `false` | Match whole words. |

`remarkable doc links`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--page <index>` | — | `0` | Select the page. |

`remarkable doc cat`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--page <index>` | — | `0` | Select text/RM/SVG page; PDF streams the whole file. |
| `--format <format>` | — | `svg` | Choose `pdf`, `text`, `rm`, or `svg`. |

`remarkable doc render`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--page <index>` | — | `0` | Select the page. |
| `--dpi <integer>` | — | `200` | Resolution; nonpositive selects 200. |
| `--output <path>` | `-o` | `""` | Required PNG output; overwrite existing files. |

`remarkable doc sync`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--output-dir <path>` | `-o` | `.` | Export parent directory. |
| `--format <format>` | — | `png` | Choose `png`, `svg`, or `rm`. |
| `--dpi <integer>` | — | `200` | PNG resolution; nonpositive selects 200. |
| `--force` | `-f` | `false` | Overwrite existing page files. |

`remarkable doc archive`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--output <path>` | `-o` | `""` | Required new native ZIP path. |

`remarkable doc import`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--mapping <path>` | — | `""` | Required JSON source-file/page mapping. |

`remarkable doc push`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--page <index>` | — | — | Required 0-based destination page index. |
| `--replace` | — | `false` | Replace existing page strokes via generation-checked compare-and-swap. |

`remarkable doc create`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--title <text>` | — | `""` | Required nonblank display name. |
| `--folder <uuid>` | — | `""` | Destination collection; empty selects root. |
| `--pages <integer>` | — | `1` | Initialized blank page count (1–816). |
| `--orientation <mode>` | — | `portrait` | Choose `portrait` or `landscape`. |
| `--template <name>` | — | `Blank` | Nonblank page template name. |
| `--evidence <path>` | — | `""` | Required new recovery JSON path. |

`remarkable doc upload`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--title <text>` | — | `""` | Required nonblank display name. |
| `--folder <uuid>` | — | `""` | Destination collection; empty selects root. |
| `--evidence <path>` | — | `""` | Required new recovery JSON path. |
| `--initialize-pages` | — | `false` | Initialize native identities for 1–816 pages. |

`remarkable doc settings transfer`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--mapping <path>` | — | `""` | Required JSON source/destination page mapping. |
| `--replace-viewport` | — | `false` | Permit differing destination viewport settings. |

`remarkable stroke export`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--output <path>` | `-o` | `""` | Write SVG here instead of stdout. |
| `--width <number>` | — | `0` | Canvas width when both dimensions are positive. |
| `--height <number>` | — | `0` | Canvas height when both dimensions are positive. |

`remarkable stroke compile`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--output <path>` | `-o` | — | Required destination `.rm` path (overwrites existing). |
| `--layer <name>` | — | — | Compile and patch one named layer into `--patch`; requires `--patch`. |
| `--patch <path>` | — | — | Existing `.rm` file whose sibling layers stay verbatim; requires `--layer`. |

`remarkable stroke render`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--output <path>` | `-o` | — | Required destination PNG path (overwrites existing). |
| `--profile <profile>` | — | `remarkable2` | Hardware canvas (`remarkable2`, `paper-pro`, `paper-pro-move`). |
| `--orientation <mode>` | — | `portrait` | Page orientation (`portrait`, `landscape`). |
| `--dpi <integer>` | — | — | Positive output DPI; omit for profile native DPI (`226`, `229`, or `264`). |
| `--background <mode>` | — | `paper` | Canvas fill (`paper`, `white`, `transparent`). |
| `--grid` | — | `false` | Overlay native coordinate grid and tick labels. |
| `--margins` | — | `false` | Overlay page safe-margin guides. |
| `--layer <name>` | — | — | Isolate named layer (repeatable; default renders visible layers). |
| `--crop <x,y,w,h>` | — | — | Native coordinate crop (`x` centered, `y` from top, `w`/`h` > 0). |

`remarkable stroke swatch`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--output <path>` | `-o` | — | Required destination `.rm` path (overwrites existing). |
| `--profile <profile>` | — | — | Required hardware profile (`remarkable2`, `paper-pro`, `paper-pro-move`). |
| `--orientation <mode>` | — | `portrait` | Page orientation (`portrait`, `landscape`). |

`remarkable stroke trace`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--output <path>` | `-o` | — | Required destination `.rm` path (overwrites existing). |
| `--preset <preset>` | — | `pencil-sketch` | Decomposition preset (`line-art`, `pencil-sketch`, `painterly`, `color-wash`). |
| `--profile <profile>` | — | `remarkable2` | Target hardware profile (`remarkable2`, `paper-pro`, `paper-pro-move`). |
| `--orientation <mode>` | — | `portrait` | Page orientation (`portrait`, `landscape`). |
| `--fit <mode>` | — | `contain` | Image framing inside page margins (`contain`, `cover`). |
| `--max-strokes <integer>` | — | — | Override preset maximum stroke budget (`>= 1`). |
| `--max-points <integer>` | — | — | Override preset maximum point budget (`>= 1`). |
| `--seed <integer>` | — | — | Override deterministic unsigned 64-bit RNG seed. |

`remarkable completion bash`, `remarkable completion zsh`, `remarkable completion fish`, `remarkable completion powershell`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--no-descriptions` | — | `false` | Omit descriptions from generated completions. |

# Recovery and verification

Writes distinguish `staged`, `commit-unknown`, `committed`, and `verified`. Exit `6` means a root commit may have taken effect; use fresh evidence before creating another document or repeating a mutation. `doc upload-check` validates saved creation evidence without retrying creation. Command deadlines and SIGINT retain the last known write state.

The native HTTP transport does not expose most unsuccessful proxy CONNECT response statuses; those failures can exit `1` rather than `5`. DNS failures are classified through the transport's typed DNS predicate. Cloud accounts and tablet select/move/erase behavior require separate authorized verification.

The companion [native-import workflow](./AGENTS.md#agent-driven-native-import-check) creates a disposable initialized PDF, imports selected strokes, transfers settings, and saves previews and recovery evidence. It requires Bun 1.4.2+ and explicitly authorized cloud writes. Its `--binary` option selects the executable; its default is this project's `bin/remarkable`. A passed cloud check leaves tablet verification pending until the user checks navigation, editable handwriting, background preservation, and persistence after sync.

# License

[MIT](./LICENSE), copyright 2026 Alex Gorbatchev.
