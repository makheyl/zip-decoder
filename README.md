# Zip Decoder

A tool for opening and extracting compressed archives — ZIP, RAR, 7z and other common formats — from one place.

> **Status:** early development. The extraction engine and a dev CLI work; the desktop app is next.

## Build and test

Needs [Rust](https://rustup.rs).

```bash
cargo test --workspace                       # engine tests
cargo test --release -- --ignored            # 4.5 GiB ZIP64 test
cargo run -p gen_fixtures -- --large         # write test archives to fixtures/
cargo run -p zipdec -- list fixtures/small.zip   # also: test, extract <archive> [dest] [--password PW]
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
