//! zipdec list|test|extract <archive> [dest] [--password PW]

use std::process::ExitCode;
use zipdec_engine::{Archive, CancelToken, ExtractRequest, Progress, Report};

const USAGE: &str = "usage: zipdec list|test|extract <archive> [dest] [--password PW]";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let password = args.iter().position(|a| a == "--password").map(|i| {
        args.remove(i);
        if i < args.len() { args.remove(i).into_bytes() } else { Vec::new() }
    });
    let (Some(cmd), Some(path)) = (args.first(), args.get(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let mut archive = match Archive::open(path) {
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
            for e in archive.entries() {
                println!("{:>14} {:>14} {:<10} {}{}", e.size, e.compressed_size, e.method, if e.encrypted { "*" } else { "" }, e.name);
            }
            println!("{} entries ({} files, {} folders), {} bytes -> {} compressed", s.entry_count, s.file_count, s.dir_count, s.total_size, s.compressed_size);
            return ExitCode::SUCCESS;
        }
        "test" => archive.test(password.as_deref(), &progress, &cancel),
        "extract" => {
            let dest = args.get(2).map(Into::into).unwrap_or_else(|| archive.path().with_extension(""));
            archive.extract(&ExtractRequest { dest, password, ..Default::default() }, &progress, &cancel)
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    print_report(&report);
    if report.is_clean() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn print_report(r: &Report) {
    eprintln!();
    println!("ok: {}, skipped: {}, failed: {}, bytes: {}{}", r.ok, r.skipped.len(), r.failed.len(), r.bytes, if r.cancelled { " (cancelled)" } else { "" });
    for i in r.skipped.iter().chain(&r.failed) {
        println!("  {}: {}", i.name, i.reason);
    }
}
