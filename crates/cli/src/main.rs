//! zipdec list|test|extract|recover <archive> [options]

use std::process::ExitCode;
use zipdec_engine::{
    Archive, BruteSpec, CancelToken, ExtractRequest, OpenOptions, Progress, RecoverOutcome, RecoverProgress, RecoverRequest, Report,
};

const USAGE: &str = "usage: zipdec list|test|extract|recover <archive> [options]\n  extract [dest]           extract into dest (default: a folder next to the archive)\n  recover                  recover a lost password (archives you own)\n  --password PW            password for an encrypted archive\n  --encoding LABEL         for non-UTF-8 names, e.g. shift_jis, gbk, big5\n  --force                  extract even if the archive looks like a zip bomb\n  recover options: --wordlist FILE  --charset CHARS  --min N  --max N (default 1..=4 digits+letters)";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut take = |flag: &str| {
        args.iter().position(|a| a == flag).map(|i| {
            args.remove(i);
            if i < args.len() { args.remove(i) } else { String::new() }
        })
    };
    let password_text = take("--password");
    let password = password_text.clone().map(String::into_bytes);
    let encoding = take("--encoding");
    let wordlist = take("--wordlist");
    let charset = take("--charset");
    let min_len = take("--min").and_then(|s| s.parse().ok());
    let max_len = take("--max").and_then(|s| s.parse().ok());
    let force = args.iter().position(|a| a == "--force").map(|i| args.remove(i)).is_some();
    let (Some(cmd), Some(path)) = (args.first(), args.get(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };

    if cmd == "recover" {
        return recover(path, encoding, wordlist, charset, min_len, max_len);
    }
    let mut archive = match Archive::open_with(path, &OpenOptions { encoding, password: password_text }) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("Cannot open {path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let progress = |p: &Progress| {
        let mb_s = p.bytes_done as f64 / 1e6 / p.elapsed.as_secs_f64().max(1e-3);
        eprint!("\r{}/{} entries, {:.1} MB/s   ", p.entries_done, p.entries_total, mb_s);
    };
    let cancel = CancelToken::default();
    let report = match cmd.as_str() {
        "list" => {
            let s = archive.summary();
            if s.recovered {
                println!("Warning: the archive index is damaged; these entries were found by scanning the file.");
            }
            for e in archive.entries() {
                println!("{:>14} {:>14} {:<10} {}{}", e.size, e.compressed_size, e.method, if e.encrypted { "*" } else { "" }, e.name);
            }
            println!("{} entries ({} files, {} folders), {} bytes -> {} compressed", s.entry_count, s.file_count, s.dir_count, s.total_size, s.compressed_size);
            return ExitCode::SUCCESS;
        }
        "test" => archive.test(password.as_deref(), &progress, &cancel, &()),
        "extract" => {
            let dest = args.get(2).map(Into::into).unwrap_or_else(|| archive.default_dest());
            archive.extract(&ExtractRequest { dest, password, allow_bomb: force, ..Default::default() }, &progress, &cancel, &())
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    print_report(&report);
    if report.is_clean() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn recover(
    path: &str,
    encoding: Option<String>,
    wordlist: Option<String>,
    charset: Option<String>,
    min_len: Option<usize>,
    max_len: Option<usize>,
) -> ExitCode {
    let brute = Some(BruteSpec {
        charset: charset.unwrap_or_else(|| "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ".into()),
        min_len: min_len.unwrap_or(1),
        max_len: max_len.unwrap_or(4),
    });
    let req = RecoverRequest { wordlist: wordlist.map(Into::into), brute };
    let progress = |p: &RecoverProgress| {
        let rate = p.tried as f64 / p.elapsed.as_secs_f64().max(1e-3);
        match p.total {
            Some(t) => eprint!("\r{}/{} tried, {:.0}/s      ", p.tried, t, rate),
            None => eprint!("\r{} tried, {:.0}/s      ", p.tried, rate),
        }
    };
    match zipdec_engine::recover(path, &OpenOptions { encoding, password: None }, &req, &progress, &CancelToken::default()) {
        Ok(RecoverOutcome::Found(pw)) => {
            eprintln!();
            println!("Password found: {pw}");
            ExitCode::SUCCESS
        }
        Ok(RecoverOutcome::Exhausted) => {
            eprintln!();
            println!("Not found. Try a larger wordlist or a wider --charset / --max.");
            ExitCode::FAILURE
        }
        Ok(RecoverOutcome::Cancelled) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("\n{e}");
            ExitCode::FAILURE
        }
    }
}

fn print_report(r: &Report) {
    if let Some(w) = &r.bomb_warning {
        println!("Not extracted: {w}\nRun again with --force to extract anyway.");
        return;
    }
    eprintln!();
    println!("ok: {}, skipped: {}, failed: {}, bytes: {}{}", r.ok, r.skipped.len(), r.failed.len(), r.bytes, if r.cancelled { " (cancelled)" } else { "" });
    for i in &r.renamed {
        println!("  {} -> saved as {}", i.name, i.reason);
    }
    for i in r.skipped.iter().chain(&r.failed) {
        println!("  {}: {}", i.name, i.reason);
    }
}
