//! Writes every fixture into `fixtures/` (gitignored).
//! Usage: gen_fixtures [--large]   (--large adds a 4.5 GiB-uncompressed ZIP64 archive)

use std::path::Path;

fn main() -> zip::result::ZipResult<()> {
    let dir = Path::new("fixtures");
    std::fs::create_dir_all(dir)?;
    gen_fixtures::small(&dir.join("small.zip"))?;
    gen_fixtures::many_entries(&dir.join("many_100k.zip"), 100_000)?;
    gen_fixtures::aes(&dir.join("aes256.zip"))?;
    gen_fixtures::zipcrypto(&dir.join("zipcrypto.zip"))?;
    gen_fixtures::zip_slip(&dir.join("zip_slip.zip"))?;
    gen_fixtures::corrupt_crc(&dir.join("corrupt_crc.zip"))?;
    gen_fixtures::truncated(&dir.join("truncated.zip"))?;
    if std::env::args().any(|a| a == "--large") {
        gen_fixtures::zip64_large(&dir.join("zip64_4_5g.zip"), 4_608 << 20)?;
    }
    println!("fixtures written to {} (password: {})", dir.display(), gen_fixtures::PASSWORD);
    Ok(())
}
