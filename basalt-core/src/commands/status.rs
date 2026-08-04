use anyhow::Result;
use basalt_runtime::ContainerRuntime;

use crate::BasaltEngine;

pub async fn status(engine: &BasaltEngine) -> Result<()> {
    println!("\n\x1b[90m── Basalt System Status ──────────────────────────────────────\x1b[0m\n");
    println!(
        "  \x1b[1mGlobal Mode\x1b[0m     \x1b[33m{}\x1b[0m",
        engine.config.global.mode
    );
    println!(
        "  \x1b[1mDefault Distro\x1b[0m  \x1b[35m{}\x1b[0m",
        engine.config.global.default_distro
    );

    println!("\n  \x1b[1mDistro Containers\x1b[0m");
    println!("  \x1b[90m────────────────────────────────────────\x1b[0m");
    let containers = engine.runtime.list_containers()?;
    for distro in &engine.config.distros.enabled {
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

    let packages = engine.db.get_all_packages().await?;
    println!("\n  \x1b[1mInstalled Packages ({})\x1b[0m", packages.len());
    println!("  \x1b[90m────────────────────────────────────────\x1b[0m");
    if packages.is_empty() {
        println!("    None");
    } else {
        for pkg in &packages {
            println!(
                "    {:<15} in {:<10} \x1b[90m({})\x1b[0m",
                pkg.package, pkg.distro, pkg.timestamp
            );
        }
    }

    let merged = engine.db.get_all_merged().await?;
    println!("\n  \x1b[1mMerged Applications ({})\x1b[0m", merged.len());
    println!("  \x1b[90m────────────────────────────────────────\x1b[0m");
    if merged.is_empty() {
        println!("    None");
    } else {
        for item in &merged {
            let type_color = if item.item_type == "gui" {
                "\x1b[35m"
            } else {
                "\x1b[36m"
            };
            println!(
                "    {:<15} {}{:<5}\x1b[0m (origin: {})",
                item.name, type_color, item.item_type, item.distro
            );
        }
    }
    println!();

    Ok(())
}
