---
name: remarkable
description: Use when operating the remarkable CLI for cloud documents, native handwriting, ink art and illustration, rendering, authentication, or local .rm files.
author: alexgorbatchev
metadata:
  created_on: 2026-09-30 09:29
  last_modified: 2026-12-18 16:04
  status: current
---

## Execution rules

- Set `AGENT=1` on every invocation. Before running a command, print its reference
  (indexed below); headings give exact positionals (`<required>`, `[optional]`), and
  commands accept only their listed options plus global flags. Groups print help.
- Resolve documents with `doc list` and pass IDs. `<id-or-name>` also accepts an exact
  case-sensitive display name or a slash-separated folder/document path (quote spaces).
  An ambiguous name fails with exit 1 and a stderr table `ID`, `FOLDER`, `REACHABLE`
  (`no`: no path reaches it); pick the ID, or narrow with `doc list --folder <ID>`.
  Deleted/trashed items and their descendants are excluded.
- Page indexes (`--page`, search, mappings, link targets) are 0-based: tablet/PDF page - 1.
- Agent output: tables are TSV with headers, key-value output is `key: value`, trees are
  indented `*` bullets, search/link results have no header. Cells, labels, values,
  snippets, link text and `doc sync` paths escape characters failing Go's `unicode.IsPrint`,
  `\` and invalid UTF-8 with Go escapes, reversible with `strconv.UnquoteChar`. A failed
  read exits nonzero, never as empty output.
- `doc search`, `doc links`, `doc cat --format pdf|text`, `doc render` and PNG `doc sync`
  need the document's background PDF and fail with the document ID without one. Native
  stroke export works regardless. `doc render` composites background and strokes to PNG;
  `doc cat` SVG and `stroke export` hold strokes only; `stroke render` renders local `.rm`
  files directly to PNG offline.
- Redirect `doc cat` binary output to a file. Keep stderr separate; `--debug` logs go there.
- Errors go to stderr once, prefixed `ERR: ` (agent) or `[ERROR] ` (human). Invocation
  errors (bad flags, argument counts, values rejected before cloud or file access) print
  usage first; failures after a command starts do not.
- Obtain the user's code before `auth pair`, which overwrites credentials. Keep tokens
  private; cloud commands may renew and persist credentials. Rejected or missing
  credentials end their error with the `remarkable auth pair <code>` instruction and the
  `https://my.remarkable.com/device/desktop/connect` URL.
- `doc sync` skips any existing path; use `--force` after cloud or DPI changes, since
  `skipped` means present, not fresh.
- Before authoring native ink art, illustrations, or custom `.rm` scenes, read the `ink-art`
  reference (`AGENT=1 remarkable skill reference cat ink-art`).
- If an installed binary rejects a listed command or option, check `--version` and use
  that binary's own `AGENT=1 remarkable skill` and references.

## Exit status

| Status | Meaning |
| --- | --- |
| `0` | Success. |
| `1` | Invocation error, a name matching several items (pass an ID), or any other failure. |
| `3` | A named document, item, upload evidence target, local file or directory does not exist, or `--page` exceeds the document. |
| `4` | Credentials are missing, empty, or rejected (HTTP 401/403): pair again. |
| `5` | Cloud or proxy unreachable, timed out, cut off, or HTTP 5xx/408/429: retry later. A refused TLS handshake or certificate exits 1. |
| `6` | A write sent its root commit (`commit-unknown`, `committed`): inspect fresh evidence before recovery or further creation. |

With several causes: 6, then 4, 5, 3; `staged` exits by cause. Status 2 is never used; an unrecovered panic exits 101.

## Write states

`doc create`, `doc import`, `doc push`, `doc upload`, and `doc settings transfer` report `state`:

- `verified`: root commit, native byte comparison, and associations passed.
- `staged`: nothing committed (unreferenced blobs may exist); includes generation
  conflicts and destination changes found after preflight.
- `commit-unknown`: root commit attempted, result unconfirmed.
- `committed`: root succeeded, verification failed.

`doc create`, `doc import`, `doc push`, and `doc upload` reject preflight conflicts
(existing page content, `expected_sha256` mismatch, existing title) with an error and
no state.

## References

Each reference is the complete contract of its commands: positionals, every flag with
shorthand, type and default, formats, output, and side effects.
`remarkable skill reference list` lists every topic with its commands.

| Print with | Read before |
| --- | --- |
| `AGENT=1 remarkable skill reference cat auth` | `auth`, `auth pair`, `auth status`, `auth token`: pairing, credentials, connectivity, bearer tokens. |
| `AGENT=1 remarkable skill reference cat completion` | `completion`, `completion bash`, `completion zsh`, `completion fish`, `completion powershell`: shell completion scripts. |
| `AGENT=1 remarkable skill reference cat documents` | `doc`, `doc list`, `doc tree`, `doc inspect`, `doc search`, `doc links`: finding documents, page counts, PDF text search, hyperlinks. |
| `AGENT=1 remarkable skill reference cat global` | `remarkable` and `help`: global flags, credential and cache locations, environment variables, HTTP timeouts, retries, redirects. |
| `AGENT=1 remarkable skill reference cat ink-art` | Art authoring: workflow selection, offline QA loop, and Paper Pro hardware brush/color physics. |
| `AGENT=1 remarkable skill reference cat native` | `doc archive`, `doc import`, `doc push`: native ZIP snapshots, stroke imports, and single-page stroke push. |
| `AGENT=1 remarkable skill reference cat pages` | `doc cat`, `doc render`, `doc sync`: PDF, text, `.rm`, SVG, and PNG page output. |
| `AGENT=1 remarkable skill reference cat settings` | `doc settings`, `doc settings transfer`: page tag and viewport transfer. |
| `AGENT=1 remarkable skill reference cat strokes` | `stroke`, `stroke inspect`, `stroke export`, `stroke compile`, `stroke render`, `stroke swatch`, `stroke trace`: local `.rm` inspection, compilation, PNG/SVG preview, calibration swatches, and raster tracing. |
| `AGENT=1 remarkable skill reference cat upload` | `doc create`, `doc upload`, `doc upload-check`: blank native notebooks, new PDF documents, and recovery evidence. |

## `remarkable skill`

Print this file, including frontmatter, byte-for-byte in either mode, offline.

## `remarkable skill install <dir>`

Copy this skill and its references with Git to `<dir>/remarkable`; refuses an existing
destination and prints `installed: <path>`.

## `remarkable skill reference`

Reference group: `list`, `cat`.

## `remarkable skill reference list`

Offline TSV `TOPIC`, `COMMAND` (a table in human mode), topics by name, commands in
reference order.

## `remarkable skill reference cat <topic>`

Print the reference for `<topic>` byte-for-byte, offline. An unknown topic is an
invocation error.

## Contributing fixes

When you verify a bug in this tool or a mismatch between this skill and the tool, fix it in
<https://github.com/alexgorbatchev/remarkable-cli> with a regression test that fails without the fix, and open a
pull request. Use a minimal sanitized reproduction; keep raw logs, transcripts, credentials, private
endpoints and caller data out of the pull request.
