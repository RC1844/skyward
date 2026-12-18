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

/// The keys the service keeps for a user itself, which that user's other
/// keys are kept behind. Each is recorded under the user's number.
const OF_A_USER: i64 = 1;

/// The keys a program asked the service to keep, and the two ways such a
/// key is told whose it is: by the number the program runs under, or by a
/// number the system's rules give a service.
const OF_A_PROGRAM: i64 = 0;
const BY_NUMBER: i64 = 0;
const BY_RULE: i64 = 2;

/// The number the rules give the lock settings, which keep under it the
/// keys the users' secrets are kept behind.
const LOCK_SETTINGS: i64 = 103;

/// How many numbers each user's programs run under, and which of them the
/// system itself runs under. Systems older than the rules' numbers kept
/// the lock settings' keys under it, named as below.
const NUMBERS_PER_USER: i64 = 100_000;
const SYSTEM: i64 = 1000;
const PROTECTOR_KEYS: &str = "synthetic_password_*";

/// What marks a key's handle as left behind by a key that is gone. The
/// service hands each one so marked back to the secure world to forget,
/// once the system has started.
const LEFT_BEHIND: i64 = 2;

/// Forget every key the service keeps but those `kept`'s screen lock is
/// kept behind: the keys the service keeps for that user, and the lock
/// settings' own. An app the system installs later then finds no key of
/// the app that ran under its number before, and a user it makes later
/// none of the user's before. Services older than the mark for handles
/// left behind find them by their keys being gone.
pub fn forget_all_but_lock(database: &Path, kept: u32) -> Result<()> {
    let mut db = rusqlite::Connection::open_with_flags(database, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
        .with_context(|| format!("open {}", database.display()))?;
    let gone = "SELECT id FROM keyentry WHERE (
            (key_type = :of_a_user AND namespace = :user)
            OR (key_type = :of_a_program AND domain = :by_rule AND namespace = :lock_settings)
            OR (key_type = :of_a_program AND domain = :by_number AND namespace = :system AND CAST(alias AS TEXT) GLOB :protector_keys)
        ) IS NOT TRUE";
    let user = i64::from(kept);
    let system = user * NUMBERS_PER_USER + SYSTEM;
    let which = rusqlite::named_params! {
        ":of_a_user": OF_A_USER,
        ":user": user,
        ":of_a_program": OF_A_PROGRAM,
        ":by_rule": BY_RULE,
        ":lock_settings": LOCK_SETTINGS,
        ":by_number": BY_NUMBER,
        ":system": system,
        ":protector_keys": PROTECTOR_KEYS,
    };
    let failed = || format!("forget the keys in {}", database.display());
    let marks: bool = db
        .query_row("SELECT COUNT(*) FROM pragma_table_info('blobentry') WHERE name = 'state'", (), |row| row.get(0))
        .with_context(failed)?;
    let tx = db.transaction().with_context(failed)?;
    tx.execute(&format!("DELETE FROM keymetadata WHERE keyentryid IN ({gone})"), which).with_context(failed)?;
    tx.execute(&format!("DELETE FROM keyparameter WHERE keyentryid IN ({gone})"), which).with_context(failed)?;
    tx.execute("DELETE FROM \"grant\"", ()).with_context(failed)?;
    if marks {
        let mut marked = tx.prepare(&format!("UPDATE blobentry SET state = :left_behind WHERE keyentryid IN ({gone})")).with_context(failed)?;
        let mut which = which.to_vec();
        which.push((":left_behind", &LEFT_BEHIND));
        marked.execute(which.as_slice()).with_context(failed)?;
    }
    tx.execute(&format!("DELETE FROM keyentry WHERE id IN ({gone})"), which).with_context(failed)?;
    tx.commit().with_context(failed)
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

    /// The tables the key service makes, as its second layout has them, or
    /// its first, which has no mark for handles left behind.
    fn scratch(test: &str, marks: bool) -> (std::path::PathBuf, rusqlite::Connection) {
        let at = std::env::temp_dir().join(format!("skyward-keystore2-{test}-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&at);
        let db = rusqlite::Connection::open(&at).unwrap();
        let state = if marks { ", state INTEGER DEFAULT 0" } else { "" };
        db.execute_batch(&format!(
            "CREATE TABLE keyentry (id INTEGER UNIQUE, key_type INTEGER, domain INTEGER, namespace INTEGER, alias BLOB, state INTEGER, km_uuid BLOB);
             CREATE TABLE blobentry (id INTEGER PRIMARY KEY, subcomponent_type INTEGER, keyentryid INTEGER, blob BLOB{state});
             CREATE TABLE blobmetadata (id INTEGER PRIMARY KEY, blobentryid INTEGER, tag INTEGER, data ANY, UNIQUE (blobentryid, tag));
             CREATE TABLE keyparameter (keyentryid INTEGER, tag INTEGER, data ANY, security_level INTEGER);
             CREATE TABLE keymetadata (keyentryid INTEGER, tag INTEGER, data ANY, UNIQUE (keyentryid, tag));
             CREATE TABLE grant (id INTEGER UNIQUE, grantee INTEGER, keyentryid INTEGER, access_vector INTEGER);"
        ))
        .unwrap();
        (at, db)
    }

    /// A key as the service records one: the key, its handle and a
    /// certificate, what it may be used for, and when it was made.
    fn key(db: &rusqlite::Connection, id: i64, key_type: i64, domain: i64, namespace: i64, alias: Option<&str>) {
        db.execute("INSERT INTO keyentry VALUES (?1, ?2, ?3, ?4, ?5, 1, x'00')", (id, key_type, domain, namespace, alias)).unwrap();
        db.execute("INSERT INTO blobentry (subcomponent_type, keyentryid, blob) VALUES (0, ?1, ?2)", (id, format!("handle {id}").into_bytes())).unwrap();
        db.execute("INSERT INTO blobentry (subcomponent_type, keyentryid, blob) VALUES (1, ?1, x'30')", (id,)).unwrap();
        db.execute("INSERT INTO keyparameter VALUES (?1, 1, 32, 1)", (id,)).unwrap();
        db.execute("INSERT INTO keymetadata VALUES (?1, 0, 1797046785)", (id,)).unwrap();
    }

    /// A phone's keys: the owner's and a second user's own, the lock
    /// settings', the system's, and apps' under both users.
    fn phone(db: &rusqlite::Connection) {
        key(db, 1, OF_A_USER, BY_NUMBER, 0, Some("USER_SUPER_KEY"));
        key(db, 2, OF_A_USER, BY_NUMBER, 999, Some("USER_SUPER_KEY"));
        key(db, 3, OF_A_PROGRAM, BY_RULE, 103, Some("synthetic_password_08a692c0f39d97c6"));
        key(db, 4, OF_A_PROGRAM, BY_RULE, 102, Some("MacRandSecret"));
        key(db, 5, OF_A_PROGRAM, BY_NUMBER, 1000, Some("synthetic_password_ef11d3d0ad152b73"));
        key(db, 6, OF_A_PROGRAM, BY_NUMBER, 1000, Some("identity-cert-keypair"));
        key(db, 7, OF_A_PROGRAM, BY_NUMBER, 10135, Some("synthetic_password_mine"));
        key(db, 8, OF_A_PROGRAM, BY_NUMBER, 10135, Some("notes"));
        key(db, 9, OF_A_PROGRAM, BY_NUMBER, 99_901_000, Some("synthetic_password_ef11d3d0ad152b73"));
        key(db, 10, OF_A_PROGRAM, BY_NUMBER, 99_910_135, Some("notes"));
        key(db, 11, OF_A_PROGRAM, BY_NUMBER, 10200, None);
        db.execute("INSERT INTO grant VALUES (1, 10135, 6, 2)", ()).unwrap();
        db.execute("INSERT INTO blobentry (subcomponent_type, keyentryid, blob) VALUES (0, 77, x'01')", ()).unwrap();
    }

    fn numbers(db: &rusqlite::Connection, asked: &str) -> Vec<i64> {
        db.prepare(asked).unwrap().query_map((), |row| row.get(0)).unwrap().map(Result::unwrap).collect()
    }

    #[test]
    fn all_keys_go_but_those_the_owners_lock_is_kept_behind() {
        let (at, db) = scratch("forget", true);
        phone(&db);
        drop(db);
        forget_all_but_lock(&at, 0).unwrap();
        let db = rusqlite::Connection::open(&at).unwrap();
        assert_eq!(numbers(&db, "SELECT id FROM keyentry ORDER BY id"), [1, 3, 5], "the owner's own, the lock settings', and theirs as older systems kept them");
        assert_eq!(numbers(&db, "SELECT DISTINCT keyentryid FROM keyparameter ORDER BY 1"), [1, 3, 5]);
        assert_eq!(numbers(&db, "SELECT DISTINCT keyentryid FROM keymetadata ORDER BY 1"), [1, 3, 5]);
        assert!(numbers(&db, "SELECT id FROM grant").is_empty(), "no app is left to be let use a key");
        assert_eq!(numbers(&db, "SELECT DISTINCT keyentryid FROM blobentry WHERE state = 0 ORDER BY 1"), [1, 3, 5, 77], "a handle no key of this reset left behind is as it was");
        assert_eq!(
            numbers(&db, "SELECT DISTINCT keyentryid FROM blobentry WHERE state = 2 ORDER BY 1"),
            [2, 4, 6, 7, 8, 9, 10, 11],
            "the handles stay for the service to hand back"
        );
        assert_eq!(key_blob(&at, "synthetic_password_08a692c0f39d97c6").unwrap(), b"handle 3");
        std::fs::remove_file(&at).unwrap();
    }

    #[test]
    fn a_service_older_than_the_mark_loses_the_same_keys() {
        let (at, db) = scratch("older", false);
        phone(&db);
        drop(db);
        forget_all_but_lock(&at, 0).unwrap();
        let db = rusqlite::Connection::open(&at).unwrap();
        assert_eq!(numbers(&db, "SELECT id FROM keyentry ORDER BY id"), [1, 3, 5]);
        assert_eq!(numbers(&db, "SELECT COUNT(*) FROM blobentry"), [23], "every handle stays, those of the keys gone to be found by that");
        std::fs::remove_file(&at).unwrap();
    }

    #[test]
    fn a_database_that_is_not_there_is_not_made() {
        assert!(forget_all_but_lock(Path::new("/nowhere/persistent.sqlite"), 0).is_err());
        assert!(!Path::new("/nowhere/persistent.sqlite").exists());
    }

    /// A folder of its own for a test, empty, under the temp directory, for
    /// the older key service's keys, which live in files rather than a
    /// database.
    fn older_scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("skyward-keystore-older-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_key_the_older_service_kept_is_read_after_its_header() {
        let dir = older_scratch("read");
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
        let dir = older_scratch("short");
        let mut file = vec![0u8; HEADER];
        file[HEADER - 4..HEADER].copy_from_slice(&400u32.to_be_bytes());
        file.extend_from_slice(&[1u8; 343]);
        std::fs::write(dir.join("1000_USRPKEY_x"), &file).unwrap();
        assert!(older_key_in(&dir, "x").is_err());
    }
}
