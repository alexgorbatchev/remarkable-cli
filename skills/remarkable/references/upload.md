---
metadata:
  created_on: 2026-10-07 07:04
  last_modified: 2026-12-18 12:12
  status: current
---

## `remarkable doc create`

Create a blank native notebook (`fileType: "notebook"`, no `.pdf`) with a fresh UUID and
format-2 initialized `cPages`. Reject exact live title collisions in the destination folder.

| Flag | Short | Type | Default | Behavior |
| --- | --- | --- | --- | --- |
| `--title` | — | `string` | `""` | Required nonblank title without control characters. |
| `--folder` | — | `string` | `""` | Existing, live collection UUID; empty selects root. |
| `--pages` | — | `int` | `1` | Initialized blank pages (1-816). |
| `--orientation` | — | `string` | `portrait` | Page orientation: `portrait` or `landscape`. |
| `--template` | — | `string` | `Blank` | Nonblank template name without control characters. |
| `--evidence` | — | `string` | `""` | Required new JSON file; preserve existing paths. |

```sh
AGENT=1 remarkable doc create --title "Sketchbook" --pages 4 --orientation landscape --evidence create.json
AGENT=1 remarkable doc upload-check create.json
```

Uploads `.pagedata`, `.metadata`, and `.content` with unique page UUIDs, fresh `author_uuid`,
requested orientation/template, and `native_pages: initialized` (no PDF redirections). Shares
the five-minute timeout, preflight checks, generation-checked commit, fresh verification, and
durable `0600` evidence lifecycle with `doc upload`. Emits the upload fields plus `file_type`,
`orientation`, and `template`. Ready for `doc push` and `doc import` without opening on tablet.

## `remarkable doc upload <pdf>`

Create a separate PDF with a fresh UUID, preserving existing documents and PDF bytes/links.
Require a title and new recovery JSON path with an existing parent. Any live item with the
exact, case-sensitive title in `--folder` conflicts; choose a distinct title.

| Flag | Short | Type | Default | Behavior |
| --- | --- | --- | --- | --- |
| `--title` | — | `string` | `""` | Required nonblank title without control characters. |
| `--folder` | — | `string` | `""` | Existing, live collection UUID; empty selects root. |
| `--evidence` | — | `string` | `""` | Required new JSON file; preserve existing paths. |
| `--initialize-pages` | — | `bool` | `false` | Create one native page per PDF page (1-816 pages). |

```sh
AGENT=1 remarkable doc upload planner.pdf --title "Planner migration" --evidence upload.json --initialize-pages
AGENT=1 remarkable doc upload-check upload.json
```

Validate PDF/page count; upload `.pdf`, `.metadata`, `.content`, `.pagedata`. Without
`--initialize-pages`, `native_pages: pending-tablet-initialization` persists: open on tablet,
sync, and run `doc inspect --pages` before `doc import`. With `--initialize-pages`,
`native_pages: initialized` assigns format-2 UUID page IDs, PDF redirections `0..N-1`, `Blank`
templates, tablet page order, and a fresh `author_uuid`; >816 pages fails before preflight.

Five-minute timeout. Preflight uses fresh root/metadata; commit checks that hash/generation
and fails on concurrent change. Emit stdout progress: `state`, `document_id`, `title`,
`folder`, `pages`, `document_hash`, `root_hash`, `generation`, `evidence`, `native_pages`,
`next_step`, and `uploaded` per verified attachment. `generation` is preflight; `root_hash` is
intended. Write credential-free `0600` evidence before staging and atomically refresh before
commit; retain JSON and run `upload-check` before retrying (a retry allocates a new UUID).

## `remarkable doc upload-check <evidence>`

Validate recovery JSON before credentials: PDFs require UUID plus `.pdf`, `.metadata`,
`.content`, `.pagedata`; notebooks (`file_type: "notebook"`) require `.metadata`, `.content`,
`.pagedata`, `native_pages: initialized`, and valid orientation/template. Initialized records
require unique page UUIDs and an `author_uuid` distinct from document/page IDs. Within five
minutes, freshly confirm UUID, document hash, attachment set, sizes, and SHA-256 against an
unchanged root; for initialized records, confirm `author_uuid`, `page_ids`, and PDF
redirections (or notebook `fileType`, orientation, templates, and absent redirections). Print
fields with `state: verified` without modifying cloud or evidence. Missing UUID, changed root
or document, or differing bytes/identities fails nonzero; inspect before retrying creation.
