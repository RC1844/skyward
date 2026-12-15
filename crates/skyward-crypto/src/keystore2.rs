//! Reading what the phone's key service was asked to keep. The service
//! holds each key under a name, and what it holds is the handle the secure
//! world knows the key by.

use anyhow::{Context, Result};
use std::path::Path;

/// Where the key service keeps what it was asked to keep.
pub const DATABASE: &str = "/data/misc/keystore/persistent.sqlite";

/// Where the older key service keeps its keys: a file for each key of each
/// account that made it, named `<uid>_USRPKEY_<alias>`.
const OLDER: &str = "/data/misc/keystore/user_0";

/// How long the header is that the older key service puts in front of the
/// part the secure world knows a key by, with that part's length as four
/// bytes in the network's order at its end.
const HEADER: usize = 40;

/// The kind of thing a row holds: the key itself rather than a certificate.
const KEY_BLOB: i64 = 0;

/// The handle the secure world knows the key named `alias` by. The
/// database is opened as it lies, without being written to or waiting on
/// anyone, since the phone it belongs to is not running.
///
/// A phone of Android 11 and older keeps its keys in files instead, one
/// file for each key of each account that made it; that is where a key is
/// looked for when the database of the newer service is not there.
pub fn key_blob(database: &Path, alias: &str) -> Result<Vec<u8>> {
    if !database.exists() {
        return older_key(alias)?.with_context(|| format!("{OLDER} holds no key named {alias}"));
    }
    let at = format!("file:{}?immutable=1", database.display());
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI;
    let db = rusqlite::Connection::open_with_flags(&at, flags).with_context(|| format!("open {}", database.display()))?;
    let mut query = db
        .prepare(
            "SELECT b.blob FROM blobentry b JOIN keyentry k ON b.keyentryid = k.id
             WHERE k.alias = ?1 AND b.subcomponent_type = ?2 ORDER BY b.id DESC LIMIT 1",
        )
        .context("ask the key service's store for a key")?;
    let mut rows = query.query((alias, KEY_BLOB)).context("ask the key service's store for a key")?;
    let row = rows
        .next()
        .with_context(|| format!("read what {} says about {alias}", database.display()))?
        .with_context(|| format!("{} holds no key named {alias}", database.display()))?;
    row.get(0).with_context(|| format!("read the key named {alias}"))
}

/// The key the older key service keeps in a file for `alias`, under the
/// account that made it: the file is one of those the folder holds, and
/// the part the secure world knows the key by follows the header.
fn older_key(alias: &str) -> Result<Option<Vec<u8>>> {
    older_key_in(Path::new(OLDER), alias)
}

/// The same, in a folder given: the one the older key service uses, or one
/// a test makes.
fn older_key_in(dir: &Path, alias: &str) -> Result<Option<Vec<u8>>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        // A phone that keeps its keys in the newer store has no such folder.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("read {}", dir.display())),
    };
    let wanted = format!("_USRPKEY_{alias}");
    for entry in entries {
        let entry = entry.with_context(|| format!("read {}", dir.display()))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !name.ends_with(&wanted) {
            continue;
        }
        // The part before the kind of thing is the account's number.
        let uid = &name[..name.len() - wanted.len()];
        if uid.is_empty() || !uid.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let path = entry.path();
        let raw = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        if raw.len() < HEADER {
            anyhow::bail!("{} is {} bytes, too short to hold a key", path.display(), raw.len());
        }
        let len = u32::from_be_bytes(raw[HEADER - 4..HEADER].try_into().expect("four bytes")) as usize;
        let body = &raw[HEADER..];
        if len != body.len() {
            anyhow::bail!("{} says its key is {len} bytes and holds {}", path.display(), body.len());
        }
        return Ok(Some(body.to_vec()));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("skyward-keystore-older-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_key_the_older_service_kept_is_read_after_its_header() {
        let dir = scratch("read");
        let body = [0x55u8; 343];
        let mut file = vec![0u8; HEADER];
        file[0] = 3;
        file[1] = 4;
        file[HEADER - 4..HEADER].copy_from_slice(&(body.len() as u32).to_be_bytes());
        file.extend_from_slice(&body);
        std::fs::write(dir.join("1000_USRPKEY_synthetic_password_1"), &file).unwrap();
        std::fs::write(dir.join("1000_USRCERT_synthetic_password_1"), [8u8; 64]).unwrap();
        assert_eq!(older_key_in(&dir, "synthetic_password_1").unwrap().unwrap(), body);
        assert!(older_key_in(&dir, "synthetic_password_2").unwrap().is_none(), "another name is another key");
    }

    #[test]
    fn a_key_that_does_not_fill_its_stated_length_is_refused() {
        let dir = scratch("short");
        let mut file = vec![0u8; HEADER];
        file[HEADER - 4..HEADER].copy_from_slice(&400u32.to_be_bytes());
        file.extend_from_slice(&[1u8; 343]);
        std::fs::write(dir.join("1000_USRPKEY_x"), &file).unwrap();
        assert!(older_key_in(&dir, "x").is_err());
    }
}
