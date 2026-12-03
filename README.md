# Zip Decoder

A desktop tool for opening and extracting compressed archives (ZIP, 7z, RAR, TAR and more) from one place.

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

## Formats

| Format | Extensions | Notes |
| --- | --- | --- |
| ZIP | `.zip`, `.jar`, `.apk`, split `.z01…`/`.zip.001…` | ZIP64, AES and ZipCrypto, Deflate/Deflate64/BZip2/LZMA/Zstd/XZ/PPMd |
| 7-Zip | `.7z`, split `.7z.001…` | AES-256, encrypted file lists, solid archives |
| RAR | `.rar`, multi-volume `.partN.rar` | Extraction only (v4 and v5), via the UnRAR library |
| TAR | `.tar`, `.tar.gz`/`.tgz`, `.tar.bz2`, `.tar.xz`, `.tar.zst` | Links are listed but not extracted |
| Single files | `.gz`, `.bz2`, `.xz`, `.zst` | Unpacked next to the original, like `gunzip` |

The format is detected from the file's contents, not its name.

RAR support uses the UnRAR source code, whose license allows extracting RAR archives but not
using it to create a RAR-compatible compressor.

## Features

- Detect the archive type from the file contents, not only the extension
- List an archive's contents without extracting it
- Extract all files or selected ones
- Password-protected archives
- Multi-part / split archives
- Preview text and images without extracting; filter by name; test integrity
- Recover what's readable from damaged or truncated archives
- Safe extraction: block path traversal (`../`) and zip bombs

## License

Not chosen yet.
