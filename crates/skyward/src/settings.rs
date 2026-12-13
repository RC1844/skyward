//! Where the settings the pages keep between starts live: a file of the
//! recovery's own on /metadata, which every phone here has, which needs no
//! screen lock to open, and which is there before the data partition opens,
//! in fastboot too. Skyward keeps /metadata read-only; it is writable only
//! while the file is written.

use anyhow::{Context, Result};
use skyward_block::mount;
use skyward_ui::settings::{Kept, Settings};
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::Path;

const METADATA: &str = "/metadata";
const FOLDER: &str = "/metadata/skyward";
const FILE: &str = "/metadata/skyward/settings.json";
/// What a write goes into first, to be moved over the file whole.
const WRITING: &str = "/metadata/skyward/settings.json.new";
/// How much of a partition is read to tell whether it holds nothing.
const BLANK_READ: usize = 1024 * 1024;

/// What the file holds. The recovery starts as well where it cannot be
/// read, as with /metadata damaged, so why goes to the kernel log.
pub fn read() -> Result<Kept> {
    match with_metadata(read_file) {
        Ok(kept) => Ok(kept),
        Err(e) => {
            skyward_sys::kmsg(&format!("the settings were not read: {e:#}"))?;
            Ok(Kept::Unreadable)
        }
    }
}

fn read_file() -> Result<Kept> {
    match fs::read_to_string(FILE) {
        Ok(text) => match Settings::read(&text) {
            Ok(settings) => Ok(Kept::Settings(Box::new(settings))),
            Err(e) => {
                skyward_sys::kmsg(&format!("{FILE} does not read as settings, and is written afresh: {e:#}"))?;
                Ok(Kept::Nothing)
            }
        },
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Kept::Nothing),
        Err(e) => Err(e).with_context(|| format!("read {FILE}")),
    }
}

/// Write `settings` whole: into a file beside theirs, flushed, then moved
/// over it, with /metadata writable only meanwhile.
pub fn write(settings: &Settings) -> Result<()> {
    with_metadata(|| {
        skyward_vab::metadata_writable(true)?;
        let wrote = write_file(settings);
        let back = skyward_vab::metadata_writable(false);
        wrote?;
        back
    })
}

fn write_file(settings: &Settings) -> Result<()> {
    fs::create_dir_all(FOLDER).with_context(|| format!("make {FOLDER}"))?;
    let mut file = File::create(WRITING).with_context(|| format!("make {WRITING}"))?;
    file.write_all(settings.text().as_bytes()).with_context(|| format!("write {WRITING}"))?;
    file.sync_all().with_context(|| format!("write {WRITING}"))?;
    fs::rename(WRITING, FILE).with_context(|| format!("move {WRITING} over {FILE}"))?;
    File::open(FOLDER).and_then(|folder| folder.sync_all()).with_context(|| format!("write {FOLDER}"))
}

/// Do `work` on /metadata, mounted read-only for the moment where it is not
/// mounted, as in fastboot, and taken away again after.
fn with_metadata<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    let at = Path::new(METADATA);
    let mut mounted = false;
    if !mount::is_mount_point(at)? {
        let device = Path::new(skyward_block::BY_NAME).join("metadata");
        // A phone without a metadata partition keeps no settings: the pages
        // start as they do on a phone that has never kept any.
        if !device.exists() {
            return work();
        }
        // The recovery's own filesystem carries no such folder: it is made
        // for the partition to be mounted on.
        fs::create_dir_all(at).with_context(|| format!("make {}", at.display()))?;
        if mount::mount_ro(&device, at).is_err() {
            // The partition is there and holds nothing: a phone whose system
            // never took a snapshot on it leaves it blank. It is made into a
            // filesystem of the settings' own, and the settings keep.
            if let Err(e) = ready_metadata(&device, at) {
                let _ = skyward_sys::kmsg(&format!("the settings cannot be kept: {e:#}"));
                return work();
            }
        }
        mounted = true;
    }
    let done = work();
    if mounted {
        mount::umount(at)?;
    }
    done
}

/// Make a filesystem on a metadata partition that holds nothing, and mount
/// it. One that holds anything at all is left as it is: nothing here writes
/// over a phone's own metadata.
fn ready_metadata(device: &Path, at: &Path) -> Result<()> {
    if !blank(device)? {
        anyhow::bail!("{} holds something this side does not mount, and is left as it is", device.display());
    }
    fs::create_dir_all(at).with_context(|| format!("make {}", at.display()))?;
    skyward_block::erase::make(device, "ext4", &[], false).with_context(|| format!("make a filesystem on {}", device.display()))?;
    mount::mount_ro(device, at).with_context(|| format!("mount {} on {METADATA}", device.display()))?;
    skyward_sys::kmsg(&format!("{METADATA} held nothing, and was made ext4 so that the settings keep between starts"))?;
    Ok(())
}

/// Whether the partition holds nothing: the start of it, where every
/// filesystem a phone uses keeps its own descriptions, is all zeros, as a
/// partition is after it was discarded.
fn blank(device: &Path) -> Result<bool> {
    use std::io::Read;
    let mut file = File::open(device).with_context(|| format!("open {}", device.display()))?;
    let mut start = vec![0u8; BLANK_READ];
    let read = file.read(&mut start).with_context(|| format!("read {}", device.display()))?;
    Ok(read >= 4096 && start[..read].iter().all(|byte| *byte == 0))
}
