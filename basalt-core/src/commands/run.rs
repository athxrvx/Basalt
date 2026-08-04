use anyhow::{Result, anyhow};
use basalt_runtime::ContainerRuntime;

use crate::{BasaltEngine, commands::utils::resolve_distro_for_cmd};

pub async fn run_cmd(
    engine: &BasaltEngine,
    distro: Option<&str>,
    cmd_with_args: &[String],
) -> Result<()> {
    if cmd_with_args.is_empty() {
        return Err(anyhow!("No command provided to run."));
    }
    let target_distro = if let Some(d) = distro {
        if !engine.config.distros.enabled.contains(&d.to_string()) {
            return Err(anyhow!(
                "Distro '{}' is not enabled in basalt configuration.",
                d
            ));
        }
        d.to_string()
    } else {
        let cmd = &cmd_with_args[0];
        resolve_distro_for_cmd(engine, cmd).await?
    };

    let container = engine.runtime.ensure_running(&target_distro)?;
    engine
        .runtime
        .exec_with_user(&container, cmd_with_args, None, true)?;
    Ok(())
}
