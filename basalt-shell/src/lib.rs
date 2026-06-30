//! # basalt-shell
//!
//! Host integration layer for Basalt.
//!
//! Responsible for creating and removing the two kinds of host-side wrappers
//! that make container-installed software accessible from the host:
//!
//! - **CLI wrappers** — thin shell scripts placed in `~/.local/share/basalt/bin/`
//!   that forward invocations to `basalt run -d <distro> <cmd>`.
//! - **GUI wrappers** — `.desktop` entries written to `~/.local/share/applications/`
//!   with `Exec=` lines rewritten to route through Basalt.

use anyhow::{anyhow, Result};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

pub fn create_cli_wrapper(name: &str, distro: &str) -> Result<PathBuf> {
    let bin_dir = dirs::data_dir()
        .ok_or_else(|| anyhow!("Could not resolve local data directory"))?
        .join("basalt")
        .join("bin");

    fs::create_dir_all(&bin_dir)?;
    let wrapper_path = bin_dir.join(name);

    let content = format!(
        "#!/bin/sh\nexec basalt run -d {} {} \"$@\"\n",
        distro, name
    );

    fs::write(&wrapper_path, content)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&wrapper_path)?.permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&wrapper_path, perms)?;
    }

    Ok(wrapper_path)
}

pub fn remove_cli_wrapper(name: &str) -> Result<()> {
    let bin_dir = dirs::data_dir()
        .ok_or_else(|| anyhow!("Could not resolve local data directory"))?
        .join("basalt")
        .join("bin");
    let wrapper_path = bin_dir.join(name);
    if wrapper_path.exists() {
        fs::remove_file(wrapper_path)?;
    }
    Ok(())
}

pub fn create_gui_wrapper(
    name: &str,
    distro: &str,
    desktop_content: &str,
    icon_host_path: Option<&str>,
) -> Result<PathBuf> {
    let app_dir = dirs::data_dir()
        .ok_or_else(|| anyhow!("Could not resolve local applications directory"))?
        .join("applications");

    fs::create_dir_all(&app_dir)?;
    let desktop_path = app_dir.join(format!("basalt-{}.desktop", name));

    let mut new_lines = Vec::new();
    for line in desktop_content.lines() {
        if line.starts_with("Exec=") {
            let cmd_part = &line[5..];
            // If the command is already absolute or starts with quotes/env, handle it.
            // But usually Exec=executable [args]
            new_lines.push(format!("Exec=basalt run -d {} {}", distro, cmd_part));
        } else if line.starts_with("TryExec=") {
            let cmd_part = &line[8..];
            new_lines.push(format!("TryExec=basalt run -d {} {}", distro, cmd_part));
        } else if line.starts_with("Icon=") && icon_host_path.is_some() {
            new_lines.push(format!("Icon={}", icon_host_path.unwrap()));
        } else {
            new_lines.push(line.to_string());
        }
    }

    fs::write(&desktop_path, new_lines.join("\n"))?;

    // Refresh host desktop database
    let _ = Command::new("update-desktop-database")
        .arg(&app_dir)
        .status();

    Ok(desktop_path)
}

pub fn remove_gui_wrapper(name: &str) -> Result<()> {
    let app_dir = dirs::data_dir()
        .ok_or_else(|| anyhow!("Could not resolve local applications directory"))?
        .join("applications");
    let desktop_path = app_dir.join(format!("basalt-{}.desktop", name));
    if desktop_path.exists() {
        fs::remove_file(desktop_path)?;
    }

    // Refresh host desktop database
    let _ = Command::new("update-desktop-database")
        .arg(&app_dir)
        .status();

    Ok(())
}
