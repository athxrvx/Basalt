use anyhow::{Result, anyhow};
use basalt_registry::DistroType;
use basalt_runtime::ContainerRuntime;

use crate::{BasaltEngine, BasaltTheme};

pub async fn remove(
    engine: &mut BasaltEngine,
    pkg: &str,
    target_distro: Option<&str>,
) -> Result<()> {
    let distro = if let Some(d) = target_distro {
        if !engine.config.distros.enabled.contains(&d.to_string()) {
            return Err(anyhow!(
                "Distro '{}' is not enabled. Enabled distros: {:?}",
                d,
                engine.config.distros.enabled
            ));
        }
        d.to_string()
    } else {
        let distros = engine.db.get_package_distro(pkg).await?;
        if distros.is_empty() {
            println!(
                "\n  \x1b[33m!\x1b[0m Package '{}' is not tracked in basalt state database.",
                pkg
            );
            if engine.config.distros.enabled.is_empty() {
                return Err(anyhow!("No enabled distros in config."));
            }
            if engine.config.distros.enabled.len() == 1 {
                engine.config.distros.enabled[0].clone()
            } else {
                prompt_select_distro(
                    &format!(
                        "Select distro container to attempt removal of '{}' from:",
                        pkg
                    ),
                    &engine.config.distros.enabled,
                )?
            }
        } else if distros.len() == 1 {
            distros[0].clone()
        } else {
            prompt_select_distro(
                &format!(
                    "Package '{}' is tracked in multiple containers. Select which container to remove it from:",
                    pkg
                ),
                &distros,
            )?
        }
    };

    let pretty_name = get_pretty_name(&distro);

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
    let container = engine.runtime.ensure_running(&distro)?;
    let distro_type =
        DistroType::from_str(&distro).ok_or_else(|| anyhow!("Unknown distro: {}", distro))?;
    let remove_cmd = distro_type.remove_command(pkg);

    engine
        .runtime
        .exec_with_user(&container, &remove_cmd, Some("root"), false)?;
    engine.db.remove_package(pkg, &distro).await?;

    if let Ok(Some(_)) = engine.db.get_merged(pkg).await {
        println!(
            "\nPackage '{}' is currently merged on host. Automatically unmerging...",
            pkg
        );
        let _ = crate::commands::unmerge::unmerge(engine, pkg).await;
    }

    println!("\n\x1b[90m── Summary ───────────────────────────────────────────────────\x1b[0m\n");
    println!("\x1b[1mRemoved\x1b[0m      {}", pkg);
    println!("\x1b[1mContainer\x1b[0m    {}", pretty_name);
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

pub fn prompt_select_distro(message: &str, choices: &[String]) -> Result<String> {
    let selection = dialoguer::FuzzySelect::with_theme(&crate::BasaltTheme)
        .with_prompt(message)
        .items(choices)
        .default(0)
        .interact()?;
    Ok(choices[selection].clone())
}
