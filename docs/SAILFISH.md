# Sailfish OS headless build and runtime notes

The non-GUI part of Sailfish Assistant ships as the `sailfish-assistant` command-line binary in `sailfish-assistant-<version>-<release>.aarch64.rpm`.

## Build the aarch64 RPM

Requirements: Docker with the `sailo-rs` image `registry.gitlab.com/whisperfish/sailo-rs/rust-aarch64-5.2.0.15:latest` (or compatible Sailfish SDK build image).

```bash
./mbuild.sh            # release build, writes sailfish-assistant-*.aarch64.rpm in repo root
./mbuild.sh --debug    # debug build
```

- Spec: `rpm/sailfish-assistant.spec`
- Source: copied into the container, built with `mb2 -n -t SailfishOS-5.2.0.15-aarch64 --no-snapshot=force build`
- Cache: `~/.cache/sailfish-assistant-sailfish/cache`
- RPM output: `~/.cache/sailfish-assistant-sailfish/out/` then copied to the repo root
- `mbuild.sh` bumps `Release:` in the spec on every build (RPM versioning `X.Y.Z-N`)

The resulting package installs:

```text
/usr/bin/sailfish-assistant
/usr/share/doc/sailfish-assistant/README.md
/usr/share/doc/sailfish-assistant/MCP_CONTRACT_0.1.md
```

## Runtime flags for Sailfish

On Sailfish OS (detected via `/etc/sailfish-release`) the defaults are chosen for the phone:

- **Timer backend:** `--timer-backend auto` (default) → `timed` on Sailfish, `memory` on PC. Explicitly pass `--timer-backend timed|memory` to override.
- **Notes database:** default Jolla Notes SQLite database `<HOME>/.local/share/com.jolla/notes/QML/OfflineStorage/Databases/8b63c31a7656301b3f7bcbbfef8a2b6f.sqlite` on Sailfish (PC: `notes-data/jolla-notes.sqlite`).
- **State dir:** default `<HOME>/.local/share/sailfish-assistant` on Sailfish (PC: off/session-only); stores `transcript.json`, `audit.json`, `packages.json`.
- `--timed-app-id <id>` changes the timed application name (default `sailfish_assistant`; must not contain hyphens).
- `--notes-db <path>` overrides the Jolla Notes SQLite database path.
- `--state-dir <dir>` overrides the state directory.
- `--llm-model <name> --llm-url http://127.0.0.1:<port>/v1` talks to a local OpenAI-compatible server (loopback only).
- `--llama-model <path.gguf>` uses embedded llama.cpp (only if binary built with `--features embedded-llama`; current RPM does not include it).
- `--install-package <package-dir>` installs a WASM/native plugin package (persisted with `--state-dir`/default Sailfish state).
- `--list-packages` / `--uninstall-package <id>` manage persisted package records.

On a fresh phone install, just run:

```bash
sailfish-assistant
```

It uses timed timers, the Jolla Notes database, and persisted state automatically.

## Verified on Xperia 10 IV (Sailfish OS 5.2.0.23, aarch64)

- `harbour`-free headless binary runs from `/home/defaultuser/sailfish-assistant-test`.
- `--timer-backend timed`: create produced `timed:209`, list showed it, cancel removed it, and `timedclient-qt5 --info` showed 0 remaining test events.
- Notes: Jolla Notes SQLite backend tested against a copy of the phone database (29 existing notes): list/get worked, create inserted at `pagenr = 1` and shifted existing pages, append preserved `pagenr`/`color`, and existing note text was preserved. Live database also verified read-only.
- Package install: the compiled `examples/wasm-example-plugin/package` passed `mcp-lint` and installed with `notes.read, notes.write` grants; persisted `packages.json` record matched the hash shown at install.
- Installed `sailfish-assistant-0.1.0-7.aarch64` via `devel-su rpm -Uvh`; copied the rebuilt example plugin package to `~/Documents/sailfish-assistant/plugins/example` and installed it with persisted grants (package hash `e1023a859fff`).
- Embedded llama.cpp model is **not** part of the Sailfish RPM yet (the optional `embedded-llama` feature is PC-tested); the HTTP adapter to a local server is available on Sailfish.

## Timed event details

`TimedBackend` calls:

- create: `timedclient-qt5 -b'TITLE=Dismiss' -e'APPLICATION=<app>;TITLE=<title>;ticker=<seconds>'` and parses `cookie is <N>`
- list/get: `timedclient-qt5 --info`, parsing blocks where `APPLICATION = '<app>'` (remaining seconds from `(T-<seconds> ...)`)
- cancel: `timedclient-qt5 -c<N>`, checking `deleted = true`
