use anyhow::Result;
use basalt_runtime::ContainerRuntime;

use crate::BasaltEngine;

pub async fn start_distro(engine: &BasaltEngine, distro: &str) -> Result<()> {
    let container = format!("basalt-{}", distro);
    engine.runtime.start_container(&container)
}

pub async fn stop_distro(engine: &BasaltEngine, distro: &str) -> Result<()> {
    let container = format!("basalt-{}", distro);
    engine.runtime.stop_container(&container)
}

pub async fn restart_distro(engine: &BasaltEngine, distro: &str) -> Result<()> {
    let container = format!("basalt-{}", distro);
    engine.runtime.restart_container(&container)
}
