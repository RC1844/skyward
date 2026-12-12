//! The kernel's own MTP function. The vendor's kernel carries a gadget that
//! moves an object's data itself, to and from a file the recovery names: only
//! the commands and the answers go through this side, read from and written
//! to the function's node, and the file's data is an ioctl on it.

use crate::codes::container;
use crate::dataset::{self, Header};
use crate::usb::{Halt, Next};
use anyhow::{Context, Result};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::sync::Once;
use std::sync::atomic::{AtomicU64, Ordering};

/// Where the kernel makes the function's node once init has created it.
pub const NODE: &str = "/dev/mtp_usb";

/// The most a command container holds: twelve bytes of header and five
/// parameters.
const COMMAND_MAX: usize = dataset::HEADER + 5 * 4;

/// The most a dataset container holds, as the responder takes them.
const DATASET_MAX: usize = 512 * 1024;

/// How long the data a command names is waited for before it is taken as
/// none.
const DATA_WAIT: i32 = 2000;


/// The thread serving the function, which a signal wakes out of the read it
/// waits in: the kernel's read has no timeout of its own, and ignores being
/// told not to block.
static SERVING: AtomicU64 = AtomicU64::new(0);

/// Set once the signal that wakes the thread is the one the recovery handles.
static HANDLED: Once = Once::new();

/// Handle the signal that wakes the serving thread, with none of the flags
/// that would have the read it interrupts started again.
fn install() -> Result<()> {
    let mut failed = None;
    HANDLED.call_once(|| {
        extern "C" fn nothing(_: libc::c_int) {}
        // Safety: the handler does nothing, and the action is one the
        // kernel fills in as the call asks.
        let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
        let handler: extern "C" fn(libc::c_int) = nothing;
        action.sa_sigaction = handler as usize;
        action.sa_flags = 0;
        unsafe { libc::sigemptyset(&mut action.sa_mask) };
        if unsafe { libc::sigaction(libc::SIGUSR1, &action, std::ptr::null_mut()) } < 0 {
            failed = Some(io::Error::last_os_error());
        }
    });
    match failed {
        Some(e) => Err(e).context("handle the signal that wakes the MTP thread"),
        None => Ok(()),
    }
}
// The ioctls the kernel's function takes, from linux/usb/f_mtp.h: a
// `mtp_file_range` by its address, and a `mtp_event`.
const SEND_FILE_WITH_HEADER: libc::c_ulong = 0x4020_4D00;
const RECEIVE_FILE: libc::c_ulong = 0x4020_4D02;
const SEND_EVENT: libc::c_ulong = 0x4010_4D03;

/// `struct mtp_file_range`: the file, where in it the data starts, how much
/// of it there is, and the command and transaction the header sent before it
/// names.
#[repr(C)]
#[derive(Default)]
struct FileRange {
    fd: libc::c_int,
    _padding: libc::c_int,
    offset: i64,
    length: i64,
    command: u16,
    _padding2: u16,
    transaction: u32,
}

/// `struct mtp_event`: an event's data and its length.
#[repr(C)]
struct Event {
    length: usize,
    data: *const u8,
}

/// Whether the phone has the kernel's own MTP function to serve: the node
/// init makes when it creates the function, and makes no other way.
pub fn available() -> bool {
    std::path::Path::new(NODE).exists()
}

/// The kernel's MTP function, opened.
pub struct Port {
    node: File,
}

impl Port {
    pub fn open() -> Result<Port> {
        install()?;
        let node = OpenOptions::new().read(true).write(true).open(NODE).with_context(|| format!("open {NODE}"))?;
        Ok(Port { node })
    }

    /// Say that this thread is the one serving the function, so that a
    /// storage wanted back wakes it out of the read it waits in.
    pub fn serving_here(&self) {
        // Safety: nothing is read of the thread's own state here, only the
        // number the call answers with.
        SERVING.store(unsafe { libc::pthread_self() } as u64, Ordering::Relaxed);
    }

    /// Ask the thread serving the function to come back to the phone: a read
    /// it waits in ends with the signal, and the containers are asked again
    /// once the phone has been attended to.
    pub fn wake() {
        let tid = SERVING.load(Ordering::Relaxed);
        if tid != 0 {
            unsafe { libc::pthread_kill(tid as libc::pthread_t, libc::SIGUSR1) };
        }
    }

    /// Whether the computer has configured the function. The kernel binds it
    /// once init does, and its node is there only then.
    pub fn enabled(&self) -> bool {
        true
    }

    pub fn wait_enabled(&mut self) -> Result<bool> {
        Ok(true)
    }

    /// Wait for a command, or for the phone to have something to ask.
    pub fn command(&mut self, watch: Option<RawFd>) -> Result<Next, Halt> {
        if !self.ready(watch)? {
            return Ok(Next::Woken);
        }
        match self.container(COMMAND_MAX) {
            Ok(Some(bytes)) => {
                if bytes.len() < dataset::HEADER {
                    return Err(Halt::Aborted(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("{} bytes came where a command starts", bytes.len()),
                    )));
                }
                Ok(Next::Command(bytes))
            }
            // A read the phone interrupted took nothing: it is asked again
            // once the phone has been attended to.
            Ok(None) => Ok(Next::Woken),
            Err(halt) => Err(halt),
        }
    }


    /// Whether the node has something to read, waiting on it and on the
    /// phone's wake pipe; `false` for the phone, which is to be attended to.
    fn ready(&self, watch: Option<RawFd>) -> Result<bool, Halt> {
        let mut fds = [
            libc::pollfd { fd: self.node.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: watch.unwrap_or(-1), events: libc::POLLIN, revents: 0 },
        ];
        loop {
            let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
            if n < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(Halt::Failed(e));
            }
            if fds[1].revents & libc::POLLIN != 0 {
                return Ok(false);
            }
            if fds[0].revents & libc::POLLIN != 0 {
                return Ok(true);
            }
            if fds[0].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                return Err(Halt::Disconnected);
            }
        }
    }

    /// Wait up to `ms` for the node to have something to read: whether it
    /// did before the wait ran out.
    fn waits(&self, ms: i32) -> Result<bool, Halt> {
        let mut fd = libc::pollfd { fd: self.node.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        loop {
            let n = unsafe { libc::poll(&mut fd, 1, ms) };
            if n < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(Halt::Failed(e));
            }
            if n == 0 {
                return Ok(false);
            }
            if fd.revents & libc::POLLIN != 0 {
                return Ok(true);
            }
            return Err(Halt::Disconnected);
        }
    }

    /// One container the computer sent, up to `most` bytes: nothing when a
    /// One container the computer sent, up to `most` bytes: nothing when a
    /// read the phone interrupted came back empty.
    fn container(&mut self, most: usize) -> Result<Option<Vec<u8>>, Halt> {
        // The kernel hands over one request at a time, whole: a packet read
        // in pieces leaves the rest of it where nothing reads it.
        let mut bytes = vec![0u8; most];
        let n = match self.node.read(&mut bytes) {
            Ok(0) => return Err(Halt::Disconnected),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => return Ok(None),
            // The kernel gives up a read when the function is taken down,
            // which is the computer letting it go, not a fault of this side.
            Err(e) if matches!(e.raw_os_error(), Some(libc::ESHUTDOWN | libc::ENODEV | libc::ECANCELED | libc::EIO)) => {
                return Err(Halt::Disconnected);
            }
            Err(e) => return Err(Halt::Failed(e)),
        };
        bytes.truncate(n);
        let header = Header::read(&bytes).ok_or_else(|| Halt::Aborted(io::Error::new(io::ErrorKind::InvalidData, "the header is no container")))?;
        if header.length as usize != n {
            return Err(Halt::Aborted(io::Error::new(io::ErrorKind::InvalidData, format!("{n} bytes came where a container of {} starts", header.length))));
        }
        Ok(Some(bytes))
    }
    /// Read the data the computer sends with a command, its header taken in
    /// and dropped, `sink` given the payload as it comes.
    pub fn receive(&mut self, stop: &mut dyn FnMut() -> bool, unbounded: bool, sink: &mut dyn FnMut(&[u8]) -> io::Result<()>) -> Result<(u64, Option<io::Error>), Halt> {
        if stop() {
            return Err(Halt::Stopped);
        }
        // The data a command names comes as a packet of its own, and not
        // always at the same moment: a read that finds none is waited on
        // once, and only then taken as no data at all.
        let bytes = match self.container(DATASET_MAX) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Ok((0, None)),
            Err(Halt::Failed(e)) if e.raw_os_error() == Some(libc::EINVAL) => {
                if !self.waits(DATA_WAIT)? {
                    return Ok((0, None));
                }
                match self.container(DATASET_MAX) {
                    Ok(Some(bytes)) => bytes,
                    Ok(None) => return Ok((0, None)),
                    Err(halt) => return Err(halt),
                }
            }
            Err(halt) => return Err(halt),
        };
        let header = Header::read(&bytes).ok_or_else(|| Halt::Aborted(io::Error::new(io::ErrorKind::InvalidData, "the data came without a header")))?;
        if header.kind != container::DATA {
            return Err(Halt::Aborted(io::Error::new(io::ErrorKind::InvalidData, "the data came as no data phase")));
        }
        let mut taken = 0u64;
        let payload = &bytes[dataset::HEADER..];
        if !unbounded && header.length == u32::MAX {
            // The computer cut the length it gave to 32 bits: what came is
            // all of it.
        }
        match sink(payload) {
            Ok(()) => taken += payload.len() as u64,
            Err(e) => return Ok((taken, Some(e))),
        }
        Ok((taken, None))
    }

    /// Take an object's contents from the computer, the kernel writing them
    /// into `file` from `offset` as they come: `length` is how much, or
    /// `None` where the computer did not say.
    pub fn receive_file(&mut self, file: &File, offset: u64, length: Option<u64>) -> Result<u64, Halt> {
        let range = FileRange {
            fd: file.as_raw_fd(),
            offset: offset as i64,
            length: length.map_or(i64::from(u32::MAX), |n| n as i64),
            command: 0,
            transaction: 0,
            ..Default::default()
        };
        if unsafe { libc::ioctl(self.node.as_raw_fd(), RECEIVE_FILE as _, &range) } < 0 {
            let e = io::Error::last_os_error();
            return Err(match e.raw_os_error() {
                Some(libc::ESHUTDOWN | libc::ENODEV) => Halt::Disconnected,
                Some(libc::ECANCELED) => Halt::Cancelled,
                _ => Halt::Failed(e),
            });
        }
        // What the kernel wrote is what the file holds now.
        file.metadata().map(|m| m.len()).map_err(Halt::Failed)
    }

    pub fn send_data(&mut self, code: u16, transaction: u32, payload: &[u8], _stop: &mut dyn FnMut() -> bool) -> Result<(), Halt> {
        let mut bytes = dataset::data_header(code, transaction, payload.len() as u64).to_vec();
        bytes.extend_from_slice(payload);
        self.write(&bytes)
    }

    pub fn send_response(&mut self, code: u16, transaction: u32, params: &[u32], _stop: &mut dyn FnMut() -> bool) -> Result<(), Halt> {
        self.write(&dataset::short(container::RESPONSE, code, transaction, params))
    }

    /// Send an object's contents, the kernel reading them from `file` and
    /// writing the header before them itself.
    pub fn send_file(&mut self, code: u16, transaction: u32, file: &File, offset: u64, length: u64, _stop: &mut dyn FnMut() -> bool) -> Result<(), Halt> {
        let range = FileRange {
            fd: file.as_raw_fd(),
            offset: offset as i64,
            length: length as i64,
            command: code,
            transaction,
            ..Default::default()
        };
        if unsafe { libc::ioctl(self.node.as_raw_fd(), SEND_FILE_WITH_HEADER as _, &range) } < 0 {
            let e = io::Error::last_os_error();
            return Err(match e.raw_os_error() {
                Some(libc::ESHUTDOWN | libc::ENODEV) => Halt::Disconnected,
                Some(libc::ECANCELED) => Halt::Cancelled,
                _ => Halt::Failed(e),
            });
        }
        Ok(())
    }

    pub fn event(&mut self, code: u16, transaction: u32, param: u32) -> io::Result<()> {
        let bytes: [u8; 16] = dataset::short(container::EVENT, code, transaction, &[param]).try_into().expect("an event with one parameter is sixteen bytes");
        let event = Event { length: bytes.len(), data: bytes.as_ptr() };
        if unsafe { libc::ioctl(self.node.as_raw_fd(), SEND_EVENT as _, &event) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn disconnected(&mut self) -> io::Result<()> {
        Ok(())
    }


    fn write(&mut self, bytes: &[u8]) -> Result<(), Halt> {
        let mut at = 0;
        while at < bytes.len() {
            match self.node.write(&bytes[at..]) {
                Ok(0) => return Err(Halt::Disconnected),
                Ok(n) => at += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if matches!(e.raw_os_error(), Some(libc::ESHUTDOWN | libc::ENODEV | libc::EPIPE | libc::ECANCELED | libc::EIO)) => {
                    return Err(Halt::Disconnected);
                }
                Err(e) => return Err(Halt::Failed(e)),
            }
        }
        Ok(())
    }
}
