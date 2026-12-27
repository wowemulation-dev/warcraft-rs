//! Rewrite WDC5 DB2 files through the serializer.
//!
//! Usage: cargo run -p wow-cdbc --example wdc5_rewrite -- <file.db2>...

use std::env;
use std::fs;
use std::process::ExitCode;
use wow_cdbc::Wdc5Table;

fn main() -> ExitCode {
    let paths: Vec<String> = env::args().skip(1).collect();
    if paths.is_empty() {
        eprintln!("usage: wdc5_rewrite <file.db2>...");
        return ExitCode::from(2);
    }
    for path in paths {
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(err) => {
                eprintln!("read {path}: {err}");
                return ExitCode::FAILURE;
            }
        };
        let table = match Wdc5Table::parse_bytes(&bytes) {
            Ok(table) => table,
            Err(err) => {
                eprintln!("parse {path}: {err}");
                return ExitCode::FAILURE;
            }
        };
        let rewritten = match table.to_bytes() {
            Ok(bytes) => bytes,
            Err(err) => {
                eprintln!("serialize {path}: {err}");
                return ExitCode::FAILURE;
            }
        };
        if let Err(err) = fs::write(&path, &rewritten) {
            eprintln!("write {path}: {err}");
            return ExitCode::FAILURE;
        }
        println!(
            "{path}: {} records -> {} bytes",
            table.record_count(),
            rewritten.len()
        );
    }
    ExitCode::SUCCESS
}
