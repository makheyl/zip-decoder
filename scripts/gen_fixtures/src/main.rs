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
    gen_fixtures::damaged_index(&dir.join("damaged_index.zip"))?;
    gen_fixtures::shift_jis(&dir.join("shift_jis.zip"))?;
    gen_fixtures::windows_unsafe(&dir.join("windows_unsafe.zip"))?;
    gen_fixtures::bomb(&dir.join("bomb_1g.zip"))?;
    gen_fixtures::split_concat(dir, "split_concat", 400)?;
    gen_fixtures::split_spanned(dir, "split_spanned", 400)?;
    gen_fixtures::sevenz(&dir.join("solid.7z"), gen_fixtures::SevenZ::Solid)?;
    gen_fixtures::sevenz(&dir.join("encrypted.7z"), gen_fixtures::SevenZ::Encrypted)?;
    gen_fixtures::tar(&dir.join("photos.tar.gz"), gen_fixtures::Pack::Gzip)?;
    gen_fixtures::single(&dir.join("notes.txt.xz"), gen_fixtures::Pack::Xz)?;
    gen_fixtures::short_zipcrypto(&dir.join("short_zipcrypto.zip"))?;
    gen_fixtures::short_aes(&dir.join("short_aes.zip"))?;
    if std::env::args().any(|a| a == "--large") {
        gen_fixtures::zip64_large(&dir.join("zip64_4_5g.zip"), 4_608 << 20)?;
    }
    println!("fixtures written to {} (password: {})", dir.display(), gen_fixtures::PASSWORD);
    Ok(())
}
