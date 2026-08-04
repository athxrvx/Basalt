use anyhow::{Result, anyhow};
use basalt_registry::DistroType;
use basalt_runtime::{ContainerRuntime, PodmanRuntime};
use basalt_state::StateDb;
use dialoguer::{FuzzySelect, MultiSelect};
use std::io::{IsTerminal, Write};
use std::path::PathBuf;

use crate::{BasaltTheme, Config, DistrosConfig, GlobalConfig};

pub async fn run_init(config: &mut Config, runtime: &PodmanRuntime, _db: &StateDb) -> Result<()> {
    println!(
        "\n\x1b[90m── Initialization ───────────────────────────────────────────────\x1b[0m\n"
    );

    // 1. Choose mode
    let modes = vec![
        "auto   - execute commands without prompting, fallback to default distro",
        "manual - always prompt before performing installation/runs",
        "hybrid - run automatically if clear, prompt on conflicts (recommended)",
    ];
    let selection = FuzzySelect::with_theme(&crate::BasaltTheme)
        .with_prompt("Select global configuration mode")
        .items(&modes)
        .default(2) // hybrid
        .interact()?;

    let mode = match selection {
        0 => "auto",
        1 => "manual",
        _ => "hybrid",
    }
    .to_string();

    // 2. Select distros to enable
    let available_distros = vec!["archlinux", "fedora", "ubuntu", "debian"];
    let defaults = vec![false, false, true, false]; // default is ubuntu checked

    println!("\nEnable Linux distributions (Space to toggle, Enter to confirm):");
    let selections = MultiSelect::with_theme(&crate::BasaltTheme)
        .with_prompt("Select distro containers to enable")
        .items(&available_distros)
        .defaults(&defaults)
        .interact()?;

    let mut enabled_distros = Vec::new();
    for idx in selections {
        enabled_distros.push(available_distros[idx].to_string());
    }
    if enabled_distros.is_empty() {
        enabled_distros = vec!["ubuntu".to_string()];
    }

    // 3. Choose default distro
    let default_selection = FuzzySelect::with_theme(&crate::BasaltTheme)
        .with_prompt("Select default distribution preference")
        .items(&enabled_distros)
        .default(0)
        .interact()?;
    let default_distro = enabled_distros[default_selection].clone();

    println!("\n\x1b[90m── Operations ────────────────────────────────────────────────\x1b[0m\n");
    println!("  \x1b[1mMode\x1b[0m            {}", mode);
    println!(
        "  \x1b[1mEnabled Distros\x1b[0m {}",
        enabled_distros.join(", ")
    );
    println!("  \x1b[1mDefault Distro\x1b[0m  {}", default_distro);

    print!("\n\x1b[1mContinue? [Y/n]\x1b[0m ");
    std::io::stdout().flush()?;
    let mut ans = String::new();
    std::io::stdin().read_line(&mut ans)?;
    let ans_str = ans.trim().to_lowercase();
    if ans_str == "n" || ans_str == "no" {
        return Err(anyhow!("Initialization cancelled."));
    }

    println!("\n\x1b[90m── Initializing ──────────────────────────────────────────────\x1b[0m\n");

    // Action 1: Save config
    *config = Config {
        global: GlobalConfig {
            mode,
            default_distro,
        },
        distros: DistrosConfig {
            enabled: enabled_distros.clone(),
        },
        mappings: std::collections::HashMap::new(),
    };
    config.save()?;
    println!("  {:<28} \x1b[32m✓\x1b[0m", "Saving configuration");

    // Action 2: Add ~/.local/share/basalt/bin to shell PATH
    let home = dirs::home_dir().ok_or_else(|| anyhow!("Could not resolve home directory"))?;
    let export_line =
        "\n# Basalt exposed binary wrappers\nexport PATH=\"$HOME/.local/share/basalt/bin:$PATH\"\n";

    let rc_files = vec![home.join(".bashrc"), home.join(".zshrc")];

    let mut added_to = Vec::new();
    for rc_path in rc_files {
        if rc_path.exists() {
            if let Ok(content) = std::fs::read_to_string(&rc_path) {
                if !content.contains(".local/share/basalt/bin") {
                    if let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(&rc_path) {
                        use std::io::Write;
                        let _ = file.write_all(export_line.as_bytes());
                        added_to.push(rc_path.file_name().unwrap().to_string_lossy().into_owned());
                    }
                }
            }
        }
    }
    if !added_to.is_empty() {
        println!(
            "  {:<28} \x1b[32m✓\x1b[0m",
            format!("Setting up shell PATH ({})", added_to.join(", "))
        );
    } else {
        println!("  {:<28} \x1b[32m✓\x1b[0m", "Setting up shell PATH");
    }

    // Action 3: Set up distro containers
    for distro in &enabled_distros {
        let pretty_name = match distro.as_str() {
            "ubuntu" => "Ubuntu",
            "debian" => "Debian",
            "fedora" => "Fedora",
            "archlinux" | "arch" => "Arch Linux",
            other => other,
        };
        if !runtime.exists(&format!("basalt-{}", distro))? {
            runtime.create_container(distro)?;
        }
        runtime.ensure_running(distro)?;
        println!(
            "  {:<28} \x1b[32m✓\x1b[0m",
            format!("Setting up {}", pretty_name)
        );
    }

    println!("\n\x1b[90m── Summary ───────────────────────────────────────────────────\x1b[0m\n");
    println!("  \x1b[1mStatus\x1b[0m          Basalt initialized successfully.");
    println!(
        "  \x1b[1mEnabled Distros\x1b[0m {}",
        enabled_distros.join(", ")
    );
    println!();

    Ok(())
}
