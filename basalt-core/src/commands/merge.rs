use anyhow::{Result, anyhow};
use basalt_registry::DistroType;
use basalt_runtime::ContainerRuntime;
use std::path::Path;
use std::process::Command;

use crate::{BasaltEngine, basalt_shell, commands::utils::resolve_distro_for_cmd};

pub async fn merge(engine: &mut BasaltEngine, target: &str) -> Result<()> {
    let distro = resolve_distro_for_cmd(engine, target).await?;
    let container = engine.runtime.ensure_running(&distro)?;

    // Search for desktop entry inside container
    let find_cmd = vec![
        "sh".to_string(),
        "-c".to_string(),
        format!(
            "find /usr/share/applications -name '*{}*.desktop' 2>/dev/null",
            target
        ),
    ];

    let mut desktop_path = None;
    if let Ok(out) = engine.runtime.exec_output(&container, &find_cmd, None) {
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
        let content = engine.runtime.exec_output(&container, &cat_cmd, None)?;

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
            if let Ok(container_icon_path) =
                engine.runtime.exec_output(&container, &icon_find, None)
            {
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

        let host_path =
            basalt_shell::create_gui_wrapper(target, &distro, &content, icon_host_path.as_deref())?;
        let _cli_host_path = basalt_shell::create_cli_wrapper(target, &distro)?;
        engine
            .db
            .add_merged(target, "gui", &distro, host_path.to_str().unwrap())
            .await?;
        println!(
            "GUI application '{}' merged successfully. Host desktop file and CLI wrapper created.",
            target
        );
    } else {
        println!("No desktop entry found in container. Merging as a CLI wrapper tool...");
        let host_path = basalt_shell::create_cli_wrapper(target, &distro)?;
        engine
            .db
            .add_merged(target, "cli", &distro, host_path.to_str().unwrap())
            .await?;
        println!(
            "CLI tool '{}' merged successfully. Host PATH wrapper created.",
            target
        );
    }

    Ok(())
}
