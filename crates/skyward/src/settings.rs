//! Where what the pages keep between starts lives: the settings, and the
//! WLAN networks joined with their passwords, each in a file of the
//! recovery's own on /metadata, which every phone here has, which needs no
//! screen lock to open, and which is there before the data partition opens,
//! in fastboot too. Skyward keeps /metadata read-only; it is writable only
//! while a file is written.
//!
//! A phone whose metadata partition holds no filesystem keeps the settings
//! where its own recovery keeps them instead, in a folder its configuration
//! names, on a partition the phone mounts and keeps itself — on this phone's
//! own builds, the persistent partition.

use anyhow::{Context, Result};
use skyward_block::mount;
use skyward_net::saved::SavedNetworks;
use skyward_ui::settings::{Kept, Settings};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

const METADATA: &str = "/metadata";
const FOLDER: &str = "/metadata/skyward";
const FILE: &str = "/metadata/skyward/settings.json";
const FILE_NAME: &str = "settings.json";
/// The networks joined. Their passwords are in it, so it is root's alone
/// to read and to write.
const NETWORKS: &str = "/metadata/skyward/networks.json";
const NETWORKS_NAME: &str = "networks.json";
const NETWORKS_MODE: u32 = 0o600;

/// What the settings file holds. The recovery starts as well where it
/// cannot be read, as with /metadata damaged, so why goes to the kernel
/// log. `place` names the folder on a phone that keeps its settings off
/// /metadata; without one, the recovery's own file is used as before.
pub fn read(place: Option<&Path>) -> Result<Kept> {
    match with_place(place, read_file) {
        Ok(kept) => Ok(kept),
        Err(e) => {
            skyward_sys::kmsg(&format!("the settings were not read: {e:#}"))?;
            Ok(Kept::Unreadable)
        }
    }
}

fn read_file(at: &Path) -> Result<Kept> {
    let file = at.join(FILE_NAME);
    match fs::read_to_string(&file) {
        Ok(text) => match Settings::read(&text) {
            Ok(settings) => Ok(Kept::Held(Box::new(settings))),
            Err(e) => {
                skyward_sys::kmsg(&format!("{} does not read as settings, and is written afresh: {e:#}", file.display()))?;
                Ok(Kept::Nothing)
            }
        },
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Kept::Nothing),
        Err(e) => Err(e).with_context(|| format!("read {}", file.display())),
    }
}

/// What the file of networks holds, read as the settings are: where the
/// configuration keeps the settings, the networks are kept beside them.
pub fn read_networks(place: Option<&Path>) -> Result<Kept<SavedNetworks>> {
    match with_place(place, read_networks_file) {
        Ok(kept) => Ok(kept),
        Err(e) => {
            skyward_sys::kmsg(&format!("the networks kept were not read: {e:#}"))?;
            Ok(Kept::Unreadable)
        }
    }
}

fn read_networks_file(at: &Path) -> Result<Kept<SavedNetworks>> {
    let file = at.join(NETWORKS_NAME);
    match fs::read_to_string(&file) {
        Ok(text) => match SavedNetworks::read(&text) {
            Ok(networks) => Ok(Kept::Held(Box::new(networks))),
            Err(e) => {
                skyward_sys::kmsg(&format!("{} does not read as networks, and is written afresh: {e:#}", file.display()))?;
                Ok(Kept::Nothing)
            }
        },
        // A file is written even with no network to keep, so that one
        // missing later tells of a /metadata made afresh.
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Kept::Nothing),
        Err(e) => Err(e).with_context(|| format!("read {}", file.display())),
    }
}

/// Write `settings` whole: into a file beside theirs, flushed, then moved
/// over it, with the folder it lives in writable only meanwhile.
pub fn write(place: Option<&Path>, settings: &Settings) -> Result<()> {
    match place {
        Some(folder) => with_place(Some(folder), |at| write_settings(at, settings)),
        None => write_whole(Path::new(FILE), &settings.text(), None),
    }
}

/// Write `networks` whole, as the settings are written, into a file no one
/// but root reads: beside the settings where the configuration keeps those,
/// else on /metadata as before.
pub fn write_networks(place: Option<&Path>, networks: &SavedNetworks) -> Result<()> {
    match place {
        Some(folder) => with_place(Some(folder), |at| write_file(&at.join(NETWORKS_NAME), &networks.text(), Some(NETWORKS_MODE))),
        None => write_whole(Path::new(NETWORKS), &networks.text(), Some(NETWORKS_MODE)),
    }
}

fn write_whole(file: &Path, text: &str, mode: Option<u32>) -> Result<()> {
    with_metadata(|_| {
        skyward_vab::metadata_writable(true)?;
        let wrote = write_file(file, text, mode);
        let back = skyward_vab::metadata_writable(false);
        wrote?;
        back
    })
}

/// Write `text` into a file beside `file`, then move it over `file`. With a
/// `mode`, the file is made anew with it, so that what an earlier write
/// left behind lends it no other.
fn write_file(file: &Path, text: &str, mode: Option<u32>) -> Result<()> {
    let writing = file.with_extension("json.new");
    let folder = file.parent().with_context(|| format!("{} has no folder", file.display()))?;
    fs::create_dir_all(folder).with_context(|| format!("make {}", folder.display()))?;
    let mut made = match mode {
        None => File::create(&writing).with_context(|| format!("make {}", writing.display()))?,
        Some(mode) => {
            match fs::remove_file(&writing) {
                Err(e) if e.kind() != ErrorKind::NotFound => return Err(e).with_context(|| format!("take away {}", writing.display())),
                _ => {}
            }
            OpenOptions::new().write(true).create_new(true).mode(mode).open(&writing).with_context(|| format!("make {}", writing.display()))?
        }
    };
    made.write_all(text.as_bytes()).with_context(|| format!("write {}", writing.display()))?;
    made.sync_all().with_context(|| format!("write {}", writing.display()))?;
    fs::rename(&writing, file).with_context(|| format!("move {} over {}", writing.display(), file.display()))?;
    File::open(folder).and_then(|folder| folder.sync_all()).with_context(|| format!("write {}", folder.display()))
}

/// Write the settings to `at`, the folder that keeps them: beside the file
/// and moved over it, as /metadata's own is.
fn write_settings(at: &Path, settings: &Settings) -> Result<()> {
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
    let partition = partition_of(folder);
    if !open && let Some(partition) = &partition {
        mount::remount_writable(partition, true).with_context(|| format!("make {} writable", partition.display()))?;
    }
    let done = fs::create_dir_all(folder).with_context(|| format!("make {}", folder.display())).and_then(|()| work(folder));
    if !open && let Some(partition) = &partition {
        let _ = mount::remount_writable(partition, false);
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
/// mounted, as in fastboot, and taken away again after. `work` is given the
/// folder the recovery's files live in.
fn with_metadata<T>(work: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    let at = Path::new(FOLDER);
    if mount::is_mount_point(Path::new(METADATA))? {
        return work(at);
    }
    let device = Path::new(skyward_block::BY_NAME).join("metadata");
    if !device.exists() || mount::mount_ro(&device, Path::new(METADATA)).is_err() {
        return work(at);
    }
    let done = work(at);
    mount::umount(Path::new(METADATA))?;
    done
}
