//! CLI `sigma-ab` — A/B boot slot manager.

use clap::{Parser, Subcommand};
use sigmaos_ab_boot::{AbBoot, AbError};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "sigma-ab", about = "SigmaOS A/B boot slot manager")]
struct Cli {
    /// State path (default: ~/.local/share/sigmaos/ab-boot.json).
    #[arg(long, global = true)]
    db: Option<PathBuf>,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Show both slots and the active pointer.
    Status,
    /// Stage a boot image hash into a slot and make it pending.
    Stage { slot: String, hash: String },
    /// Report the running system healthy (marks active slot good).
    MarkGood,
    /// Confirm a specific slot healthy (e.g. booted fallback).
    Confirm { slot: String },
    /// Report a boot failure (decrements tries, may roll back).
    MarkBad,
    /// Which slot the bootloader should load now.
    BootSlot,
    /// Set try-boot budget.
    SetTries { n: u32 },
}

fn db_path(cli: &Option<PathBuf>) -> PathBuf {
    cli.clone()
        .or_else(AbBoot::default_path)
        .unwrap_or_else(|| PathBuf::from("ab-boot.json"))
}

fn load(cli: &Option<PathBuf>) -> Result<AbBoot, AbError> {
    AbBoot::load(&db_path(cli))
}

fn save(cli: &Option<PathBuf>, m: &AbBoot) -> Result<(), AbError> {
    m.save(&db_path(cli))
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn state_name(s: sigmaos_ab_boot::SlotState) -> &'static str {
    use sigmaos_ab_boot::SlotState::*;
    match s {
        Unbooted => "unbooted",
        TryBoot => "try-boot",
        Good => "good",
        Bad => "bad",
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::init();
    let cli = Cli::parse();
    match cli.command {
        Commands::Status => {
            let m = load(&cli.db)?;
            for (name, s) in &m.slots {
                let mark = if *name == m.active { "*" } else { " " };
                println!(
                    "{} slot {}: {} tries_left={} hash={}",
                    mark,
                    name,
                    state_name(s.state),
                    s.tries_left,
                    if s.hash.is_empty() { "-" } else { &s.hash }
                );
            }
            println!(
                "boot: {}  max_tries: {}",
                m.boot_slot().unwrap_or_default(),
                m.max_tries
            );
        }
        Commands::Stage { slot, hash } => {
            let mut m = load(&cli.db)?;
            m.stage(&slot, &hash, now())?;
            save(&cli.db, &m)?;
            println!("staged {} into slot {} (pending try-boot)", hash, slot);
        }
        Commands::MarkGood => {
            let mut m = load(&cli.db)?;
            m.mark_good(now())?;
            save(&cli.db, &m)?;
            println!("slot {} confirmed good", m.active);
        }
        Commands::Confirm { slot } => {
            let mut m = load(&cli.db)?;
            m.confirm(&slot, now())?;
            save(&cli.db, &m)?;
            println!("slot {} confirmed good", slot);
        }
        Commands::MarkBad => {
            let mut m = load(&cli.db)?;
            let d = m.mark_bad(now())?;
            save(&cli.db, &m)?;
            match d {
                sigmaos_ab_boot::BootDecision::RetrySame => println!("boot failed; retry allowed"),
                sigmaos_ab_boot::BootDecision::RolledBack(s) => {
                    println!("slot exhausted; rolled back to {}", s)
                }
                sigmaos_ab_boot::BootDecision::NoFallback => {
                    println!("slot exhausted; no good fallback")
                }
            }
        }
        Commands::BootSlot => {
            let m = load(&cli.db)?;
            match m.boot_slot() {
                Ok(s) => println!("{}", s),
                Err(e) => {
                    eprintln!("{}", e);
                    std::process::exit(1);
                }
            }
        }
        Commands::SetTries { n } => {
            let mut m = load(&cli.db)?;
            m.max_tries = n;
            save(&cli.db, &m)?;
            println!("max_tries = {}", n);
        }
    }
    Ok(())
}
