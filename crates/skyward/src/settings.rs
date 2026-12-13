//! Where the settings the pages keep between starts live.
//!
//! A file of the recovery's own on /metadata, which needs no screen lock to
//! open, and which is there before the data partition opens, in fastboot
//! too: Skyward keeps /metadata read-only, and writable only while the file
//! is written.
//!
//! A phone whose metadata partition holds no filesystem keeps the file
//! where its own recovery keeps its settings instead, in a folder its
//! configuration names, on a partition the phone mounts and keeps itself —
//! on this phone's own builds, the persistent partition.

use anyhow::{Context, Result};
use skyward_block::mount;
use skyward_ui::settings::{Kept, Settings};
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

const METADATA: &str = "/metadata";
const FOLDER: &str = "/metadata/skyward";
const FILE_NAME: &str = "settings.json";

/// What the file holds. The recovery starts as well where it cannot be
/// read, as with /metadata damaged, so why goes to the kernel log.
pub fn read(place: Option<&Path>) -> Result<Kept> {
    match with_place(place, read_file) {
        Ok(kept) => Ok(kept),
        Err(e) => {
            skyward_sys::kmsg(&format!("the settings were not read: {e:#}"))?;
            Ok(Kept::Unreadable)
        }
    }
}

/// Write `settings` whole: into a file beside theirs, flushed, then moved
/// over it, with the folder writable only meanwhile.
pub fn write(place: Option<&Path>, settings: &Settings) -> Result<()> {
    with_place(place, |at| write_file(at, settings))
}

fn read_file(at: &Path) -> Result<Kept> {
    let file = at.join(FILE_NAME);
    match fs::read_to_string(&file) {
        Ok(text) => match Settings::read(&text) {
            Ok(settings) => Ok(Kept::Settings(Box::new(settings))),
            Err(e) => {
                skyward_sys::kmsg(&format!("{} does not read as settings, and is written afresh: {e:#}", file.display()))?;
                Ok(Kept::Nothing)
            }
        },
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Kept::Nothing),
        Err(e) => Err(e).with_context(|| format!("read {}", file.display())),
    }
}

fn write_file(at: &Path, settings: &Settings) -> Result<()> {
    let writing = at.join(format!("{FILE_NAME}.new"));
    let file = at.join(FILE_NAME);
    let mut opened = File::create(&writing).with_context(|| format!("make {}", writing.display()))?;
    opened.write_all(settings.text().as_bytes()).with_context(|| format!("write {}", writing.display()))?;
    opened.sync_all().with_context(|| format!("write {}", writing.display()))?;
    fs::rename(&writing, &file).with_context(|| format!("move {} over {}", writing.display(), file.display()))?;
    File::open(at).and_then(|folder| folder.sync_all()).with_context(|| format!("write {}", at.display()))
}

/// Do `work` where the settings are kept. `place` names the folder on a
/// phone whose metadata partition holds no filesystem; without one, the
/// recovery's own file on /metadata is used as before.
fn with_place<T>(place: Option<&Path>, work: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    match place {
        Some(folder) => write_where(folder, work),
        None => with_metadata(work),
    }
}

/// Do `work` in `folder`, made writable for the moment where the pages have
/// its partition read-only, and given back after.
fn write_where<T>(folder: &Path, work: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    let open = writable(folder);
    if !open {
        if let Some(partition) = partition_of(folder) {
            mount::remount_writable(&partition, true).with_context(|| format!("make {} writable", partition.display()))?;
        }
    }
    let done = fs::create_dir_all(folder).with_context(|| format!("make {}", folder.display())).and_then(|()| work(folder));
    if !open {
        if let Some(partition) = partition_of(folder) {
            let _ = mount::remount_writable(&partition, false);
        }
    }
    done
}

/// Whether anything can be written in `folder`, as it is read-only while the
/// pages only read it, and made first where it is not there yet.
fn writable(folder: &Path) -> bool {
    let probe = folder.join(".skyward-writes");
    match File::create(&probe) {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(e) if e.kind() == ErrorKind::PermissionDenied || e.raw_os_error() == Some(libc::EROFS) => false,
        // A folder that is not there yet says nothing of its partition: it
        // is made by the work that follows, and the partition is asked of
        // its nearest parent instead.
        Err(_) => folder.ancestors().skip(1).any(writable),
    }
}

/// The partition `folder` is on, as the mount point the phone gives it.
fn partition_of(folder: &Path) -> Option<PathBuf> {
    let mounts = mount::mount_ids().ok()?;
    let points: Vec<PathBuf> = mounts.into_iter().map(|(_, at)| at).collect();
    folder.ancestors().find(|at| points.iter().any(|point| point == at)).map(Path::to_path_buf)
}

/// Do `work` on /metadata, mounted read-only for the moment where it is not
/// mounted, as in fastboot, and taken away again after.
fn with_metadata<T>(work: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    let at = Path::new(FOLDER);
    if mount::is_mount_point(Path::new(METADATA))? {
        return work(at);
    }
    let device = Path::new(skyward_block::BY_NAME).join("metadata");
    // A phone without a metadata partition keeps no settings: the pages
    // start as they do on a phone that has never kept any.
    if !device.exists() || mount::mount_ro(&device, Path::new(METADATA)).is_err() {
        return work(at);
    }
    let done = work(at);
    mount::umount(Path::new(METADATA))?;
    done
}
