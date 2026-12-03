# Zip Decoder

A desktop tool for opening and extracting compressed archives (ZIP, 7z, RAR, TAR and more) from one place.

> **Status:** early development. The engine, a dev CLI and a desktop app (open, browse, select, extract with progress and cancel, password and file-conflict prompts, zip bomb warning, damaged-archive recovery, split archives (.z01… and .001…), filename encodings, Windows-safe names, preview, filter, integrity test, recent archives, light/dark theme, password recovery) work.

## Download (Windows)

Every push to `main` builds the Windows app automatically. There's no release page yet, so the
files come from the latest build:

1. Sign in to GitHub and open the
   [latest successful CI run](https://github.com/makheyl/zip-decoder/actions/workflows/ci.yml?query=branch%3Amain+is%3Asuccess).
2. Click the top run, scroll to **Artifacts** and download **zip-decoder-windows**.
3. Unzip it. It contains two files; use either one:
   - `Zip Decoder_<version>_x64-setup.exe`: installer. Installs for your user only (no admin
     rights needed), adds a Start menu entry, and offers Zip Decoder in **Open with** for
     `.zip`, `.7z`, `.rar` and `.tar` files.
   - `Zip Decoder (portable).exe`: runs without installing.
4. The app isn't code-signed yet, so the first time Windows shows **"Windows protected your
   PC"**. Click **More info → Run anyway**.

Needs Windows 10 or 11 (64-bit), which normally include the WebView2 runtime the app uses. If
it's missing, the installer downloads it; the portable `.exe` needs it already installed.
GitHub keeps each build's files for 90 days.

There's no macOS or Linux download yet; build from source (below).

## Using it

Shortcuts: **Ctrl/Cmd+O** open, **Ctrl/Cmd+E** extract, **Ctrl/Cmd+F** filter, **Esc** cancel. Logs are written to the app's log folder (Home screen → "Open log folder").

## Build and test

Needs [Rust](https://rustup.rs).

```bash
cargo test --workspace                       # engine tests
cargo test --release -- --ignored            # 4.5 GiB ZIP64 test
cargo run -p gen_fixtures -- --large         # write test archives to fixtures/
cargo run -p zipdec -- list fixtures/small.zip   # also: test, extract <archive> [dest] [--password PW] [--encoding shift_jis] [--force]
```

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
- Recover a lost password for an archive **you own**

## Password recovery

For archives you own but have forgotten the password to. **Recover password** (on an encrypted
archive, or from the "Forgot it?" link on the password prompt) tries a built-in list of common
passwords, an optional wordlist file, and brute-force combinations up to a length you choose. It
stops at the first match and shows an estimate before it starts.

This recovers weak, short or common passwords only. AES ZIP, 7z and RAR run the password through
a deliberately slow step (a few thousand guesses a second), so long or unusual passwords stay out
of reach — the tool is honest about this rather than pretending otherwise. From the terminal:
`zipdec recover <archive> [--wordlist FILE] [--charset CHARS] [--max N]`.

## License

Not chosen yet.
