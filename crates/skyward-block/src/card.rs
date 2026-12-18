//! The card in the phone's own slot: found among the kernel's disks by the
//! kind of storage the slot reports for it, and shown read only for the files
//! on it to be read, with the names it keeps them by.

use crate::usb::{self, Drive};
use anyhow::{Context, Result};
use std::fs;
use std::path::Path;

/// Where the kernel lists its disks, each a link to the device it is.
const SYS_BLOCK: &str = "/sys/block";

/// Where the slot says what kind of storage sits in it: `SD` for a card.
const TYPE: &str = "device/type";

/// The card in the phone's own slot, if one is in, by the name of its disk.
/// The phone's own storage hangs from another controller and reports another
/// kind, which this looks past.
pub fn card() -> Result<Option<Drive>> {
    Ok(cards()?.into_iter().next())
}

/// The cards in the phone's slots, by the names of their disks.
pub fn cards() -> Result<Vec<Drive>> {
    cards_in(Path::new(SYS_BLOCK))
}

fn cards_in(listed: &Path) -> Result<Vec<Drive>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(listed).with_context(|| format!("read {}", listed.display()))? {
        let link = entry.with_context(|| format!("read {}", listed.display()))?.path();
        // The kernel names the drives of this slot `mmcblk0`, `mmcblk0boot0`
        // and the like; the boot areas are not the card's files.
        let name = link.file_name().with_context(|| format!("{} has no name", link.display()))?.to_string_lossy().into_owned();
        if !name.starts_with("mmcblk") || name.ends_with("boot0") || name.ends_with("boot1") {
            continue;
        }
        let kind = fs::read_to_string(link.join(TYPE)).unwrap_or_default();
        if kind.trim() != "SD" {
            continue;
        }
        let Some(disk) = usb::drive_at(&link)? else { continue };
        found.push(disk.drive);
    }
    found.sort_by(|a, b| a.disk.cmp(&b.disk));
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    /// A disk at `path` under `root`'s devices of the kind `kind`, with
    /// `sectors` and these partitions, linked into `root`'s block folder as
    /// the kernel links its disks.
    fn disk(root: &Path, path: &str, kind: &str, sectors: u64, parts: &[(&str, u64)]) {
        let dir: PathBuf = root.join("devices").join(path);
        fs::create_dir_all(dir.join("queue")).unwrap();
        fs::write(dir.join("size"), format!("{sectors}\n")).unwrap();
        fs::create_dir_all(dir.join("device")).unwrap();
        if !kind.is_empty() {
            fs::write(dir.join("device/type"), format!("{kind}\n")).unwrap();
        }
        for (k, (part, sectors)) in parts.iter().enumerate() {
            fs::create_dir_all(dir.join(part)).unwrap();
            fs::write(dir.join(part).join("partition"), format!("{}\n", k + 1)).unwrap();
            fs::write(dir.join(part).join("size"), format!("{sectors}\n")).unwrap();
        }
        let name = dir.file_name().unwrap().to_owned();
        fs::create_dir_all(root.join("block")).unwrap();
        symlink(&dir, root.join("block").join(name)).unwrap();
    }

    #[test]
    fn only_the_slot_that_reports_a_card_is_the_card() {
        let root = std::env::temp_dir().join(format!("skyward-card-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        // The phone's own storage, on its UFS controller, reports another kind.
        disk(&root, "platform/soc/11270000.ufshci/host0/target0:0:0/0:0:0:0/block/sda", "0", 61_440_000, &[("sda1", 8)]);
        // The slot, with a card of one partition in it, and its boot areas.
        disk(&root, "platform/soc/11230000.mmc/mmc_host/mmc0/mmc0:0001/block/mmcblk0", "SD", 60_000_000, &[("mmcblk0p1", 59_000_000)]);
        disk(&root, "platform/soc/11230000.mmc/mmc_host/mmc0/mmc0:0001/block/mmcblk0boot0", "SD", 4_096, &[]);
        let found = cards_in(&root.join("block")).unwrap();
        assert_eq!(found, [Drive { disk: "mmcblk0".into(), parts: vec![("mmcblk0p1".into(), 59_000_000 * 512)] }], "the phone's own storage and the boot areas are left out");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_empty_slot_holds_no_card() {
        let root = std::env::temp_dir().join(format!("skyward-card-empty-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        disk(&root, "platform/soc/11230000.mmc/mmc_host/mmc0/block/mmcblk0", "SD", 0, &[]);
        assert!(cards_in(&root.join("block")).unwrap().is_empty(), "a slot with nothing in it is a disk of no size");
        fs::remove_dir_all(&root).unwrap();
    }
}
