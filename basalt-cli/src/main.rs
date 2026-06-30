//! # basalt
//!
//! CLI entry point for Basalt.
//!
//! Parses arguments with [Clap](https://docs.rs/clap) and dispatches to
//! [`BasaltEngine`](basalt_core::BasaltEngine) methods in `basalt-core`.
//! This crate is intentionally thin — no business logic lives here.

use anyhow::{anyhow, Result};
use basalt_core::BasaltEngine;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "basalt", version = "0.1.0", about = "Multi-distribution Linux execution layer")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Interactive configuration setup
    Init,
    /// View/change configuration (e.g. basalt config [key] [value])
    Config {
        /// Key to query or set (e.g. global.mode)
        key: Option<String>,
        /// Value to set
        value: Option<String>,
    },
    /// Show current system status
    Status,
    /// Install a package inside container
    Install {
        /// Name of the package
        pkg: String,
        /// Specific distro container to install into
        #[arg(short, long)]
        distro: Option<String>,
    },
    /// Remove a package inside container
    Remove {
        /// Name of the package
        pkg: String,
        /// Specific distro container to remove from
        #[arg(short, long)]
        distro: Option<String>,
    },
    /// Search packages across all enabled distros
    Search {
        /// Name of the package to search
        pkg: String,
    },
    /// Update all enabled distro containers
    Update,
    /// Execute command inside container
    #[command(trailing_var_arg = true)]
    Run {
        /// Specific distro container to run in
        #[arg(short, long)]
        distro: Option<String>,
        /// Command and arguments to execute
        #[arg(required = true, allow_hyphen_values = true)]
        cmd: Vec<String>,
    },
    /// Merge CLI/GUI tool onto the host environment
    Merge {
        /// Target binary or GUI application to merge
        target: String,
    },
    /// Remove merged host integration for target
    Unmerge {
        /// Target binary or GUI application to unmerge
        target: String,
    },
    /// List all merged applications/tools
    ListMerged,
    /// Open an interactive shell inside a distro container
    Shell {
        /// Distro name
        distro: String,
    },
    /// Locate a binary inside containers
    Which {
        /// Name of the binary
        binary: String,
    },
    /// Verify system readiness and diagnose issues
    Doctor,
    /// Start a distro container
    Start {
        /// Distro name
        distro: String,
    },
    /// Stop a distro container
    Stop {
        /// Distro name
        distro: String,
    },
    /// Restart a distro container
    Restart {
        /// Distro name
        distro: String,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    // 1. Pre-check for Escape hatch: basalt <distro> -c "<cmd>"
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 4 && args[2] == "-c" {
        let distro = &args[1];
        let cmd_str = &args[3];
        let supported = ["ubuntu", "debian", "fedora", "archlinux", "arch"];
        if supported.contains(&distro.to_lowercase().as_str()) {
            let engine = BasaltEngine::load().await.map_err(|e| {
                anyhow!("Engine initialization error (is basalt initialized?): {}", e)
            })?;
            let cmd_with_args = vec!["sh".to_string(), "-c".to_string(), cmd_str.clone()];
            engine.run_cmd(Some(distro), &cmd_with_args).await?;
            return Ok(());
        }
    }

    // 2. Parse CLI
    let cli = Cli::parse();

    let cmd = match cli.command {
        Some(c) => c,
        None => {
            println!();
            println!("  \x1b[1;36m┌┐ ┌─┐┌─┐┌─┐┬  ┌┬┐\x1b[0m");
            println!("  \x1b[1;36m├┴┐├─┤└─┐├─┤│   │ \x1b[0m");
            println!("  \x1b[1;36m└─┘┴ ┴└─┘┴ ┴┴─┘ ┴ \x1b[0m");
            println!();
            println!("  \x1b[90mJust a rock-solid package manager.\x1b[0m");
            println!();
            println!("  Run \x1b[1mbasalt --help\x1b[0m to view available commands.");
            println!();
            return Ok(());
        }
    };

    // Special case: 'init' and 'doctor' don't require loaded config
    match cmd {
        Commands::Init => {
            let mut engine = BasaltEngine::load_without_config().await?;
            engine.run_init().await?;
            return Ok(());
        }
        Commands::Doctor => {
            let engine = BasaltEngine::load_without_config().await?;
            engine.doctor().await?;
            return Ok(());
        }
        _ => {}
    }

    // Normal commands require loaded config
    let mut engine = match BasaltEngine::load().await {
        Ok(e) => e,
        Err(e) => {
            eprintln!("\n  \x1b[31m✗\x1b[0m Error loading configuration: {}", e);
            eprintln!("    Please run `basalt init` first to initialize the system.\n");
            std::process::exit(1);
        }
    };

    match cmd {
        Commands::Init | Commands::Doctor => unreachable!(),
        Commands::Config { key, value } => {
            match (key, value) {
                (None, None) => {
                    println!("\n\x1b[90m── Basalt Configuration ──────────────────────────────────────\x1b[0m\n");
                    println!("  \x1b[1mGlobal Mode\x1b[0m     \x1b[33m{}\x1b[0m", engine.config.global.mode);
                    println!("  \x1b[1mDefault Distro\x1b[0m  \x1b[35m{}\x1b[0m", engine.config.global.default_distro);
                    println!("  \x1b[1mEnabled Distros\x1b[0m {}", engine.config.distros.enabled.join(", "));
                    println!();
                }
                (Some(k), None) => {
                    match k.as_str() {
                        "global.mode" => println!("{}", engine.config.global.mode),
                        "global.default_distro" => println!("{}", engine.config.global.default_distro),
                        "distros.enabled" => println!("{:?}", engine.config.distros.enabled),
                        _ => println!("Unknown configuration key: {}", k),
                    }
                }
                (Some(k), Some(v)) => {
                    match k.as_str() {
                        "global.mode" => {
                            if ["auto", "manual", "hybrid"].contains(&v.as_str()) {
                                engine.config.global.mode = v;
                                engine.config.save()?;
                                println!("Configuration updated.");
                            } else {
                                eprintln!("Invalid mode: {}. Choose from [auto, manual, hybrid].", v);
                            }
                        }
                        "global.default_distro" => {
                            if engine.config.distros.enabled.contains(&v) {
                                engine.config.global.default_distro = v;
                                engine.config.save()?;
                                println!("Configuration updated.");
                            } else {
                                eprintln!("Distro '{}' is not in the enabled distros list.", v);
                            }
                        }
                        _ => println!("Setting configuration key '{}' is not supported directly via CLI yet.", k),
                    }
                }
                _ => {
                    eprintln!("Invalid configuration command syntax. Usage: basalt config [key] [value]");
                }
            }
        }
        Commands::Status => {
            engine.status().await?;
        }
        Commands::Install { pkg, distro } => {
            engine.install(&pkg, distro.as_deref()).await?;
        }
        Commands::Remove { pkg, distro } => {
            engine.remove(&pkg, distro.as_deref()).await?;
        }
        Commands::Search { pkg } => {
            engine.search(&pkg).await?;
        }
        Commands::Update => {
            engine.update().await?;
        }
        Commands::Run { distro, cmd } => {
            engine.run_cmd(distro.as_deref(), &cmd).await?;
        }
        Commands::Merge { target } => {
            engine.merge(&target).await?;
        }
        Commands::Unmerge { target } => {
            engine.unmerge(&target).await?;
        }
        Commands::ListMerged => {
            engine.list_merged().await?;
        }
        Commands::Shell { distro } => {
            engine.shell(&distro).await?;
        }
        Commands::Which { binary } => {
            engine.which(&binary).await?;
        }

        Commands::Start { distro } => {
            engine.start_distro(&distro).await?;
            println!("Distro container '{}' started.", distro);
        }
        Commands::Stop { distro } => {
            engine.stop_distro(&distro).await?;
            println!("Distro container '{}' stopped.", distro);
        }
        Commands::Restart { distro } => {
            engine.restart_distro(&distro).await?;
            println!("Distro container '{}' restarted.", distro);
        }
    }

    Ok(())
}
