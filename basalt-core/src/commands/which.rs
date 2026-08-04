use anyhow::Result;
use basalt_runtime::ContainerRuntime;

use crate::BasaltEngine;

pub async fn which(engine: &BasaltEngine, binary: &str) -> Result<()> {
    let mut found = false;
    for distro in &engine.config.distros.enabled {
        let container = format!("basalt-{}", distro);
        if let Ok(_) = engine.runtime.ensure_running(distro) {
            let cmd = vec![
                "sh".to_string(),
                "-c".to_string(),
                format!("which {} 2>/dev/null", binary),
            ];
            if let Ok(out) = engine.runtime.exec_output(&container, &cmd, None) {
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
