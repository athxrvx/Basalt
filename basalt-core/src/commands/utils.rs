use anyhow::{Result, anyhow};
use basalt_runtime::ContainerRuntime;

use crate::BasaltEngine;

pub async fn resolve_distro_for_cmd(engine: &BasaltEngine, cmd: &str) -> Result<String> {
    // 1. Check mapping
    if let Some(distro) = engine.config.mappings.get(cmd) {
        if engine.config.distros.enabled.contains(distro) {
            return Ok(distro.clone());
        }
    }

    // 2. Scan containers
    let mut found_distros = Vec::new();
    for distro in &engine.config.distros.enabled {
        let container = format!("basalt-{}", distro);
        if let Ok(_) = engine.runtime.ensure_running(distro) {
            let check_cmd = vec![
                "sh".to_string(),
                "-c".to_string(),
                format!("command -v {}", cmd),
            ];
            if let Ok(out) = engine.runtime.exec_output(&container, &check_cmd, None) {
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
        match engine.config.global.mode.as_str() {
            "auto" => {
                if found_distros.contains(&engine.config.global.default_distro) {
                    return Ok(engine.config.global.default_distro.clone());
                }
                return Ok(found_distros[0].clone());
            }
            "manual" => {
                let distro = crate::commands::remove::prompt_select_distro(
                    &format!(
                        "Multiple containers have command '{}'. Select container to run in:",
                        cmd
                    ),
                    &found_distros,
                )?;
                return Ok(distro);
            }
            "hybrid" => {
                let distro = crate::commands::remove::prompt_select_distro(
                    &format!(
                        "Conflict: command '{}' found in multiple distros. Select container to run in:",
                        cmd
                    ),
                    &found_distros,
                )?;
                return Ok(distro);
            }
            _ => {}
        }
    }

    // 4. Fallback to default
    if engine
        .config
        .distros
        .enabled
        .contains(&engine.config.global.default_distro)
    {
        Ok(engine.config.global.default_distro.clone())
    } else if !engine.config.distros.enabled.is_empty() {
        Ok(engine.config.distros.enabled[0].clone())
    } else {
        Err(anyhow!("No enabled distros in config."))
    }
}
