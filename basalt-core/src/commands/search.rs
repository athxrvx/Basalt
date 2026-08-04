use anyhow::Result;
use basalt_registry::DistroType;
use basalt_runtime::ContainerRuntime;

use crate::BasaltEngine;

pub async fn search(engine: &BasaltEngine, pkg: &str) -> Result<()> {
    println!(
        "\n\x1b[90m── Search: {} ────────────────────────────────────────────────\x1b[0m\n",
        pkg
    );
    for distro in &engine.config.distros.enabled {
        let pretty_name = get_pretty_name(distro);
        println!("\x1b[1;34mContainer: {}\x1b[0m", pretty_name);
        println!("\x1b[90m────────────────────────────────────────\x1b[0m");
        let container = match engine.runtime.ensure_running(distro) {
            Ok(c) => c,
            Err(e) => {
                println!("Failed to start container for {}: {}", distro, e);
                continue;
            }
        };
        let distro_type = DistroType::from_str(distro).unwrap();
        let search_cmd = distro_type.search_command(pkg);
        let _ = engine
            .runtime
            .exec_with_user(&container, &search_cmd, None, true);
        println!();
    }
    Ok(())
}

pub async fn update(engine: &BasaltEngine) -> Result<()> {
    println!("\n\x1b[90m── Updating Containers ───────────────────────────────────────\x1b[0m\n");
    for distro in &engine.config.distros.enabled {
        let pretty_name = get_pretty_name(distro);
        println!("\x1b[1;34mUpdating: {}\x1b[0m", pretty_name);
        println!("\x1b[90m────────────────────────────────────────\x1b[0m");
        let container = match engine.runtime.ensure_running(distro) {
            Ok(c) => c,
            Err(e) => {
                println!("Failed to start container for {}: {}", distro, e);
                continue;
            }
        };
        let distro_type = DistroType::from_str(distro).unwrap();
        let update_cmd = distro_type.update_command();
        let _ = engine
            .runtime
            .exec_with_user(&container, &update_cmd, Some("root"), false);
        println!();
    }
    Ok(())
}

fn get_pretty_name(distro: &str) -> &'static str {
    match distro {
        "ubuntu" => "Ubuntu",
        "debian" => "Debian",
        "fedora" => "Fedora",
        "archlinux" | "arch" => "Arch Linux",
        other => other,
    }
}
