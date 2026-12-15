//! Opening the data partition and its users' own files on a thread of its
//! own, so the screen keeps up: the keys come from the secure world, and
//! what a user enters at their screen lock is checked slowly on purpose.

use anyhow::Result;
use skyward_binder::driver::Binder;
use skyward_crypto::data::{self, Closed, Opening};
use skyward_crypto::Service;
use skyward_sys::worker::Worker;
use std::os::fd::RawFd;

pub enum Job {
    /// Open the partition as far as it opens with nothing a user knows.
    Open,
    /// Open the own files of `user` with what they entered at their screen
    /// lock; `closed` are the users whose own files are still closed.
    Unlock { closed: Vec<Closed>, user: u32, credential: Vec<u8> },
}

/// How a job ended: what it opened, or why it did not.
pub enum Ended {
    Opened(Result<Opening, String>),
    Unlocked(Result<Vec<Closed>, String>),
}

/// A job done on a thread of its own, which the screen lets go once the
/// job has ended.
pub struct Decryptor {
    /// Tells how the job ended, once.
    worker: Worker<Ended>,
}

impl Decryptor {
    pub fn start(job: Job) -> Result<Decryptor> {
        let worker = Worker::start("decrypt", move |tell| {
            tell.tell(match job {
                Job::Open => Ended::Opened(with_data_keys(data::open_without_credential)),
                Job::Unlock { closed, user, credential } => Ended::Unlocked((|| {
                    // The opening ran on its own thread and put the keys for
                    // the partition into that thread's keyring. This work
                    // runs on another thread, whose keyring holds none, so
                    // the files whose names were plain over there still read
                    // as scrambled here. Let the keys in again here before
                    // looking for the user's key: the open is idempotent and
                    // skips the mount, which is already in place.
                    with_data_keys(data::open_without_credential)?;
                    with_key_service(|service| data::unlock(service, &closed, user, &credential))
                })()),
            });
        })?;
        Ok(Decryptor { worker })
    }

    /// Readable once the job has ended.
    pub fn fd(&self) -> RawFd {
        self.worker.fd()
    }

    /// How the job ended, once it has.
    pub fn ended(&self) -> Option<Ended> {
        self.worker.events().pop()
    }
}

/// Do `work` with the phone's key service, reached afresh for it, and say
/// why it failed in words for the page.
pub fn with_key_service<T>(work: impl FnOnce(&Service) -> Result<T>) -> Result<T, String> {
    let done = (|| {
        let binder = Binder::open()?;
        // The older key service answers over the driver the hardware services
        // talk over, the newer one over the other: whichever the phone serves.
        let hardware = Binder::hardware()?;
        let service = match Service::open(&binder) {
            Ok(service) => service,
            Err(newer) => Service::open_hardware(&hardware).map_err(|older| older.context(format!("the newer key service did not answer: {newer:#}")))?,
        };
        work(&service)
    })();
    done.map_err(|e| format!("{e:#}"))
}

/// Do `work` with what reaching the data partition takes: the phone's key
/// service, reached afresh for it, where the phone's own table has the
/// partition encrypted, and nothing where it has not, so that a partition
/// kept as the plain filesystem it is opens on a phone whose key service
/// does not start. Says why it failed in words for the page.
pub fn with_data_keys<T>(work: impl FnOnce(Option<&Service>) -> Result<T>) -> Result<T, String> {
    let done = (|| {
        if !data::keyed()? {
            return work(None);
        }
        let binder = Binder::open()?;
        // The older key service answers over the driver the hardware services
        // talk over, the newer one over the other: whichever the phone serves.
        let hardware = Binder::hardware()?;
        let service = match Service::open(&binder) {
            Ok(service) => service,
            Err(newer) => Service::open_hardware(&hardware).map_err(|older| older.context(format!("the newer key service did not answer: {newer:#}")))?,
        };
        work(Some(&service))
    })();
    done.map_err(|e| format!("{e:#}"))
}
