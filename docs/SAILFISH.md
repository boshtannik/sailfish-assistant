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

- `--timer-backend timed` uses Sailfish `timedclient-qt5` (events get application `<timed_app_id>`, default `sailfish_assistant`; ids look like `timed:<cookie>`). Default on PC is `memory`.
- `--timed-app-id <id>` changes the timed application name (must not contain hyphens; `timed` rejects hyphenated application names).
- `--notes-dir <dir>` maps notes to a directory of plain `.txt` files. On Sailfish pass e.g. `--notes-dir /home/defaultuser/Documents/AssistantNotes` or the actual notes directory.
- `--state-dir <dir>` persists `transcript.json`, `audit.json`, and `packages.json` (installed packages/grants).
- `--llm-model <name> --llm-url http://127.0.0.1:<port>/v1` talks to a local OpenAI-compatible server (loopback only).
- `--install-package <package-dir>` installs a WASM/native plugin package (with persisted grants if `--state-dir` is set).
- `--list-packages` / `--uninstall-package <id>` manage persisted package records.

## Verified on Xperia 10 IV (Sailfish OS 5.2.0.23, aarch64)

- `harbour`-free headless binary runs from `/home/defaultuser/sailfish-assistant-test`.
- `--timer-backend timed`: create produced `timed:209`, list showed it, cancel removed it, and `timedclient-qt5 --info` showed 0 remaining test events.
- Notes: `note new PhoneNote | hello from sailfish` wrote `/tmp/sa-phone-notes/PhoneNote.txt` with the expected text.
- Package install: the compiled `examples/wasm-example-plugin/package` passed `mcp-lint` and installed with `notes.read, notes.write` grants; persisted `packages.json` record matched the hash shown at install.
- Embedded llama.cpp model is **not** part of the Sailfish RPM yet (the optional `embedded-llama` feature is PC-tested); the HTTP adapter to a local server is available on Sailfish.

## Timed event details

`TimedBackend` calls:

- create: `timedclient-qt5 -b'TITLE=Dismiss' -e'APPLICATION=<app>;TITLE=<title>;ticker=<seconds>'` and parses `cookie is <N>`
- list/get: `timedclient-qt5 --info`, parsing blocks where `APPLICATION = '<app>'` (remaining seconds from `(T-<seconds> ...)`)
- cancel: `timedclient-qt5 -c<N>`, checking `deleted = true`
