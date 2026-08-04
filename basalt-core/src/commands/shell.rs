use anyhow::{Result, anyhow};
use basalt_runtime::ContainerRuntime;

use crate::BasaltEngine;

pub async fn shell(engine: &BasaltEngine, distro: &str) -> Result<()> {
    if !engine.config.distros.enabled.contains(&distro.to_string()) {
        return Err(anyhow!("Distro '{}' is not enabled.", distro));
    }
    let container = engine.runtime.ensure_running(distro)?;
    println!(
        "Opening interactive terminal shell in container '{}'...",
        container
    );
    engine
        .runtime
        .exec_with_user(&container, &["bash".to_string()], None, true)?;
    Ok(())
}
