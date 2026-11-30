---
metadata:
  created_on: 2026-10-07 07:04
  last_modified: 2026-11-30 14:00
  status: current
---

## `remarkable`

Invoke without a subcommand for root help. Global flags apply to any command.
All commands accept `--help` / `-h`; only the root accepts `--version` / `-v`.
Supplying a boolean flag enables it; `--flag=false` disables it. A repeated flag keeps
its last value. Integers accept decimal, `0x`, `0o`, `0b`, and leading-zero octal.

| Flag | Short | Type | Default | Behavior |
| --- | --- | --- | --- | --- |
| `--config` | `-c` | `string` | `""` | Override credentials file path. |
| `--cache-dir` | — | `string` | `""` | Override the content-addressed download cache: downloaded manifests and files (metadata, PDFs, strokes) named by hash in `blobs/`. It holds no credentials and is never pruned; deleting it only forces fresh downloads. |
| `--debug` | — | `bool` | `false` | Log each cloud API request attempt to stderr as `[API #N] METHOD PATH (FILE) -> STATUS (TIME)`, or `-> ERR: KIND (TIME)` when it fails. |
| `--no-cache` | — | `bool` | `false` | Bypass the download cache: cloud commands neither read nor write it. |
| `--help` | `-h` | `bool` | `false` | Print help; agent help starts with the instruction to read this skill. |
| `--version` | `-v` | `bool` | `false` | Print only the raw version and a newline. |

Resolve credentials in this order: `--config`, `REMARKABLE_CONFIG`, an existing
`$XDG_CONFIG_HOME/remarkable-cli/credentials` (default XDG base: `~/.config`),
then `~/.rmapi`; without that XDG file or an override, pairing writes `~/.rmapi`.
Credentials use rmapi `devicetoken: ...` and `usertoken: ...` lines; JSON is rejected.
The former XDG `config.json` filename is no longer selected automatically.

Resolve the cache in this order: `--cache-dir`, `REMARKABLE_CACHE_DIR`,
`$XDG_CACHE_HOME/remarkable-cli` (default XDG base: `~/.cache`). Set `REMARKABLE_HOST`
only to direct cloud and authentication requests to an alternate endpoint.
`AGENT` also accepts `true` and `yes`, ignoring case and surrounding whitespace.

HTTP policy is identical in normal/debug modes: 90 seconds per attempt for headers and
complete body, bounded by the command context. Hashed blob GET and replayable PUT to
`/sync/v3/files/<64-hex-hash>` get at most three attempts for timeouts,
disconnected/truncated responses, and HTTP 408/429/500/502/503/504. Replay preserves
bytes/headers; successful blob bodies are fully buffered before exposure. Downloaded and
cached bytes are checked against their content address; a corrupt cache entry is
downloaded again. Backoff is 250 ms then 500 ms, overridden by valid `Retry-After` seconds/HTTP-date. Cancellation interrupts
requests, body reads, and waits. Root/authentication/other routes get one transport
attempt. Read-only GET/HEAD and replayable blobs follow redirects; the tenth redirect
fails. Other writes return redirects directly. The cloud library still renews rejected
authentication. Generation checks and verification remain mandatory.

PDF operations use the PDFium library embedded in the executable, extracted on first
use to `pdfium-8066/` in `PDFIUM_BUNDLED_CACHE_DIR` (default
`$XDG_CACHE_HOME/pdfium-bundled`, then `~/.cache/pdfium-bundled`). `PDFIUM_LIB_PATH`
selects an existing copy of the same release instead.

## `remarkable help [command]`

Print root help or a space-separated command path, e.g. `remarkable help doc render`.
