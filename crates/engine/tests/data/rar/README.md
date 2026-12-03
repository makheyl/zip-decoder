# RAR test archives

Copied from the [`unrar`](https://crates.io/crates/unrar) crate's test data (v0.5.8,
MIT OR Apache-2.0). This project can't create RAR files: the UnRAR license forbids using it
to build a RAR compressor, and no RAR tool is used here.

| File | Contents |
| --- | --- |
| `version.rar` | `VERSION` = `unrar-0.4.0` |
| `crypted.rar` | `.gitignore`, encrypted, password `unrar` |
| `solid.rar` | a solid archive |
| `comment-hpw-password.rar` | encrypted file list ("-hp"), password `password` |
