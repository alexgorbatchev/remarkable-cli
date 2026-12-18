---
metadata:
  created_on: 2026-10-07 07:04
  last_modified: 2026-12-18 12:12
  status: current
---

## `remarkable doc archive <id-or-name>`

Save a complete native snapshot as a ZIP at an explicit output path.

| Flag | Short | Type | Default | Behavior |
| --- | --- | --- | --- | --- |
| `--output` | `-o` | `string` | `""` | Required nonempty ZIP destination; preserve every existing path, including one created during export. |

Require an existing parent with hard-link support. Write a `0600` temporary ZIP beside the
destination and publish only after verification. Export every manifest entry (requiring
`.content`/`.metadata`): `files/<original-native-name>` (unchanged bytes including PDF,
pagedata, strokes, deleted-page files, and unknown attachments), `evidence/document.docSchema`,
and `evidence/snapshot.json` (`format_version` 1, `document_id`, `document_hash`, `root`,
`manifest_sha256`, `files`). Fetch everything fresh, verify SHA-256/sizes and manifest
address, and recheck the pinned root after download; any root change fails.

Emit `state: verified`, `output`, `document_id`, `document_hash`, `root_hash`, `generation`,
`manifest_sha256`, then agent TSV `NAME`, `HASH`, `SHA256`, `BYTES`. Five-minute timeout.
Errors remove temp data and preserve existing outputs; inspect path if stdout fails.

## `remarkable doc import <destination-uuid>`

Import local v6 `.rm` files into initialized destination pages using a mapping JSON file.
Preserve bytes, layers, coordinates, destination PDF, and `.content`; update `lastModified`.

| Flag | Short | Type | Default | Behavior |
| --- | --- | --- | --- | --- |
| `--mapping` | — | `string` | `""` | Required nonempty JSON array mapping stroke paths to 0-based page indexes, with optional `expected_sha256` for CAS replacement. |

Mapping format (paths absolute or relative to mapping directory):

```json
[
  {"source": "page-000.rm", "page": 0},
  {"source": "page-457.rm", "page": 457, "expected_sha256": "<64-hex>"}
]
```

Require `source`/`page` per row; reject unknown fields, empty mappings, duplicate/invalid
indexes, missing/malformed files, and invalid `expected_sha256`. Require initialized unique
page IDs (`doc create`, `doc upload --initialize-pages`, or tablet-opened docs). Without
`expected_sha256`, existing handwriting/text/annotations conflict; metadata-only files may be
replaced. With `expected_sha256` (64 lowercase hex), preflight requires the destination `.rm`
to match that exact SHA-256 with no cloud writes on mismatch.

Stage files/manifests, generation-check commit, broadcast, and freshly verify all bytes and
associations (5-minute timeout). Emit `state`, `uploaded` per verified file, and TSV `PAGE`,
`PAGE ID`, `SOURCE`, `STATE`. Test tablet editability separately on a disposable document.

## `remarkable doc push <id-or-name> <file.rm>`

Push a single local v6 `.rm` file onto an initialized 0-based page index without a mapping
file. Validate `<file.rm>` offline before credentials or network; preserve `.content`,
`.pagedata`, PDF, and other pages, updating metadata `lastModified`.

| Flag | Short | Type | Default | Behavior |
| --- | --- | --- | --- | --- |
| `--page` | — | `int` | — | Required 0-based destination page index. |
| `--replace` | — | `bool` | `false` | Inspect current page SHA-256 and replace via generation-checked compare-and-swap. |

```sh
AGENT=1 remarkable doc push "Sketchbook" page0.rm --page 0 --replace
```

Resolves `<id-or-name>` by UUID, exact display name, or folder path; requires a document with
initialized unique page IDs (out-of-bounds `--page` exits 3). Without `--replace`, existing
handwriting, text, or annotations fail preflight with zero cloud writes (metadata-only files
may be replaced). With `--replace`, inspects the fresh destination `.rm` SHA-256 (if present)
and guards the commit against both destination manifest changes and root generation conflicts,
rejecting concurrent cloud edits safely without manual hash copying.

Five-minute timeout. Emit `state`, `document_id`, `page`, `page_id`, `source`, `sha256`,
optional `replaced_sha256` (when replacing an existing `.rm`), and `uploaded` per verified
file. Uncertain or committed write failures exit 6; inspect destination before retrying.
