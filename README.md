# Zip Decoder

A tool for opening and extracting compressed archives — ZIP, RAR, 7z and other common formats — from one place.

> **Status:** early development. The engine, a dev CLI and a desktop app (open, browse, select, extract with progress and cancel, password and file-conflict prompts, zip bomb warning, damaged-archive recovery, split archives (.z01… and .001…), filename encodings, Windows-safe names, preview, filter, integrity test, recent archives, light/dark theme) work.

Shortcuts: **Ctrl/Cmd+O** open, **Ctrl/Cmd+E** extract, **Ctrl/Cmd+F** filter, **Esc** cancel. Logs are written to the app's log folder (Home screen → "Open log folder").

## Build and test

Needs [Rust](https://rustup.rs).

```bash
cargo test --workspace                       # engine tests
cargo test --release -- --ignored            # 4.5 GiB ZIP64 test
cargo run -p gen_fixtures -- --large         # write test archives to fixtures/
cargo run -p zipdec -- list fixtures/small.zip   # also: test, extract <archive> [dest] [--password PW] [--encoding shift_jis] [--force]
```

Windows build: every push to GitHub builds an installer and a portable `.exe` (Actions → the run → "zip-decoder-windows" artifact). They're unsigned, so Windows SmartScreen shows "unknown publisher" the first time: click **More info → Run anyway**.

Desktop app (Tauri + React, needs Node 24):

```bash
cd app && npm install
npm run tauri dev            # run the app
npm test                     # frontend tests
```

## Planned formats

| Format | Extensions |
| --- | --- |
| ZIP | `.zip`, `.jar`, `.apk` |
| RAR | `.rar` (v4 and v5) |
| 7-Zip | `.7z` |
| TAR | `.tar` |
| Gzip / Bzip2 / XZ / Zstandard | `.gz`, `.tgz`, `.bz2`, `.xz`, `.zst` |
| Others | `.cab`, `.iso`, `.lz`, `.lzma` |

## Planned features

- Detect the archive type from the file contents, not only the extension
- List an archive's contents without extracting it
- Extract all files or selected ones
- Password-protected archives
- Multi-part / split archives
- Safe extraction: block path traversal (`../`) and zip bombs

## License

Not chosen yet.
