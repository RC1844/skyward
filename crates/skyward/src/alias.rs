//! Names for what the recovery mounted, so that a path written for the
//! installed system finds it here too: the system it keeps is also reachable
//! where Android names it, and the card where Android keeps the external one.
//!
//! A link is made next to what the recovery itself stands in, never over it:
//! `/system` holds the recovery and the programs it runs, so the installed
//! system is also named at `/system_installed` instead.

use anyhow::{Context, Result};
use std::path::Path;

/// Make `link` name `target`, taking away whatever link was there before:
/// a folder that is not a link is left as it is, and the link is not made.
pub fn link(link: &str, target: &Path) -> Result<()> {
    let at = Path::new(link);
    match std::fs::symlink_metadata(at) {
        Ok(meta) if meta.file_type().is_symlink() => {
            if std::fs::read_link(at).is_ok_and(|was| was == target) {
                return Ok(());
            }
            std::fs::remove_file(at).with_context(|| format!("take away the link {link}"))?;
        }
        // An empty folder of the name, as init makes for the shared storage,
        // is taken away for the link; a folder with anything in it is left,
        // and no link is made.
        Ok(meta) if meta.is_dir() => {
            if std::fs::remove_dir(at).is_err() {
                return Ok(());
            }
        }
        Ok(_) => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("look at {link}")),
    }
    std::os::unix::fs::symlink(target, at).with_context(|| format!("link {link} to {}", target.display()))
}

/// Where the installed system is also named.
pub const SYSTEM: &str = "/system_installed";

/// Where Android names a card by its filesystem UUID, as in `/storage/829D-18FC`.
#[allow(dead_code)] // used when the SD-card subsystem is ported
pub fn card_storage(uuid: &str) -> String {
    format!("/storage/{uuid}")
}

/// Make the Android name for a card: `/storage/<UUID>` naming the card's
/// mount point at `at`, creating `/storage` if need be.
#[allow(dead_code)] // used when the SD-card subsystem is ported
pub fn link_card(uuid: &str, at: &Path) -> Result<()> {
    std::fs::create_dir_all("/storage").context("make /storage")?;
    link(&card_storage(uuid), at)
}
