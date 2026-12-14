//! Workspace automation tasks for Kakusu.
//!
//! Intentionally depends on zero networking Rust crates so `cargo deny check`
//! guarantees the entire workspace lockfile contains no HTTP/TLS libraries.

use std::env;

use anyhow::{Result, bail};

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("fetch-models") => {
            println!("xtask fetch-models: model manifest & SHA-256 pins land in M1.");
            Ok(())
        }
        Some("help") | None => {
            print_usage();
            Ok(())
        }
        Some(other) => {
            print_usage();
            bail!("unknown xtask subcommand: {other}");
        }
    }
}

fn print_usage() {
    println!("Usage: cargo xtask <command>");
    println!();
    println!("Commands:");
    println!("  fetch-models   Download SHA-256 pinned OCR models into models/ (M1)");
}
