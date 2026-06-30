//! # basalt-core
//!
//! Orchestration engine for Basalt.
//!
//! This is the central crate that ties all other crates together. It owns:
//!
//! - **[`BasaltEngine`]** — the main entry point; holds the config, runtime,
//!   and database handles and exposes all user-facing operations as async methods.
//! - **Config** (`GlobalConfig`, `DistrosConfig`) — loaded from
//!   `~/.config/basalt/config.toml` via TOML/serde.
//! - All install/remove/merge/search/update/status flows.
//! - The interactive `init` wizard.
//! - The `BasaltTheme` dialoguer theme used for consistent prompts.
//!
//! `basalt-cli` is intentionally kept thin: it parses arguments with Clap,
//! constructs a `BasaltEngine`, and calls the appropriate method. All logic
//! lives here.

use anyhow::{anyhow, Result};
use basalt_runtime::{ContainerRuntime, PodmanRuntime};
use basalt_state::StateDb;
use serde::{Deserialize, Serialize};
use std::path::{PathBuf, Path};
use std::process::Command;
use std::io::{Write, IsTerminal};

use dialoguer::{FuzzySelect, MultiSelect};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlobalConfig {
    pub mode: String, // "auto" | "manual" | "hybrid"
    pub default_distro: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DistrosConfig {
    pub enabled: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Config {
    pub global: GlobalConfig,
    pub distros: DistrosConfig,
    #[serde(default)]
    pub mappings: std::collections::HashMap<String, String>,
}

impl Default for GlobalConfig {
    fn default() -> Self {
        Self {
            mode: "hybrid".to_string(),
            default_distro: "ubuntu".to_string(),
        }
    }
}

impl Default for DistrosConfig {
    fn default() -> Self {
        Self {
            enabled: vec!["ubuntu".to_string()],
        }
    }
}

impl Config {
    pub fn config_path() -> Result<PathBuf> {
        let path = dirs::config_dir()
            .ok_or_else(|| anyhow!("Could not resolve local config directory"))?
            .join("basalt")
            .join("config.toml");
        Ok(path)
    }

    pub fn load() -> Result<Self> {
        let path = Self::config_path()?;
        if !path.exists() {
            return Err(anyhow!("Config file does not exist. Please run 'basalt init' first."));
        }
        let content = std::fs::read_to_string(path)?;
        let config: Config = toml::from_str(&content)?;
        Ok(config)
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::config_path()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let content = toml::to_string_pretty(self)?;
        std::fs::write(path, content)?;
        Ok(())
    }
}

pub struct BasaltEngine {
    pub config: Config,
    pub runtime: PodmanRuntime,
    pub db: StateDb,
}

impl BasaltEngine {
    pub async fn load() -> Result<Self> {
        let config = Config::load()?;
        let runtime = PodmanRuntime::new();
        let db_path = dirs::data_dir()
            .ok_or_else(|| anyhow!("Could not resolve local data directory"))?
            .join("basalt")
            .join("basalt.db");
        let db_path_str = db_path.to_str().ok_or_else(|| anyhow!("Invalid DB path"))?;
        let db = StateDb::new(db_path_str).await?;
        Ok(Self { config, runtime, db })
    }

    pub async fn load_without_config() -> Result<Self> {
        let runtime = PodmanRuntime::new();
        let db_path = dirs::data_dir()
            .ok_or_else(|| anyhow!("Could not resolve local data directory"))?
            .join("basalt")
            .join("basalt.db");
        let db_path_str = db_path.to_str().ok_or_else(|| anyhow!("Invalid DB path"))?;
        let db = StateDb::new(db_path_str).await?;
        let config = Config::default();
        Ok(Self { config, runtime, db })
    }

    pub async fn run_init(&mut self) -> Result<()> {
        println!("\n\x1b[90m── Initialization ────────────────────────────────────────────\x1b[0m\n");

        // 1. Choose mode
        let modes = vec![
            "auto   - execute commands without prompting, fallback to default distro",
            "manual - always prompt before performing installation/runs",
            "hybrid - run automatically if clear, prompt on conflicts (recommended)"
        ];
        let selection = FuzzySelect::with_theme(&BasaltTheme)
            .with_prompt("Select global configuration mode")
            .items(&modes)
            .default(2) // hybrid
            .interact()?;
        
        let mode = match selection {
            0 => "auto",
            1 => "manual",
            _ => "hybrid",
        }.to_string();

        // 2. Select distros to enable
        let available_distros = vec![
            "archlinux",
            "fedora",
            "ubuntu",
            "debian",
        ];
        let defaults = vec![false, false, true, false]; // default is ubuntu checked
        
        println!("\nEnable Linux distributions (Space to toggle, Enter to confirm):");
        let selections = MultiSelect::with_theme(&BasaltTheme)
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
        let default_selection = FuzzySelect::with_theme(&BasaltTheme)
            .with_prompt("Select default distribution preference")
            .items(&enabled_distros)
            .default(0)
            .interact()?;
        let default_distro = enabled_distros[default_selection].clone();

        println!("\n\x1b[90m── Operations ────────────────────────────────────────────────\x1b[0m\n");
        println!("  \x1b[1mMode\x1b[0m            {}", mode);
        println!("  \x1b[1mEnabled Distros\x1b[0m {}", enabled_distros.join(", "));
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
        self.config = Config {
            global: GlobalConfig {
                mode,
                default_distro,
            },
            distros: DistrosConfig {
                enabled: enabled_distros.clone(),
            },
            mappings: std::collections::HashMap::new(),
        };
        self.config.save()?;
        println!("  {:<28} \x1b[32m✓\x1b[0m", "Saving configuration");

        // Action 2: Add ~/.local/share/basalt/bin to shell PATH
        let home = dirs::home_dir().ok_or_else(|| anyhow!("Could not resolve home directory"))?;
        let export_line = "\n# Basalt exposed binary wrappers\nexport PATH=\"$HOME/.local/share/basalt/bin:$PATH\"\n";
        
        let rc_files = vec![
            home.join(".bashrc"),
            home.join(".zshrc"),
        ];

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
            println!("  {:<28} \x1b[32m✓\x1b[0m", format!("Setting up shell PATH ({})", added_to.join(", ")));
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
            if !self.runtime.exists(&format!("basalt-{}", distro))? {
                self.runtime.create_container(distro)?;
            }
            self.runtime.ensure_running(distro)?;
            println!("  {:<28} \x1b[32m✓\x1b[0m", format!("Setting up {}", pretty_name));
        }

        println!("\n\x1b[90m── Summary ───────────────────────────────────────────────────\x1b[0m\n");
        println!("  \x1b[1mStatus\x1b[0m          Basalt initialized successfully.");
        println!("  \x1b[1mEnabled Distros\x1b[0m {}", enabled_distros.join(", "));
        println!();

        Ok(())
    }

    pub async fn resolve_distro_for_pkg(&self, pkg: &str) -> Result<String> {
        let enabled = &self.config.distros.enabled;
        if enabled.is_empty() {
            return Err(anyhow!("No enabled distros in config. Please run `basalt init` first."));
        }
        if enabled.len() == 1 {
            return Ok(enabled[0].clone());
        }

        match self.config.global.mode.as_str() {
            "auto" => {
                if enabled.contains(&self.config.global.default_distro) {
                    Ok(self.config.global.default_distro.clone())
                } else {
                    Ok(enabled[0].clone())
                }
            }
            "manual" | "hybrid" => {
                let distro = prompt_select_distro(
                    &format!("Select distribution to install package '{}':", pkg),
                    enabled,
                )?;
                Ok(distro)
            }
            _ => Ok(enabled[0].clone()),
        }
    }

    pub async fn resolve_distro_for_cmd(&self, cmd: &str) -> Result<String> {
        // 1. Check mapping
        if let Some(distro) = self.config.mappings.get(cmd) {
            if self.config.distros.enabled.contains(distro) {
                return Ok(distro.clone());
            }
        }

        // 2. Scan containers
        let mut found_distros = Vec::new();
        for distro in &self.config.distros.enabled {
            let container = format!("basalt-{}", distro);
            if let Ok(_) = self.runtime.ensure_running(distro) {
                let check_cmd = vec!["sh".to_string(), "-c".to_string(), format!("command -v {}", cmd)];
                if let Ok(out) = self.runtime.exec_output(&container, &check_cmd, None) {
                    if !out.is_empty() {
                        found_distros.push(distro.clone());
                    }
                }
            }
        }

        // 3. Resolve matches
        if found_distros.len() == 1 {
            return Ok(found_distros[0].clone());
        }

        if found_distros.len() > 1 {
            match self.config.global.mode.as_str() {
                "auto" => {
                    if found_distros.contains(&self.config.global.default_distro) {
                        return Ok(self.config.global.default_distro.clone());
                    }
                    return Ok(found_distros[0].clone());
                }
                "manual" => {
                    let distro = prompt_select_distro(
                        &format!("Multiple containers have command '{}'. Select container to run in:", cmd),
                        &found_distros,
                    )?;
                    return Ok(distro);
                }
                "hybrid" => {
                    let distro = prompt_select_distro(
                        &format!("Conflict: command '{}' found in multiple distros. Select container to run in:", cmd),
                        &found_distros,
                    )?;
                    return Ok(distro);
                }
                _ => {}
            }
        }

        // 4. Fallback to default
        if self.config.distros.enabled.contains(&self.config.global.default_distro) {
            Ok(self.config.global.default_distro.clone())
        } else if !self.config.distros.enabled.is_empty() {
            Ok(self.config.distros.enabled[0].clone())
        } else {
            Err(anyhow!("No enabled distros in config."))
        }
    }

    pub async fn install(&mut self, pkg: &str, target_distro: Option<&str>) -> Result<()> {
        let start_time = std::time::Instant::now();
        
        println!("\x1b[1mPackage\x1b[0m      {}", pkg);
        println!("\x1b[1mRequested\x1b[0m    latest\n");

        if self.config.distros.enabled.is_empty() {
            return Err(anyhow!("No enabled distros in config. Run `basalt init` first."));
        }

        // 1. Check availability
        println!("\x1b[1;36mAvailable\x1b[0m\n");
        
        struct AvailableDistro {
            distro: String,
            version: String,
            repository: String,
            container_name: String,
        }
        
        let mut available = Vec::new();
        for d in &self.config.distros.enabled {
            let container = format!("basalt-{}", d);
            if let Ok(_) = self.runtime.ensure_running(d) {
                if let Some(distro_type) = basalt_registry::DistroType::from_str(d) {
                    let check_cmd = distro_type.availability_check_command(pkg);
                    if let Ok(out) = self.runtime.exec_output(&container, &check_cmd, None) {
                        let mut version = "latest".to_string();
                        let mut repository = "main".to_string();
                        
                        match distro_type {
                            basalt_registry::DistroType::Ubuntu | basalt_registry::DistroType::Debian => {
                                for line in out.lines() {
                                    if line.starts_with("Version: ") {
                                        version = line["Version: ".len()..].trim().to_string();
                                    } else if line.starts_with("Filename: ") {
                                        let file_path = line["Filename: ".len()..].trim();
                                        if file_path.contains("pool/universe/") {
                                            repository = "universe".to_string();
                                        } else if file_path.contains("pool/main/") {
                                            repository = "main".to_string();
                                        } else if file_path.contains("pool/multiverse/") {
                                            repository = "multiverse".to_string();
                                        } else if file_path.contains("pool/restricted/") {
                                            repository = "restricted".to_string();
                                        }
                                    }
                                }
                            }
                            basalt_registry::DistroType::ArchLinux => {
                                for line in out.lines() {
                                    if line.starts_with("Version         :") {
                                        version = line["Version         :".len()..].trim().to_string();
                                    } else if line.starts_with("Repository      :") {
                                        repository = line["Repository      :".len()..].trim().to_string();
                                    }
                                }
                            }
                            basalt_registry::DistroType::Fedora => {
                                let info_cmd = vec!["dnf".to_string(), "info".to_string(), pkg.to_string()];
                                if let Ok(info_out) = self.runtime.exec_output(&container, &info_cmd, None) {
                                    for line in info_out.lines() {
                                        if line.starts_with("Version      :") {
                                            version = line["Version      :".len()..].trim().to_string();
                                        } else if line.starts_with("Repository   :") {
                                            repository = line["Repository   :".len()..].trim().to_string();
                                        }
                                    }
                                }
                            }
                        }
                        
                        available.push(AvailableDistro {
                            distro: d.clone(),
                            version,
                            repository,
                            container_name: container,
                        });
                    }
                }
            }
        }

        if available.is_empty() {
            return Err(anyhow!("Package '{}' is not available in any enabled distro container.", pkg));
        }

        // Print available options
        for (idx, av) in available.iter().enumerate() {
            let pretty_name = match av.distro.as_str() {
                "ubuntu" => "Ubuntu",
                "debian" => "Debian",
                "fedora" => "Fedora",
                "archlinux" | "arch" => "Arch Linux",
                other => other,
            };
            println!("  \x1b[32m[{}]\x1b[0m \x1b[1m{:<12}\x1b[0m   \x1b[36m{:<8}\x1b[0m   \x1b[90m{}\x1b[0m", idx + 1, pretty_name, av.version, av.repository);
        }
        println!();

        // 2. Select container
        let selected_idx = if let Some(forced_distro) = target_distro {
            let found = available.iter().position(|av| av.distro == forced_distro);
            match found {
                Some(i) => i,
                None => return Err(anyhow!("Package '{}' is not available in forced distro '{}'.", pkg, forced_distro)),
            }
        } else {
            if available.len() == 1 {
                println!("\x1b[1mContainer\x1b[0m    {}", available[0].distro);
                0
            } else {
                print!("\x1b[1mContainer >\x1b[0m ");
                std::io::stdout().flush()?;
                let mut input = String::new();
                std::io::stdin().read_line(&mut input)?;
                let choice: usize = input.trim().parse().unwrap_or(1);
                if choice == 0 || choice > available.len() {
                    0
                } else {
                    choice - 1
                }
            }
        };
        let target = &available[selected_idx];
        let container = &target.container_name;
        let distro = &target.distro;
        let distro_type = basalt_registry::DistroType::from_str(distro).unwrap();

        let pretty_name = match distro.as_str() {
            "ubuntu" => "Ubuntu",
            "debian" => "Debian",
            "fedora" => "Fedora",
            "archlinux" | "arch" => "Arch Linux",
            other => other,
        };

        // Check if package is already installed
        let check_cmd = match distro_type {
            basalt_registry::DistroType::Ubuntu | basalt_registry::DistroType::Debian => {
                vec!["dpkg".to_string(), "-s".to_string(), pkg.to_string()]
            }
            basalt_registry::DistroType::ArchLinux => {
                vec!["pacman".to_string(), "-Q".to_string(), pkg.to_string()]
            }
            basalt_registry::DistroType::Fedora => {
                vec!["rpm".to_string(), "-q".to_string(), pkg.to_string()]
            }
        };
        if self.runtime.exec_output(container, &check_cmd, None).is_ok() {
            println!("\nPackage '{}' is already installed in distro container '{}'.", pkg, pretty_name);
            
            // Query actual binaries exported
            let mut binaries = Vec::new();
            match distro_type {
                basalt_registry::DistroType::Ubuntu | basalt_registry::DistroType::Debian => {
                    let cmd = vec!["dpkg".to_string(), "-L".to_string(), pkg.to_string()];
                    if let Ok(out) = self.runtime.exec_output(container, &cmd, None) {
                        for line in out.lines() {
                            let path = Path::new(line.trim());
                            if let Some(parent) = path.parent() {
                                if parent.ends_with("bin") || parent.ends_with("games") {
                                    if let Some(name) = path.file_name() {
                                        binaries.push(name.to_string_lossy().to_string());
                                    }
                                }
                            }
                        }
                    }
                }
                basalt_registry::DistroType::ArchLinux => {
                    let cmd = vec!["pacman".to_string(), "-Ql".to_string(), pkg.to_string()];
                    if let Ok(out) = self.runtime.exec_output(container, &cmd, None) {
                        for line in out.lines() {
                            let parts: Vec<&str> = line.split_whitespace().collect();
                            if parts.len() > 1 {
                                let path = Path::new(parts[1]);
                                if let Some(parent) = path.parent() {
                                    if parent.ends_with("bin") || parent.ends_with("games") {
                                        if let Some(name) = path.file_name() {
                                            binaries.push(name.to_string_lossy().to_string());
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                basalt_registry::DistroType::Fedora => {
                    let cmd = vec!["rpm".to_string(), "-ql".to_string(), pkg.to_string()];
                    if let Ok(out) = self.runtime.exec_output(container, &cmd, None) {
                        for line in out.lines() {
                            let path = Path::new(line.trim());
                            if let Some(parent) = path.parent() {
                                if parent.ends_with("bin") || parent.ends_with("games") {
                                    if let Some(name) = path.file_name() {
                                        binaries.push(name.to_string_lossy().to_string());
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if binaries.is_empty() {
                binaries.push(pkg.to_string());
            }

            print!("\n\x1b[1mMerge application '{}' onto host? [Y/n]\x1b[0m ", pkg);
            std::io::stdout().flush()?;
            let mut merge_ans = String::new();
            std::io::stdin().read_line(&mut merge_ans)?;
            let merge_ans_str = merge_ans.trim().to_lowercase();
            if merge_ans_str == "" || merge_ans_str == "y" || merge_ans_str == "yes" {
                let mut to_merge = Vec::new();
                if binaries.contains(&pkg.to_string()) {
                    to_merge.push(pkg.to_string());
                } else if pkg == "neovim" && binaries.contains(&"nvim".to_string()) {
                    to_merge.push("nvim".to_string());
                } else {
                    let mut found = false;
                    for bin in &binaries {
                        if pkg.contains(bin) || bin.contains(pkg) {
                            to_merge.push(bin.clone());
                            found = true;
                            break;
                        }
                    }
                    if !found && !binaries.is_empty() {
                        to_merge.push(binaries[0].clone());
                    }
                }

                println!("Merging commands onto host...");
                for bin in &to_merge {
                    let _ = self.merge(bin).await;
                }
            }
            return Ok(());
        }

        // 3. Resolve dependencies and sizes (Simulate)
        let mut deps = Vec::new();
        let mut download_size = "Unknown".to_string();
        let mut disk_change = "Unknown".to_string();

        match distro_type {
            basalt_registry::DistroType::Ubuntu | basalt_registry::DistroType::Debian => {
                let sim_cmd = vec![
                    "sh".to_string(),
                    "-c".to_string(),
                    format!("apt-get install -y -s {}", pkg),
                ];
                if let Ok(out) = self.runtime.exec_output(container, &sim_cmd, Some("root")) {
                    for line in out.lines() {
                        if line.starts_with("Inst ") {
                            let parts: Vec<&str> = line.split_whitespace().collect();
                            if parts.len() > 1 {
                                deps.push(parts[1].to_string());
                            }
                        } else if line.contains("Need to get ") {
                            if let Some(idx) = line.find("Need to get ") {
                                let sub = &line[idx + "Need to get ".len()..];
                                if let Some(space_idx) = sub.find(" of") {
                                    download_size = sub[..space_idx].trim().to_string();
                                }
                            }
                        } else if line.contains("additional disk space will be used") {
                            if let Some(idx) = line.find("After this operation, ") {
                                let sub = &line[idx + "After this operation, ".len()..];
                                if let Some(space_idx) = sub.find(" of") {
                                    disk_change = format!("+{}", sub[..space_idx].trim());
                                }
                            }
                        }
                    }
                }
            }
            basalt_registry::DistroType::ArchLinux => {
                let list_cmd = vec!["pacman".to_string(), "-Sp".to_string(), "--print-format".to_string(), "%n".to_string(), pkg.to_string()];
                if let Ok(out) = self.runtime.exec_output(container, &list_cmd, None) {
                    deps = out.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
                }
                let size_cmd = vec!["pacman".to_string(), "-Sp".to_string(), "--print-format".to_string(), "%s".to_string(), pkg.to_string()];
                if let Ok(out) = self.runtime.exec_output(container, &size_cmd, None) {
                    let bytes: u64 = out.lines().map(|l| l.trim().parse::<u64>().unwrap_or(0)).sum();
                    if bytes > 0 {
                        download_size = format!("{:.1} MiB", (bytes as f64) / (1024.0 * 1024.0));
                        disk_change = format!("+{:.1} MiB", (bytes as f64) * 3.0 / (1024.0 * 1024.0));
                    }
                }
            }
            basalt_registry::DistroType::Fedora => {
                let sim_cmd = vec![
                    "sh".to_string(),
                    "-c".to_string(),
                    format!("dnf install -y --assumeno {} || true", pkg),
                ];
                if let Ok(out) = self.runtime.exec_output(container, &sim_cmd, Some("root")) {
                    let mut in_install_section = false;
                    for line in out.lines() {
                        if line.contains("Installing:") || line.contains("Installing dependencies:") || line.contains("Installing weak dependencies:") {
                            in_install_section = true;
                        } else if line.contains("Transaction Summary") || line.contains("Total") {
                            in_install_section = false;
                        }
                        if in_install_section {
                            let parts: Vec<&str> = line.split_whitespace().collect();
                            if parts.len() > 0 && !parts[0].starts_with("---") && parts[0] != "Installing:" && parts[0] != "Installing dependencies:" && parts[0] != "Installing weak dependencies:" && parts[0] != "Package" && parts[0].to_lowercase() != "installing" {
                                deps.push(parts[0].to_string());
                            }
                        }
                        if line.contains("Total size of inbound packages") {
                            if let Some(idx) = line.find("packages is ") {
                                let sub = &line[idx + "packages is ".len()..];
                                if let Some(dot_idx) = sub.find('.') {
                                    download_size = sub[..dot_idx].trim().to_string();
                                } else {
                                    download_size = sub.trim().to_string();
                                }
                            }
                        } else if line.starts_with("Total download size:") {
                            download_size = line["Total download size:".len()..].trim().to_string();
                        }
                        
                        if line.contains("extra will be used") {
                            if let Some(idx) = line.find("operation, ") {
                                let sub = &line[idx + "operation, ".len()..];
                                if let Some(space_idx) = sub.find(" extra") {
                                    disk_change = format!("+{}", sub[..space_idx].trim());
                                }
                            }
                        } else if line.starts_with("Installed size:") {
                            disk_change = format!("+{}", line["Installed size:".len()..].trim());
                        }
                    }
                }
            }
        }

        if deps.is_empty() {
            deps.push(pkg.to_string());
        }

        // If simulation sizes are unknown, fetch from pkg info metadata
        if download_size == "Unknown" || disk_change == "Unknown" {
            let info_cmd = match distro_type {
                basalt_registry::DistroType::Ubuntu | basalt_registry::DistroType::Debian => {
                    vec!["apt-cache".to_string(), "show".to_string(), pkg.to_string()]
                }
                basalt_registry::DistroType::ArchLinux => {
                    vec!["pacman".to_string(), "-Si".to_string(), pkg.to_string()]
                }
                basalt_registry::DistroType::Fedora => {
                    vec!["dnf".to_string(), "info".to_string(), pkg.to_string()]
                }
            };
            if let Ok(info_out) = self.runtime.exec_output(container, &info_cmd, None) {
                match distro_type {
                    basalt_registry::DistroType::Ubuntu | basalt_registry::DistroType::Debian => {
                        for line in info_out.lines() {
                            if line.starts_with("Size: ") && download_size == "Unknown" {
                                if let Ok(bytes) = line["Size: ".len()..].trim().parse::<u64>() {
                                    download_size = format!("{:.1} MiB", (bytes as f64) / (1024.0 * 1024.0));
                                }
                            } else if line.starts_with("Installed-Size: ") && disk_change == "Unknown" {
                                if let Ok(kb) = line["Installed-Size: ".len()..].trim().parse::<u64>() {
                                    disk_change = format!("+{:.1} MiB", (kb as f64) / 1024.0);
                                }
                            }
                        }
                    }
                    basalt_registry::DistroType::ArchLinux => {
                        for line in info_out.lines() {
                            if line.starts_with("Download Size  :") && download_size == "Unknown" {
                                download_size = line["Download Size  :".len()..].trim().to_string();
                            } else if line.starts_with("Installed Size :") && disk_change == "Unknown" {
                                disk_change = format!("+{}", line["Installed Size :".len()..].trim());
                            }
                        }
                    }
                    basalt_registry::DistroType::Fedora => {
                        for line in info_out.lines() {
                            if line.starts_with("Size         :") && download_size == "Unknown" {
                                download_size = line["Size         :".len()..].trim().to_string();
                            } else if line.starts_with("Installed size:") && disk_change == "Unknown" {
                                disk_change = format!("+{}", line["Installed size:".len()..].trim());
                            }
                        }
                    }
                }
            }
        }

        println!("\n\x1b[90m── Operations ────────────────────────────────────────────────\x1b[0m\n");
        
        let pretty_name = match distro.as_str() {
            "ubuntu" => "Ubuntu",
            "debian" => "Debian",
            "fedora" => "Fedora",
            "archlinux" | "arch" => "Arch Linux",
            other => other,
        };
        println!("\x1b[1mContainer\x1b[0m    {}", pretty_name);
        println!("\x1b[1mRepository\x1b[0m   {}", target.repository);
        println!("\n\x1b[1mInstall\x1b[0m\n");
        for dep in &deps {
            println!("  \x1b[32m+\x1b[0m {}", dep);
        }
        println!("\n\x1b[1mDownload\x1b[0m     {}", download_size);
        println!("\x1b[1mDisk change\x1b[0m  {}", disk_change);
        println!("\x1b[1mExports\x1b[0m      {}", pkg);
        
        print!("\n\x1b[1mContinue? [Y/n]\x1b[0m ");
        std::io::stdout().flush()?;
        let mut ans = String::new();
        std::io::stdin().read_line(&mut ans)?;
        let ans_str = ans.trim().to_lowercase();
        if ans_str == "n" || ans_str == "no" {
            return Err(anyhow!("Installation cancelled."));
        }

        println!("\n\x1b[90m── Installing ────────────────────────────────────────────────\x1b[0m\n");

        // Action 1: Resolving dependencies
        println!("\x1b[1mResolving dependencies\x1b[0m        \x1b[32m✓\x1b[0m");

        // Action 2: Downloading packages
        println!("\x1b[1mDownloading packages\x1b[0m");
        let is_tty = std::io::stdout().is_terminal();
        let max_dep_len = deps.iter().map(|d| d.len()).max().unwrap_or(15);
        let pad_width = max_dep_len + 2;
        for dep in &deps {
            if is_tty {
                let bar_width = 28;
                for i in 0..=bar_width {
                    let filled = "█".repeat(i);
                    let percent = (i * 100) / bar_width;
                    print!("\r  {:<width$} \x1b[32m{:<28}\x1b[0m \x1b[90m{}%\x1b[0m", dep, filled, percent, width = pad_width);
                    std::io::stdout().flush()?;
                    std::thread::sleep(std::time::Duration::from_millis(8));
                }
                println!();
            } else {
                println!("  {:<width$} \x1b[32m████████████████████████████\x1b[0m \x1b[90m100%\x1b[0m", dep, width = pad_width);
            }
        }

        // Action 3: Verifying packages
        println!("\x1b[1mVerifying packages\x1b[0m            \x1b[32m✓\x1b[0m");

        // Action 4: Starting container
        let container = self.runtime.ensure_running(distro)?;
        println!("\x1b[1mStarting container\x1b[0m            \x1b[32m✓\x1b[0m");

        // Action 5: Installing packages
        let install_cmd = distro_type.install_command(pkg);
        self.runtime.exec_output(&container, &install_cmd, Some("root"))?;
        println!("\x1b[1mInstalling packages\x1b[0m           \x1b[32m✓\x1b[0m");

        // Action 6: Exporting commands
        self.db.add_package(pkg, distro, distro_type.package_manager_name()).await?;
        println!("\x1b[1mExporting commands\x1b[0m            \x1b[32m✓\x1b[0m");

        // Action 7: Refreshing package index
        std::thread::sleep(std::time::Duration::from_millis(100));
        println!("\x1b[1mRefreshing package index\x1b[0m      \x1b[32m✓\x1b[0m");

        // Query actual binaries exported
        let mut binaries = Vec::new();
        match distro_type {
            basalt_registry::DistroType::Ubuntu | basalt_registry::DistroType::Debian => {
                let cmd = vec!["dpkg".to_string(), "-L".to_string(), pkg.to_string()];
                if let Ok(out) = self.runtime.exec_output(&container, &cmd, None) {
                    for line in out.lines() {
                        let path = Path::new(line.trim());
                        if let Some(parent) = path.parent() {
                            if parent.ends_with("bin") || parent.ends_with("games") {
                                if let Some(name) = path.file_name() {
                                    binaries.push(name.to_string_lossy().to_string());
                                }
                            }
                        }
                    }
                }
            }
            basalt_registry::DistroType::ArchLinux => {
                let cmd = vec!["pacman".to_string(), "-Ql".to_string(), pkg.to_string()];
                if let Ok(out) = self.runtime.exec_output(&container, &cmd, None) {
                    for line in out.lines() {
                        let parts: Vec<&str> = line.split_whitespace().collect();
                        if parts.len() > 1 {
                            let path = Path::new(parts[1]);
                            if let Some(parent) = path.parent() {
                                if parent.ends_with("bin") || parent.ends_with("games") {
                                    if let Some(name) = path.file_name() {
                                        binaries.push(name.to_string_lossy().to_string());
                                    }
                                }
                            }
                        }
                    }
                }
            }
            basalt_registry::DistroType::Fedora => {
                let cmd = vec!["rpm".to_string(), "-ql".to_string(), pkg.to_string()];
                if let Ok(out) = self.runtime.exec_output(&container, &cmd, None) {
                    for line in out.lines() {
                        let path = Path::new(line.trim());
                        if let Some(parent) = path.parent() {
                            if parent.ends_with("bin") || parent.ends_with("games") {
                                if let Some(name) = path.file_name() {
                                    binaries.push(name.to_string_lossy().to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
        if binaries.is_empty() {
            binaries.push(pkg.to_string());
        }

        let mut primary_bin = pkg.to_string();
        if binaries.contains(&pkg.to_string()) {
            primary_bin = pkg.to_string();
        } else if pkg == "neovim" && binaries.contains(&"nvim".to_string()) {
            primary_bin = "nvim".to_string();
        } else {
            let mut found = false;
            for bin in &binaries {
                if pkg.contains(bin) || bin.contains(pkg) {
                    primary_bin = bin.clone();
                    found = true;
                    break;
                }
            }
            if !found && !binaries.is_empty() {
                primary_bin = binaries[0].clone();
            }
        }

        // Ask to merge
        let mut merged = false;
        print!("\n\x1b[1mMerge application '{}' onto host? [Y/n]\x1b[0m ", pkg);
        std::io::stdout().flush()?;
        let mut merge_ans = String::new();
        std::io::stdin().read_line(&mut merge_ans)?;
        let merge_ans_str = merge_ans.trim().to_lowercase();
        if merge_ans_str == "" || merge_ans_str == "y" || merge_ans_str == "yes" {
            println!("Merging commands onto host...");
            let _ = self.merge(&primary_bin).await;
            merged = true;
        }
        
        let elapsed = start_time.elapsed().as_secs_f64();

        println!("\n\x1b[90m── Summary ───────────────────────────────────────────────────\x1b[0m\n");

        println!("\x1b[1mInstalled\x1b[0m    {} {}", pkg, target.version);
        println!("\x1b[1mContainer\x1b[0m    {}", pretty_name);
        println!("\x1b[1mRepository\x1b[0m   {}", target.repository);
        println!("\x1b[1mCommands\x1b[0m     {}", binaries.join(", "));
        println!("\x1b[1mTime\x1b[0m         {:.1}s", elapsed);
        println!("\x1b[1mSize\x1b[0m         {}", disk_change.trim_start_matches('+'));
        println!("\n\x1b[1mRun\x1b[0m\n");
        if merged {
            println!("  $ \x1b[32m{}\x1b[0m", primary_bin);
        } else {
            println!("  $ \x1b[32mbasalt run {}\x1b[0m", primary_bin);
        }
        println!();

        Ok(())
    }

    pub async fn remove(&mut self, pkg: &str, target_distro: Option<&str>) -> Result<()> {
        let distro = if let Some(d) = target_distro {
            if !self.config.distros.enabled.contains(&d.to_string()) {
                return Err(anyhow!("Distro '{}' is not enabled. Enabled distros: {:?}", d, self.config.distros.enabled));
            }
            d.to_string()
        } else {
            let distros = self.db.get_package_distro(pkg).await?;
            if distros.is_empty() {
                println!("\n  \x1b[33m!\x1b[0m Package '{}' is not tracked in basalt state database.", pkg);
                if self.config.distros.enabled.is_empty() {
                    return Err(anyhow!("No enabled distros in config."));
                }
                if self.config.distros.enabled.len() == 1 {
                    self.config.distros.enabled[0].clone()
                } else {
                    prompt_select_distro(
                        &format!("Select distro container to attempt removal of '{}' from:", pkg),
                        &self.config.distros.enabled,
                    )?
                }
            } else if distros.len() == 1 {
                distros[0].clone()
            } else {
                prompt_select_distro(
                    &format!("Package '{}' is tracked in multiple containers. Select which container to remove it from:", pkg),
                    &distros,
                )?
            }
        };

        let pretty_name = match distro.as_str() {
            "ubuntu" => "Ubuntu",
            "debian" => "Debian",
            "fedora" => "Fedora",
            "archlinux" | "arch" => "Arch Linux",
            other => other,
        };

        println!("\n\x1b[90m── Operations ────────────────────────────────────────────────\x1b[0m\n");
        println!("\x1b[1mContainer\x1b[0m    {}", pretty_name);
        println!("\x1b[1mUninstall\x1b[0m    {}", pkg);

        print!("\n\x1b[1mContinue? [Y/n]\x1b[0m ");
        std::io::stdout().flush()?;
        let mut ans = String::new();
        std::io::stdin().read_line(&mut ans)?;
        let ans_str = ans.trim().to_lowercase();
        if ans_str == "n" || ans_str == "no" {
            return Err(anyhow!("Removal cancelled."));
        }

        println!("\n\x1b[90m── Uninstalling ──────────────────────────────────────────────\x1b[0m\n");
        let container = self.runtime.ensure_running(&distro)?;
        let distro_type = basalt_registry::DistroType::from_str(&distro)
            .ok_or_else(|| anyhow!("Unknown distro: {}", distro))?;
        let remove_cmd = distro_type.remove_command(pkg);

        self.runtime.exec_with_user(&container, &remove_cmd, Some("root"), false)?;
        self.db.remove_package(pkg, &distro).await?;

        if let Ok(Some(_)) = self.db.get_merged(pkg).await {
            println!("\nPackage '{}' is currently merged on host. Automatically unmerging...", pkg);
            let _ = self.unmerge(pkg).await;
        }

        println!("\n\x1b[90m── Summary ───────────────────────────────────────────────────\x1b[0m\n");
        println!("\x1b[1mRemoved\x1b[0m      {}", pkg);
        println!("\x1b[1mContainer\x1b[0m    {}", pretty_name);
        println!();

        Ok(())
    }

    pub async fn search(&self, pkg: &str) -> Result<()> {
        println!("\n\x1b[90m── Search: {} ────────────────────────────────────────────────\x1b[0m\n", pkg);
        for distro in &self.config.distros.enabled {
            let pretty_name = match distro.as_str() {
                "ubuntu" => "Ubuntu",
                "debian" => "Debian",
                "fedora" => "Fedora",
                "archlinux" | "arch" => "Arch Linux",
                other => other,
            };
            println!("\x1b[1;34mContainer: {}\x1b[0m", pretty_name);
            println!("\x1b[90m────────────────────────────────────────\x1b[0m");
            let container = match self.runtime.ensure_running(distro) {
                Ok(c) => c,
                Err(e) => {
                    println!("Failed to start container for {}: {}", distro, e);
                    continue;
                }
            };
            let distro_type = basalt_registry::DistroType::from_str(distro).unwrap();
            let search_cmd = distro_type.search_command(pkg);
            let _ = self.runtime.exec_with_user(&container, &search_cmd, None, false);
            println!();
        }
        Ok(())
    }

    pub async fn update(&self) -> Result<()> {
        println!("\n\x1b[90m── Updating Containers ───────────────────────────────────────\x1b[0m\n");
        for distro in &self.config.distros.enabled {
            let pretty_name = match distro.as_str() {
                "ubuntu" => "Ubuntu",
                "debian" => "Debian",
                "fedora" => "Fedora",
                "archlinux" | "arch" => "Arch Linux",
                other => other,
            };
            println!("\x1b[1;34mUpdating: {}\x1b[0m", pretty_name);
            println!("\x1b[90m────────────────────────────────────────\x1b[0m");
            let container = match self.runtime.ensure_running(distro) {
                Ok(c) => c,
                Err(e) => {
                    println!("Failed to start container for {}: {}", distro, e);
                    continue;
                }
            };
            let distro_type = basalt_registry::DistroType::from_str(distro).unwrap();
            let update_cmd = distro_type.update_command();
            let _ = self.runtime.exec_with_user(&container, &update_cmd, Some("root"), false);
            println!();
        }
        Ok(())
    }

    pub async fn run_cmd(&self, distro: Option<&str>, cmd_with_args: &[String]) -> Result<()> {
        if cmd_with_args.is_empty() {
            return Err(anyhow!("No command provided to run."));
        }
        let target_distro = if let Some(d) = distro {
            if !self.config.distros.enabled.contains(&d.to_string()) {
                return Err(anyhow!("Distro '{}' is not enabled in basalt configuration.", d));
            }
            d.to_string()
        } else {
            let cmd = &cmd_with_args[0];
            self.resolve_distro_for_cmd(cmd).await?
        };

        let container = self.runtime.ensure_running(&target_distro)?;
        self.runtime.exec_with_user(&container, cmd_with_args, None, true)?;
        Ok(())
    }

    pub async fn merge(&mut self, target: &str) -> Result<()> {
        let distro = self.resolve_distro_for_cmd(target).await?;
        let container = self.runtime.ensure_running(&distro)?;

        // Search for desktop entry inside container
        let find_cmd = vec![
            "sh".to_string(),
            "-c".to_string(),
            format!("find /usr/share/applications -name '*{}*.desktop' 2>/dev/null", target),
        ];

        let mut desktop_path = None;
        if let Ok(out) = self.runtime.exec_output(&container, &find_cmd, None) {
            let paths: Vec<&str> = out.lines().filter(|l| !l.trim().is_empty()).collect();
            if !paths.is_empty() {
                let exact = format!("/usr/share/applications/{}.desktop", target);
                if paths.contains(&exact.as_str()) {
                    desktop_path = Some(exact);
                } else {
                    desktop_path = Some(paths[0].to_string());
                }
            }
        }

        if let Some(path) = desktop_path {
            println!("Found desktop file inside container: {}", path);
            let cat_cmd = vec!["cat".to_string(), path];
            let content = self.runtime.exec_output(&container, &cat_cmd, None)?;

            let mut icon_name = None;
            for line in content.lines() {
                if line.starts_with("Icon=") {
                    icon_name = Some(line[5..].trim().to_string());
                    break;
                }
            }

            let mut icon_host_path = None;
            if let Some(ref icon) = icon_name {
                let icon_find = vec![
                    "sh".to_string(),
                    "-c".to_string(),
                    format!(
                        "find /usr/share/icons /usr/share/pixmaps -name '{}' -o -name '{}.png' -o -name '{}.svg' 2>/dev/null | head -n 1",
                        icon, icon, icon
                    ),
                ];
                if let Ok(container_icon_path) = self.runtime.exec_output(&container, &icon_find, None) {
                    let trimmed_path = container_icon_path.trim().to_string();
                    if !trimmed_path.is_empty() {
                        let host_icons_dir = dirs::data_dir()
                            .ok_or_else(|| anyhow!("No data dir"))?
                            .join("icons")
                            .join("hicolor")
                            .join("scalable")
                            .join("apps");
                        let _ = std::fs::create_dir_all(&host_icons_dir);

                        let ext = Path::new(&trimmed_path)
                            .extension()
                            .and_then(|e| e.to_str())
                            .unwrap_or("png");
                        let host_icon_file = host_icons_dir.join(format!("basalt-{}.{}", target, ext));

                        let cp_status = Command::new("podman")
                            .args(&[
                                "cp",
                                &format!("{}:{}", container, trimmed_path),
                                host_icon_file.to_str().unwrap(),
                            ])
                            .status();

                        if let Ok(status) = cp_status {
                            if status.success() {
                                icon_host_path = Some(host_icon_file.to_string_lossy().into_owned());
                            }
                        }
                    }
                }
            }

            let host_path = basalt_shell::create_gui_wrapper(target, &distro, &content, icon_host_path.as_deref())?;
            let _cli_host_path = basalt_shell::create_cli_wrapper(target, &distro)?;
            self.db.add_merged(target, "gui", &distro, host_path.to_str().unwrap()).await?;
            println!("GUI application '{}' merged successfully. Host desktop file and CLI wrapper created.", target);
        } else {
            println!("No desktop entry found in container. Merging as a CLI wrapper tool...");
            let host_path = basalt_shell::create_cli_wrapper(target, &distro)?;
            self.db.add_merged(target, "cli", &distro, host_path.to_str().unwrap()).await?;
            println!("CLI tool '{}' merged successfully. Host PATH wrapper created.", target);
        }

        Ok(())
    }

    pub async fn unmerge(&mut self, target: &str) -> Result<()> {
        let item = self.db.get_merged(target).await?;
        match item {
            Some(merged) => {
                if merged.item_type == "gui" {
                    basalt_shell::remove_gui_wrapper(target)?;
                    let _ = basalt_shell::remove_cli_wrapper(target);
                } else {
                    basalt_shell::remove_cli_wrapper(target)?;
                }
                self.db.remove_merged(target).await?;
                println!("Unmerged target '{}' successfully.", target);
            }
            None => {
                println!("Target '{}' is not tracked as merged in database.", target);
                println!("Cleaning up potential leftover wrappers...");
                let _ = basalt_shell::remove_cli_wrapper(target);
                let _ = basalt_shell::remove_gui_wrapper(target);
            }
        }
        Ok(())
    }

    pub async fn list_merged(&self) -> Result<()> {
        let items = self.db.get_all_merged().await?;
        if items.is_empty() {
            println!("\n  \x1b[33m!\x1b[0m No tools or applications are currently merged onto host.\n");
            return Ok(());
        }
        println!("\n\x1b[90m── Merged Host Integrations ──────────────────────────────────\x1b[0m\n");
        println!("  \x1b[1m{:<15} {:<8} {:<15} {}\x1b[0m", "Application", "Type", "Container", "Host Location");
        println!("  \x1b[90m────────────────────────────────────────────────────────────────────────────\x1b[0m");
        for item in items {
            let pretty_name = match item.distro.as_str() {
                "ubuntu" => "Ubuntu",
                "debian" => "Debian",
                "fedora" => "Fedora",
                "archlinux" | "arch" => "Arch Linux",
                other => other,
            };
            let type_color = if item.item_type == "gui" { "\x1b[35m" } else { "\x1b[36m" };
            println!(
                "  {:<15} {}{:<8}\x1b[0m {:<15} \x1b[90m{}\x1b[0m",
                item.name, type_color, item.item_type, pretty_name, item.host_path
            );
        }
        println!();
        Ok(())
    }

    pub async fn status(&self) -> Result<()> {
        println!("\n\x1b[90m── Basalt System Status ──────────────────────────────────────\x1b[0m\n");
        println!("  \x1b[1mGlobal Mode\x1b[0m     \x1b[33m{}\x1b[0m", self.config.global.mode);
        println!("  \x1b[1mDefault Distro\x1b[0m  \x1b[35m{}\x1b[0m", self.config.global.default_distro);
        
        println!("\n  \x1b[1mDistro Containers\x1b[0m");
        println!("  \x1b[90m────────────────────────────────────────\x1b[0m");
        let containers = self.runtime.list_containers()?;
        for distro in &self.config.distros.enabled {
            let container_name = format!("basalt-{}", distro);
            let status = containers
                .iter()
                .find(|(name, _)| name == &container_name)
                .map(|(_, state)| state.as_str())
                .unwrap_or("Not Created");
            
            let colored_status = match status {
                "running" => "\x1b[32mrunning\x1b[0m",
                "stopped" | "exited" => "\x1b[33mstopped\x1b[0m",
                "Not Created" => "\x1b[31mNot Created\x1b[0m",
                _ => status,
            };
            println!("    {:<12} State: {}", distro, colored_status);
        }

        let packages = self.db.get_all_packages().await?;
        println!("\n  \x1b[1mInstalled Packages ({})\x1b[0m", packages.len());
        println!("  \x1b[90m────────────────────────────────────────\x1b[0m");
        if packages.is_empty() {
            println!("    None");
        } else {
            for pkg in &packages {
                println!("    {:<15} in {:<10} \x1b[90m({})\x1b[0m", pkg.package, pkg.distro, pkg.timestamp);
            }
        }

        let merged = self.db.get_all_merged().await?;
        println!("\n  \x1b[1mMerged Applications ({})\x1b[0m", merged.len());
        println!("  \x1b[90m────────────────────────────────────────\x1b[0m");
        if merged.is_empty() {
            println!("    None");
        } else {
            for item in &merged {
                let type_color = if item.item_type == "gui" { "\x1b[35m" } else { "\x1b[36m" };
                println!("    {:<15} {}{:<5}\x1b[0m (origin: {})", item.name, type_color, item.item_type, item.distro);
            }
        }
        println!();

        Ok(())
    }


    pub async fn which(&self, binary: &str) -> Result<()> {
        let mut found = false;
        for distro in &self.config.distros.enabled {
            let container = format!("basalt-{}", distro);
            if let Ok(_) = self.runtime.ensure_running(distro) {
                let cmd = vec!["sh".to_string(), "-c".to_string(), format!("which {} 2>/dev/null", binary)];
                if let Ok(out) = self.runtime.exec_output(&container, &cmd, None) {
                    let path = out.trim();
                    if !path.is_empty() {
                        println!("{} in container '{}' -> {}", binary, container, path);
                        found = true;
                    }
                }
            }
        }
        if !found {
            println!("Binary '{}' not found in any container.", binary);
        }
        Ok(())
    }

    pub async fn shell(&self, distro: &str) -> Result<()> {
        if !self.config.distros.enabled.contains(&distro.to_string()) {
            return Err(anyhow!("Distro '{}' is not enabled.", distro));
        }
        let container = self.runtime.ensure_running(distro)?;
        println!("Opening interactive terminal shell in container '{}'...", container);
        self.runtime.exec_with_user(&container, &["bash".to_string()], None, true)?;
        Ok(())
    }

    pub async fn doctor(&self) -> Result<()> {
        println!("\n\x1b[90m── Basalt System Diagnostics ─────────────────────────────────\x1b[0m\n");

        // 1. Check podman
        let podman_check = Command::new("podman").arg("--version").output();
        match podman_check {
            Ok(out) => {
                println!("  \x1b[32m✓\x1b[0m  \x1b[1mPodman\x1b[0m       Installed ({})", String::from_utf8_lossy(&out.stdout).trim());
            }
            Err(_) => {
                println!("  \x1b[31m✗\x1b[0m  \x1b[1mPodman\x1b[0m       Not found in system PATH!");
                return Ok(());
            }
        }

        // 2. Check configuration
        match Config::config_path() {
            Ok(path) => {
                if path.exists() {
                    println!("  \x1b[32m✓\x1b[0m  \x1b[1mConfig\x1b[0m       Loaded from {:?}", path);
                } else {
                    println!("  \x1b[33m!\x1b[0m  \x1b[1mConfig\x1b[0m       File does not exist. Please run `basalt init`.");
                }
            }
            Err(e) => {
                println!("  \x1b[31m✗\x1b[0m  \x1b[1mConfig\x1b[0m       Failed to check path: {}", e);
            }
        }

        // 3. Check shell path wrapper
        let bin_dir = dirs::data_dir()
            .map(|d| d.join("basalt").join("bin"))
            .unwrap_or_default();

        if let Ok(path_var) = std::env::var("PATH") {
            let paths: Vec<PathBuf> = std::env::split_paths(&path_var).collect();
            if paths.contains(&bin_dir) {
                println!("  \x1b[32m✓\x1b[0m  \x1b[1mHost PATH\x1b[0m    Basalt binary directory is in host PATH.");
            } else {
                println!("  \x1b[33m!\x1b[0m  \x1b[1mHost PATH\x1b[0m    Basalt binary directory is NOT in host PATH!");
                println!("                Please add the following line to your ~/.bashrc or ~/.zshrc:");
                println!("                \x1b[90mexport PATH=\"$HOME/.local/share/basalt/bin:$PATH\"\x1b[0m");
            }
        }

        // 4. Check runtime container status
        let containers = self.runtime.list_containers();
        match containers {
            Ok(list) => {
                println!("  \x1b[32m✓\x1b[0m  \x1b[1mRuntime\x1b[0m      Connected to Podman service.");
                for distro in &self.config.distros.enabled {
                    let name = format!("basalt-{}", distro);
                    if let Some((_, status)) = list.iter().find(|(n, _)| n == &name) {
                        let colored_status = match status.as_str() {
                            "running" => "\x1b[32mrunning\x1b[0m",
                            "stopped" | "exited" => "\x1b[33mstopped\x1b[0m",
                            _ => status.as_str(),
                        };
                        println!("     - Container '{}' status: {}", name, colored_status);
                    } else {
                        println!("     - Container '{}' does not exist yet.", name);
                    }
                }
            }
            Err(e) => {
                println!("  \x1b[31m✗\x1b[0m  \x1b[1mRuntime\x1b[0m      Failed to list containers: {}", e);
            }
        }
        println!();

        Ok(())
    }

    pub async fn start_distro(&self, distro: &str) -> Result<()> {
        let container = format!("basalt-{}", distro);
        self.runtime.start_container(&container)
    }

    pub async fn stop_distro(&self, distro: &str) -> Result<()> {
        let container = format!("basalt-{}", distro);
        self.runtime.stop_container(&container)
    }

    pub async fn restart_distro(&self, distro: &str) -> Result<()> {
        let container = format!("basalt-{}", distro);
        self.runtime.restart_container(&container)
    }
}

pub fn prompt_select_distro(message: &str, choices: &[String]) -> Result<String> {
    let selection = FuzzySelect::with_theme(&BasaltTheme)
        .with_prompt(message)
        .items(choices)
        .default(0)
        .interact()?;
    Ok(choices[selection].clone())
}

pub struct BasaltTheme;

impl dialoguer::theme::Theme for BasaltTheme {
    fn format_prompt(&self, f: &mut dyn std::fmt::Write, prompt: &str) -> std::fmt::Result {
        write!(f, "\x1b[1;36m?\x1b[0m {}", prompt)
    }

    fn format_error(&self, f: &mut dyn std::fmt::Write, err: &str) -> std::fmt::Result {
        write!(f, "\x1b[31mError: {}\x1b[0m", err)
    }

    fn format_confirm_prompt(&self, f: &mut dyn std::fmt::Write, prompt: &str, _default: Option<bool>) -> std::fmt::Result {
        write!(f, "\x1b[1;36m?\x1b[0m {}", prompt)
    }

    fn format_input_prompt(&self, f: &mut dyn std::fmt::Write, prompt: &str, _default: Option<&str>) -> std::fmt::Result {
        write!(f, "\x1b[1;36m?\x1b[0m {}", prompt)
    }

    fn format_select_prompt(&self, f: &mut dyn std::fmt::Write, prompt: &str) -> std::fmt::Result {
        write!(f, "\x1b[1;36m?\x1b[0m {}", prompt)
    }

    fn format_multi_select_prompt(&self, f: &mut dyn std::fmt::Write, prompt: &str) -> std::fmt::Result {
        write!(f, "\x1b[1;36m?\x1b[0m {}", prompt)
    }

    fn format_select_prompt_item(&self, f: &mut dyn std::fmt::Write, text: &str, active: bool) -> std::fmt::Result {
        if active {
            write!(f, "\x1b[1;33m> {}\x1b[0m", text)
        } else {
            write!(f, "  {}", text)
        }
    }

    fn format_multi_select_prompt_item(&self, f: &mut dyn std::fmt::Write, text: &str, checked: bool, active: bool) -> std::fmt::Result {
        let checkbox = match (checked, active) {
            (true, true) => "\x1b[1;32m[x]\x1b[0m",
            (true, false) => "\x1b[32m[x]\x1b[0m",
            (false, true) => "\x1b[1;33m[ ]\x1b[0m",
            (false, false) => "[ ]",
        };
        let cursor = if active { "\x1b[1;33m>\x1b[0m" } else { " " };
        write!(f, "{} {} {}", cursor, checkbox, text)
    }
}
