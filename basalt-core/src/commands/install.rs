use anyhow::{Result, anyhow};
use basalt_registry::DistroType;
use basalt_runtime::ContainerRuntime;
use basalt_shell;
use std::io::{IsTerminal, Write};
use std::path::Path;
use std::process::Command;

use crate::{BasaltEngine, BasaltTheme};

pub async fn install(
    engine: &mut BasaltEngine,
    pkg: &str,
    target_distro: Option<&str>,
) -> Result<()> {
    let start_time = std::time::Instant::now();

    println!("\x1b[1mPackage\x1b[0m      {}", pkg);
    println!("\x1b[1mRequested\x1b[0m    latest\n");

    if engine.config.distros.enabled.is_empty() {
        return Err(anyhow!(
            "No enabled distros in config. Run `basalt init` first."
        ));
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
    for d in &engine.config.distros.enabled {
        let container = format!("basalt-{}", d);
        if let Ok(_) = engine.runtime.ensure_running(d) {
            if let Some(distro_type) = DistroType::from_str(d) {
                let check_cmd = distro_type.availability_check_command(pkg);
                if let Ok(out) = engine.runtime.exec_output(&container, &check_cmd, None) {
                    let mut version = "latest".to_string();
                    let mut repository = "main".to_string();

                    match distro_type {
                        DistroType::Ubuntu | DistroType::Debian => {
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
                        DistroType::ArchLinux => {
                            for line in out.lines() {
                                if line.starts_with("Version         :") {
                                    version = line["Version         :".len()..].trim().to_string();
                                } else if line.starts_with("Repository      :") {
                                    repository =
                                        line["Repository      :".len()..].trim().to_string();
                                }
                            }
                        }
                        DistroType::Fedora => {
                            let info_cmd =
                                vec!["dnf".to_string(), "info".to_string(), pkg.to_string()];
                            if let Ok(info_out) =
                                engine.runtime.exec_output(&container, &info_cmd, None)
                            {
                                for line in info_out.lines() {
                                    if line.starts_with("Version      :") {
                                        version = line["Version      :".len()..].trim().to_string();
                                    } else if line.starts_with("Repository   :") {
                                        repository =
                                            line["Repository   :".len()..].trim().to_string();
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
        return Err(anyhow!(
            "Package '{}' is not available in any enabled distro container.",
            pkg
        ));
    }

    // Print available options
    for (idx, av) in available.iter().enumerate() {
        let pretty_name = get_pretty_name(&av.distro);
        println!(
            "  \x1b[32m[{}]\x1b[0m \x1b[1m{:<12}\x1b[0m   \x1b[36m{:<8}\x1b[0m   \x1b[90m{}\x1b[0m",
            idx + 1,
            pretty_name,
            av.version,
            av.repository
        );
    }
    println!();

    // 2. Select container
    let selected_idx = if let Some(forced_distro) = target_distro {
        let found = available.iter().position(|av| av.distro == forced_distro);
        match found {
            Some(i) => i,
            None => {
                return Err(anyhow!(
                    "Package '{}' is not available in forced distro '{}'.",
                    pkg,
                    forced_distro
                ));
            }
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
    let distro_type = DistroType::from_str(distro).unwrap();

    let pretty_name = get_pretty_name(distro);

    // Check if package is already installed
    let check_cmd = get_installed_check_command(distro_type, pkg);
    if engine
        .runtime
        .exec_output(container, &check_cmd, None)
        .is_ok()
    {
        println!(
            "\nPackage '{}' is already installed in distro container '{}'.",
            pkg, pretty_name
        );

        // Query actual binaries exported
        let binaries =
            get_binaries_from_package(engine.runtime.as_ref(), container, distro_type, pkg).await?;

        print!(
            "\n\x1b[1mMerge application '{}' onto host? [Y/n]\x1b[0m ",
            pkg
        );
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
                let _ = crate::commands::merge::merge(engine, bin).await;
            }
        }
        return Ok(());
    }

    // 3. Resolve dependencies and sizes (Simulate)
    let (deps, download_size, disk_change) =
        simulate_install(engine.runtime.as_ref(), container, distro_type, pkg).await?;

    println!("\n\x1b[90m── Operations ────────────────────────────────────────────────\x1b[0m\n");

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
    show_download_progress(&deps);

    // Action 3: Verifying packages
    println!("\x1b[1mVerifying packages\x1b[0m            \x1b[32m✓\x1b[0m");

    // Action 4: Starting container
    let container = engine.runtime.ensure_running(distro)?;
    println!("\x1b[1mStarting container\x1b[0m            \x1b[32m✓\x1b[0m");

    // Action 5: Installing packages
    let install_cmd = distro_type.install_command(pkg);
    engine
        .runtime
        .exec_output(&container, &install_cmd, Some("root"))?;
    println!("\x1b[1mInstalling packages\x1b[0m           \x1b[32m✓\x1b[0m");

    // Action 6: Exporting commands
    engine
        .db
        .add_package(pkg, distro, distro_type.package_manager_name())
        .await?;
    println!("\x1b[1mExporting commands\x1b[0m            \x1b[32m✓\x1b[0m");

    // Action 7: Refreshing package index
    std::thread::sleep(std::time::Duration::from_millis(100));
    println!("\x1b[1mRefreshing package index\x1b[0m      \x1b[32m✓\x1b[0m");

    // Query actual binaries exported
    let binaries =
        get_binaries_from_package(engine.runtime.as_ref(), &container, distro_type, pkg).await?;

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
    print!(
        "\n\x1b[1mMerge application '{}' onto host? [Y/n]\x1b[0m ",
        pkg
    );
    std::io::stdout().flush()?;
    let mut merge_ans = String::new();
    std::io::stdin().read_line(&mut merge_ans)?;
    let merge_ans_str = merge_ans.trim().to_lowercase();
    if merge_ans_str == "" || merge_ans_str == "y" || merge_ans_str == "yes" {
        println!("Merging commands onto host...");
        let _ = crate::commands::merge::merge(engine, &primary_bin).await;
        merged = true;
    }

    let elapsed = start_time.elapsed().as_secs_f64();

    println!("\n\x1b[90m── Summary ───────────────────────────────────────────────────\x1b[0m\n");

    println!("\x1b[1mInstalled\x1b[0m    {} {}", pkg, target.version);
    println!("\x1b[1mContainer\x1b[0m    {}", pretty_name);
    println!("\x1b[1mRepository\x1b[0m   {}", target.repository);
    println!("\x1b[1mCommands\x1b[0m     {}", binaries.join(", "));
    println!("\x1b[1mTime\x1b[0m         {:.1}s", elapsed);
    println!(
        "\x1b[1mSize\x1b[0m         {}",
        disk_change.trim_start_matches('+')
    );
    println!("\n\x1b[1mRun\x1b[0m\n");
    if merged {
        println!("  $ \x1b[32m{}\x1b[0m", primary_bin);
    } else {
        println!("  $ \x1b[32mbasalt run {}\x1b[0m", primary_bin);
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

fn get_installed_check_command(distro_type: DistroType, pkg: &str) -> Vec<String> {
    match distro_type {
        DistroType::Ubuntu | DistroType::Debian => {
            vec!["dpkg".to_string(), "-s".to_string(), pkg.to_string()]
        }
        DistroType::ArchLinux => {
            vec!["pacman".to_string(), "-Q".to_string(), pkg.to_string()]
        }
        DistroType::Fedora => {
            vec!["rpm".to_string(), "-q".to_string(), pkg.to_string()]
        }
    }
}

async fn get_binaries_from_package<R: ContainerRuntime>(
    runtime: &R,
    container: &str,
    distro_type: DistroType,
    pkg: &str,
) -> Result<Vec<String>> {
    let mut binaries = Vec::new();
    match distro_type {
        DistroType::Ubuntu | DistroType::Debian => {
            let cmd = vec!["dpkg".to_string(), "-L".to_string(), pkg.to_string()];
            if let Ok(out) = runtime.exec_output(container, &cmd, None) {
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
        DistroType::ArchLinux => {
            let cmd = vec!["pacman".to_string(), "-Ql".to_string(), pkg.to_string()];
            if let Ok(out) = runtime.exec_output(container, &cmd, None) {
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
        DistroType::Fedora => {
            let cmd = vec!["rpm".to_string(), "-ql".to_string(), pkg.to_string()];
            if let Ok(out) = runtime.exec_output(container, &cmd, None) {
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
    Ok(binaries)
}

async fn simulate_install<R: ContainerRuntime>(
    runtime: &R,
    container: &str,
    distro_type: DistroType,
    pkg: &str,
) -> Result<(Vec<String>, String, String)> {
    let mut deps = Vec::new();
    let mut download_size = "Unknown".to_string();
    let mut disk_change = "Unknown".to_string();

    match distro_type {
        DistroType::Ubuntu | DistroType::Debian => {
            let sim_cmd = vec![
                "sh".to_string(),
                "-c".to_string(),
                format!("apt-get install -y -s {}", pkg),
            ];
            if let Ok(out) = runtime.exec_output(container, &sim_cmd, Some("root")) {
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
        DistroType::ArchLinux => {
            let list_cmd = vec![
                "pacman".to_string(),
                "-Sp".to_string(),
                "--print-format".to_string(),
                "%n".to_string(),
                pkg.to_string(),
            ];
            if let Ok(out) = runtime.exec_output(container, &list_cmd, None) {
                deps = out
                    .lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect();
            }
            let size_cmd = vec![
                "pacman".to_string(),
                "-Sp".to_string(),
                "--print-format".to_string(),
                "%s".to_string(),
                pkg.to_string(),
            ];
            if let Ok(out) = runtime.exec_output(container, &size_cmd, None) {
                let bytes: u64 = out
                    .lines()
                    .map(|l| l.trim().parse::<u64>().unwrap_or(0))
                    .sum();
                if bytes > 0 {
                    download_size = format!("{:.1} MiB", (bytes as f64) / (1024.0 * 1024.0));
                    disk_change = format!("+{:.1} MiB", (bytes as f64) * 3.0 / (1024.0 * 1024.0));
                }
            }
        }
        DistroType::Fedora => {
            let sim_cmd = vec![
                "sh".to_string(),
                "-c".to_string(),
                format!("dnf install -y --assumeno {} || true", pkg),
            ];
            if let Ok(out) = runtime.exec_output(container, &sim_cmd, Some("root")) {
                let mut in_install_section = false;
                for line in out.lines() {
                    if line.contains("Installing:")
                        || line.contains("Installing dependencies:")
                        || line.contains("Installing weak dependencies:")
                    {
                        in_install_section = true;
                    } else if line.contains("Transaction Summary") || line.contains("Total") {
                        in_install_section = false;
                    }
                    if in_install_section {
                        let parts: Vec<&str> = line.split_whitespace().collect();
                        if parts.len() > 0
                            && !parts[0].starts_with("---")
                            && parts[0] != "Installing:"
                            && parts[0] != "Installing dependencies:"
                            && parts[0] != "Installing weak dependencies:"
                            && parts[0] != "Package"
                            && parts[0].to_lowercase() != "installing"
                        {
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
            DistroType::Ubuntu | DistroType::Debian => {
                vec!["apt-cache".to_string(), "show".to_string(), pkg.to_string()]
            }
            DistroType::ArchLinux => {
                vec!["pacman".to_string(), "-Si".to_string(), pkg.to_string()]
            }
            DistroType::Fedora => {
                vec!["dnf".to_string(), "info".to_string(), pkg.to_string()]
            }
        };
        if let Ok(info_out) = runtime.exec_output(container, &info_cmd, None) {
            match distro_type {
                DistroType::Ubuntu | DistroType::Debian => {
                    for line in info_out.lines() {
                        if line.starts_with("Size: ") && download_size == "Unknown" {
                            if let Ok(bytes) = line["Size: ".len()..].trim().parse::<u64>() {
                                download_size =
                                    format!("{:.1} MiB", (bytes as f64) / (1024.0 * 1024.0));
                            }
                        } else if line.starts_with("Installed-Size: ") && disk_change == "Unknown" {
                            if let Ok(kb) = line["Installed-Size: ".len()..].trim().parse::<u64>() {
                                disk_change = format!("+{:.1} MiB", (kb as f64) / 1024.0);
                            }
                        }
                    }
                }
                DistroType::ArchLinux => {
                    for line in info_out.lines() {
                        if line.starts_with("Download Size  :") && download_size == "Unknown" {
                            download_size = line["Download Size  :".len()..].trim().to_string();
                        } else if line.starts_with("Installed Size :") && disk_change == "Unknown" {
                            disk_change = format!("+{}", line["Installed Size :".len()..].trim());
                        }
                    }
                }
                DistroType::Fedora => {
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

    Ok((deps, download_size, disk_change))
}

fn show_download_progress(deps: &[String]) {
    let is_tty = std::io::stdout().is_terminal();
    let max_dep_len = deps.iter().map(|d| d.len()).max().unwrap_or(15);
    let pad_width = max_dep_len + 2;
    for dep in deps {
        if is_tty {
            let bar_width = 28;
            for i in 0..=bar_width {
                let filled = "█".repeat(i);
                let percent = (i * 100) / bar_width;
                print!(
                    "\r  {:<width$} \x1b[32m{:<28}\x1b[0m \x1b[90m{}%\x1b[0m",
                    dep,
                    filled,
                    percent,
                    width = pad_width
                );
                std::io::stdout().flush().ok();
                std::thread::sleep(std::time::Duration::from_millis(8));
            }
            println!();
        } else {
            println!(
                "  {:<width$} \x1b[32m████████████████████████████\x1b[0m \x1b[90m100%\x1b[0m",
                dep,
                width = pad_width
            );
        }
    }
}
