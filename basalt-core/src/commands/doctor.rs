use anyhow::Result;
use basalt_runtime::ContainerRuntime;
use std::path::PathBuf;
use std::process::Command;

use crate::{BasaltEngine, Config};

pub async fn doctor(engine: &BasaltEngine) -> Result<()> {
    println!("\n\x1b[90m── Basalt System Diagnostics ─────────────────────────────────\x1b[0m\n");

    // 1. Check podman
    let podman_check = Command::new("podman").arg("--version").output();
    match podman_check {
        Ok(out) => {
            println!(
                "  \x1b[32m✓\x1b[0m  \x1b[1mPodman\x1b[0m       Installed ({})",
                String::from_utf8_lossy(&out.stdout).trim()
            );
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
                println!(
                    "  \x1b[32m✓\x1b[0m  \x1b[1mConfig\x1b[0m       Loaded from {:?}",
                    path
                );
            } else {
                println!(
                    "  \x1b[33m!\x1b[0m  \x1b[1mConfig\x1b[0m       File does not exist. Please run `basalt init`."
                );
            }
        }
        Err(e) => {
            println!(
                "  \x1b[31m✗\x1b[0m  \x1b[1mConfig\x1b[0m       Failed to check path: {}",
                e
            );
        }
    }

    // 3. Check shell path wrapper
    let bin_dir = dirs::data_dir()
        .map(|d| d.join("basalt").join("bin"))
        .unwrap_or_default();

    if let Ok(path_var) = std::env::var("PATH") {
        let paths: Vec<PathBuf> = std::env::split_paths(&path_var).collect();
        if paths.contains(&bin_dir) {
            println!(
                "  \x1b[32m✓\x1b[0m  \x1b[1mHost PATH\x1b[0m    Basalt binary directory is in host PATH."
            );
        } else {
            println!(
                "  \x1b[33m!\x1b[0m  \x1b[1mHost PATH\x1b[0m    Basalt binary directory is NOT in host PATH!"
            );
            println!(
                "                Please add the following line to your ~/.bashrc or ~/.zshrc:"
            );
            println!(
                "                \x1b[90mexport PATH=\"$HOME/.local/share/basalt/bin:$PATH\"\x1b[0m"
            );
        }
    }

    // 4. Check runtime container status
    let containers = engine.runtime.list_containers();
    match containers {
        Ok(list) => {
            println!("  \x1b[32m✓\x1b[0m  \x1b[1mRuntime\x1b[0m      Connected to Podman service.");
            for distro in &engine.config.distros.enabled {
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
            println!(
                "  \x1b[31m✗\x1b[0m  \x1b[1mRuntime\x1b[0m      Failed to list containers: {}",
                e
            );
        }
    }
    println!();

    Ok(())
}
