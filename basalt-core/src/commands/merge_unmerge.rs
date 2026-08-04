use anyhow::Result;
use basalt_shell;

use crate::BasaltEngine;

pub async fn unmerge(engine: &mut BasaltEngine, target: &str) -> Result<()> {
    let item = engine.db.get_merged(target).await?;
    match item {
        Some(merged) => {
            if merged.item_type == "gui" {
                basalt_shell::remove_gui_wrapper(target)?;
                let _ = basalt_shell::remove_cli_wrapper(target);
            } else {
                basalt_shell::remove_cli_wrapper(target)?;
            }
            engine.db.remove_merged(target).await?;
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

pub async fn list_merged(engine: &BasaltEngine) -> Result<()> {
    let items = engine.db.get_all_merged().await?;
    if items.is_empty() {
        println!("\n  \x1b[33m!\x1b[0m No tools or applications are currently merged onto host.\n");
        return Ok(());
    }
    println!("\n\x1b[90m── Merged Host Integrations ──────────────────────────────────\x1b[0m\n");
    println!(
        "  \x1b[1m{:<15} {:<8} {:<15} {}\x1b[0m",
        "Application", "Type", "Container", "Host Location"
    );
    println!(
        "  \x1b[90m────────────────────────────────────────────────────────────────────────────\x1b[0m"
    );
    for item in items {
        let pretty_name = get_pretty_name(&item.distro);
        let type_color = if item.item_type == "gui" {
            "\x1b[35m"
        } else {
            "\x1b[36m"
        };
        println!(
            "  {:<15} {}{:<8}\x1b[0m {:<15} \x1b[90m{}\x1b[0m",
            item.name, type_color, item.item_type, pretty_name, item.host_path
        );
    }
    println!();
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
