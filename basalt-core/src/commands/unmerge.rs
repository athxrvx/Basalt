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
