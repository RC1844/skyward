//! The table a phone keeps of its own filesystems: where each one is, what
//! it holds, and how it is encrypted.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// The folders a phone keeps its own tables in: the vendor partition, which
/// its init mounts before any of the recovery's programs run, and odm where
/// it has one of its own.
pub const FOLDERS: [&str; 2] = ["/vendor/etc", "/odm/etc"];

/// The parameter of the kernel command line the phone's own init reads
/// `ro.hardware` off, which names the table it is built for: `fstab.mt6785`
/// on a MediaTek phone as `fstab.qcom` on a Qualcomm one.
const HARDWARE: &str = "androidboot.hardware=";

/// One filesystem the phone knows about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub device: String,
    pub mount_point: String,
    pub filesystem: String,
    /// How the phone mounts it: the kernel's flags and the filesystem's
    /// own options, as one list.
    pub options: Vec<String>,
    /// What the phone says about the filesystem beyond how to mount it,
    /// such as how it is encrypted.
    pub extras: Vec<String>,
}

impl Entry {
    /// The value of an extra written as `name=value`.
    pub fn extra(&self, name: &str) -> Option<&str> {
        let prefix = format!("{name}=");
        self.extras.iter().find_map(|e| e.strip_prefix(&prefix))
    }
}

/// Every filesystem a table names. A phone may name the same mount point
/// more than once, once per filesystem it might hold.
pub fn entries(text: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [device, mount_point, filesystem, options, extras] = fields[..] else { continue };
        out.push(Entry {
            device: device.to_string(),
            mount_point: mount_point.to_string(),
            filesystem: filesystem.to_string(),
            options: options.split(',').map(str::to_string).collect(),
            extras: extras.split(',').map(str::to_string).collect(),
        });
    }
    out
}

/// The hardware the recovery was booted for, as the phone's init reads it
/// off the kernel command line before it looks for the table of that name.
pub fn hardware() -> Option<String> {
    let cmdline = std::fs::read_to_string("/proc/cmdline").ok()?;
    cmdline.split_whitespace().find_map(|word| word.strip_prefix(HARDWARE)).map(str::to_string)
}

/// The tables under a folder, the one named for `hardware` first and the
/// rest after it, so that a phone's own table is read before the others it
/// may keep beside it.
pub fn tables(folder: &Path, hardware: Option<&str>) -> Vec<PathBuf> {
    let Ok(dir) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut names: Vec<String> = dir
        .filter_map(|entry| Some(entry.ok()?.file_name().to_string_lossy().into_owned()))
        .filter(|name| name.starts_with("fstab"))
        .collect();
    by_hardware(&mut names, hardware);
    names.into_iter().map(|name| folder.join(name)).collect()
}

/// The tables' names, the one of `hardware` first, the rest in order.
fn by_hardware(names: &mut [String], hardware: Option<&str>) {
    let own = hardware.map(|hardware| format!("fstab.{hardware}"));
    names.sort();
    names.sort_by_key(|name| own.as_deref() != Some(name.as_str()));
}

/// The recovery's own table, which the phone's stock recovery carries in
/// the ramdisk beside the recovery itself: it says where the phone's
/// partitions are mounted, and is read where the vendor partition cannot be
/// reached to read the phone's own table from it.
const RECOVERY: &str = "/system/etc/recovery.fstab";

/// Every entry of the phone's own tables, read from wherever they are.
fn table() -> Result<Vec<Entry>> {
    let hardware = hardware();
    let mut out = Vec::new();
    if let Ok(text) = std::fs::read_to_string(RECOVERY) {
        out.extend(entries(&text));
    }
    for folder in FOLDERS {
        for file in tables(Path::new(folder), hardware.as_deref()) {
            let text = match std::fs::read_to_string(&file) {
                Ok(text) => text,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e).with_context(|| format!("read {}", file.display())),
            };
            out.extend(entries(&text));
        }
    }
    Ok(out)
}

/// The partitions a phone without slots mounts as filesystems, in the order
/// its table names them: those that reach a device of its own, the ones a
/// volume manager takes excepted.
pub fn mountable() -> Result<Vec<Entry>> {
    let mut seen = std::collections::BTreeSet::new();
    Ok(table()?
        .into_iter()
        .filter(|e| !e.device.starts_with("/devices/") && e.mount_point.starts_with('/'))
        .filter(|e| e.filesystem != "emmc" && e.filesystem != "auto")
        .filter(|e| device(e).is_ok())
        .filter(|e| seen.insert(e.mount_point.clone()))
        .collect())
}

/// What the phone's own table says about `mount_point`.
pub fn read(mount_point: &str) -> Result<Vec<Entry>> {
    Ok(table()?.into_iter().filter(|e| e.mount_point == mount_point).collect())
}

/// What the phone's own table says about the partition `name`: the first
/// entry naming it, by whichever path the table reaches it.
pub fn partition(name: &str) -> Result<Option<Entry>> {
    Ok(table()?.into_iter().find(|e| names(e, name)))
}

/// Whether an entry is of the partition `name`.
fn names(entry: &Entry, name: &str) -> bool {
    Path::new(&entry.device).file_name().is_some_and(|n| n == name)
}

/// The partition an entry names, as it is reachable now: of the booted
/// slot, where the phone keeps one of it per slot. A phone's table points
/// at its storage controller by a path a recovery need not have.
pub fn device(entry: &Entry) -> Result<String> {
    let path = match entry.extras.iter().any(|e| e == "slotselect") {
        true => format!("{}{}", entry.device, crate::slot_suffix()?.with_context(|| format!("{} is of a slot, and the phone has none", entry.device))?),
        false => entry.device.clone(),
    };
    if Path::new(&path).exists() {
        return Ok(path);
    }
    let name = Path::new(&path).file_name().with_context(|| format!("{path} names no partition"))?;
    let by_name = Path::new(crate::BY_NAME).join(name);
    if by_name.exists() {
        return Ok(by_name.to_string_lossy().into_owned());
    }
    anyhow::bail!("neither {path} nor {} is here", by_name.display())
}

/// Where a partition is mounted: the mount point the phone's own table
/// gives it, unless the recovery itself stands there, as it does in
/// `/system`, whose ramdisk holds the recovery and the programs it runs;
/// such a partition is mounted beside it.
pub fn mount_point(entry: &Entry) -> PathBuf {
    const OURS: [&str; 2] = ["/", "/system"];
    let point = Path::new(&entry.mount_point);
    if !OURS.iter().any(|own| point == Path::new(own)) {
        return point.to_path_buf();
    }
    Path::new("/mnt").join(point.strip_prefix("/").unwrap_or(point))
}

/// Mount the partition `name` where and as the phone's own table mounts
/// it, and say where. Whatever shows there already, as what an earlier run
/// of the recovery service mounted does, is taken as it is.
pub fn mount(name: &str) -> Result<PathBuf> {
    let entry = partition(name)?.with_context(|| format!("the phone's own table does not mount {name}"))?;
    let at = mount_point(&entry);
    if crate::mount::is_mount_point(&at)? {
        return Ok(at);
    }
    std::fs::create_dir_all(&at).with_context(|| format!("make {}", at.display()))?;
    crate::mount::mount(Path::new(&device(&entry)?), &at, &entry.filesystem, &entry.options)?;
    Ok(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "\
# a comment
/dev/block/bootdevice/by-name/metadata /metadata f2fs noatime,nosuid wait,check,formattable
/dev/block/bootdevice/by-name/userdata /data f2fs noatime,discard latemount,wait,fileencryption=aes-256-xts:aes-256-cts:v2,keydirectory=/metadata/vold/metadata_encryption,metadata_encryption=aes-256-xts:wrappedkey_v0,quota
/dev/block/bootdevice/by-name/userdata /data mifs noatime,discard latemount,wait,keydirectory=/metadata/vold/metadata_encryption
";

    #[test]
    fn a_mount_point_can_be_named_once_per_filesystem_it_might_hold() {
        let data: Vec<Entry> = entries(TABLE).into_iter().filter(|e| e.mount_point == "/data").collect();
        assert_eq!(data.len(), 2);
        assert_eq!(data[0].filesystem, "f2fs");
        assert_eq!(data[1].filesystem, "mifs");
        assert_eq!(data[0].device, "/dev/block/bootdevice/by-name/userdata");
    }

    #[test]
    fn how_the_phone_mounts_a_filesystem_is_kept_apart_from_the_rest() {
        let data = &entries(TABLE)[1];
        assert_eq!(data.options, ["noatime", "discard"]);
        assert!(data.extras.iter().any(|e| e == "latemount") && !data.extras.iter().any(|e| e == "noatime"));
    }

    #[test]
    fn what_the_phone_says_about_encryption_is_read_off_the_entry() {
        let data = &entries(TABLE)[1];
        assert_eq!(data.extra("metadata_encryption"), Some("aes-256-xts:wrappedkey_v0"));
        assert_eq!(data.extra("keydirectory"), Some("/metadata/vold/metadata_encryption"));
        assert_eq!(data.extra("quota"), None, "a word on its own has no value");
        assert_eq!(data.extra("keydir"), None, "a shorter name is another extra");
    }

    #[test]
    fn an_entry_is_of_the_partition_its_path_ends_in() {
        let modem = &entries(
            "/dev/block/bootdevice/by-name/modem /vendor/firmware_mnt vfat ro,uid=1000,context=u:object_r:firmware_file:s0 wait,slotselect\n",
        )[0];
        assert!(names(modem, "modem"));
        assert!(!names(modem, "modemfirmware") && !names(modem, "mode"), "a name is matched whole");
        assert_eq!(modem.options[0], "ro");
        assert!(modem.extras.iter().any(|e| e == "slotselect"), "one of each slot");
    }

    #[test]
    fn comments_and_short_lines_are_passed_over() {
        assert!(entries("# nothing\n\n/dev/x /y f2fs rw\n").is_empty());
        assert_eq!(entries(TABLE).len(), 3);
    }

    #[test]
    fn the_table_named_for_the_hardware_is_read_first() {
        let mut names = vec!["fstab.emmc".to_string(), "fstab.mt6785".to_string(), "fstab.enableswap".to_string()];
        by_hardware(&mut names, Some("mt6785"));
        assert_eq!(names, ["fstab.mt6785", "fstab.emmc", "fstab.enableswap"], "the phone's own table first, the rest sorted");
        let mut names = vec!["fstab.emmc".to_string(), "fstab.mt6785".to_string()];
        by_hardware(&mut names, Some("qcom"));
        assert_eq!(names, ["fstab.emmc", "fstab.mt6785"], "a phone whose table is not there reads them all, in order");
        let mut names = vec!["fstab.mt6785".to_string()];
        by_hardware(&mut names, None);
        assert_eq!(names, ["fstab.mt6785"]);
    }


    #[test]
    fn a_partition_goes_where_the_table_puts_it_except_where_the_recovery_stands() {
        let table = entries(
            "/dev/block/bootdevice/by-name/vendor /vendor ext4 ro wait\n\
             /dev/block/bootdevice/by-name/system /system ext4 ro wait\n",
        );
        assert_eq!(mount_point(&table[0]), PathBuf::from("/vendor"));
        assert_eq!(mount_point(&table[1]), PathBuf::from("/mnt/system"), "the recovery runs from /system");
    }
}