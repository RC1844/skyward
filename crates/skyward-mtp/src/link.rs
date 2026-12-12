//! The two ways the function reaches the computer. As descriptors the
//! recovery writes, the data phases are transfers its own side moves; as the
//! kernel's own function, the gadget moves the data and this side only
//! answers the commands. Which one is used is what the phone's init makes.

use crate::kernel;
use crate::usb::{self, Halt, Next};
use anyhow::Result;
use std::fs::File;
use std::io;
use std::os::fd::RawFd;

pub enum Link {
    /// The function's descriptors, written by the recovery, whose endpoints
    /// it moves the data over.
    Ffs(usb::Port),
    /// The kernel's own function, which moves the data and leaves the
    /// containers to this side.
    Kernel(kernel::Port),
}

impl Link {
    /// The function the phone has: the kernel's own where init made its node,
    /// and otherwise the descriptors the recovery writes itself.
    pub fn open(wake: RawFd) -> Result<Link> {
        // A kernel whose function is there but cannot be opened yet falls
        // back to the descriptors, which carry it all the same.
        if kernel::available()
            && let Ok(port) = kernel::Port::open(wake)
        {
            return Ok(Link::Kernel(port));
        }
        Ok(Link::Ffs(usb::Port::open(wake)?))
    }

    /// Whether the kernel's own function is the one served.
    pub fn is_kernel(&self) -> bool {
        matches!(self, Link::Kernel(_))
    }

    /// Say that this thread serves the function, so that the phone may wake
    /// it out of the read it waits in.
    pub fn serving_here(&self) {
        if let Link::Kernel(p) = self {
            p.serving_here();
        }
    }

    /// Wake the thread serving the kernel's function out of the read it waits
    /// in, where that is the one served.
    pub fn wake() {
        kernel::Port::wake();
    }

    pub fn enabled(&self) -> bool {
        match self {
            Link::Ffs(p) => p.enabled(),
            Link::Kernel(p) => p.enabled(),
        }
    }

    pub fn wait_enabled(&mut self) -> Result<bool> {
        match self {
            Link::Ffs(p) => p.wait_enabled(),
            Link::Kernel(p) => p.wait_enabled(),
        }
    }

    pub fn command(&mut self, watch: Option<RawFd>) -> Result<Next, Halt> {
        match self {
            Link::Ffs(p) => p.command(watch),
            Link::Kernel(p) => p.command(watch),
        }
    }

    /// What came after a command in the transfer it came in, which is the
    /// start of the data that command brings.
    pub fn set_pending(&mut self, tail: &[u8]) {
        if let Link::Kernel(p) = self {
            p.set_pending(tail);
        }
    }

    pub fn disconnected(&mut self) -> io::Result<()> {
        match self {
            Link::Ffs(p) => p.disconnected(),
            Link::Kernel(p) => p.disconnected(),
        }
    }

    pub fn event(&mut self, code: u16, transaction: u32, param: u32) -> io::Result<()> {
        match self {
            Link::Ffs(p) => p.event(code, transaction, param),
            Link::Kernel(p) => p.event(code, transaction, param),
        }
    }

    pub fn send_data(&mut self, code: u16, transaction: u32, payload: &[u8], stop: &mut dyn FnMut() -> bool) -> Result<(), Halt> {
        match self {
            Link::Ffs(p) => p.send_data(code, transaction, payload, stop),
            Link::Kernel(p) => p.send_data(code, transaction, payload, stop),
        }
    }

    pub fn send_response(&mut self, code: u16, transaction: u32, params: &[u32], stop: &mut dyn FnMut() -> bool) -> Result<(), Halt> {
        match self {
            Link::Ffs(p) => p.send_response(code, transaction, params, stop),
            Link::Kernel(p) => p.send_response(code, transaction, params, stop),
        }
    }

    pub fn send_file(&mut self, code: u16, transaction: u32, file: &File, offset: u64, length: u64, stop: &mut dyn FnMut() -> bool) -> Result<(), Halt> {
        match self {
            Link::Ffs(p) => p.send_file(code, transaction, file, offset, length, stop),
            Link::Kernel(p) => p.send_file(code, transaction, file, offset, length, stop),
        }
    }

    /// The data a command brings as a dataset, `sink` given it as it comes.
    pub fn receive_dataset(&mut self, stop: &mut dyn FnMut() -> bool, sink: &mut dyn FnMut(&[u8]) -> io::Result<()>) -> Result<(u64, Option<io::Error>), Halt> {
        match self {
            Link::Ffs(p) => {
                let (_, taken, failed) = p.receive(stop, false, sink)?;
                Ok((taken, failed))
            }
            Link::Kernel(p) => p.receive_dataset(stop, sink),
        }
    }

    /// Take an object's contents from the computer into `file` from
    /// `offset`.
    pub fn receive_file(&mut self, file: &File, offset: u64, unbounded: bool, stop: &mut dyn FnMut() -> bool) -> Result<(u64, Option<io::Error>), Halt> {
        match self {
            Link::Ffs(p) => {
                use std::os::unix::fs::FileExt;
                let mut at = offset;
                let came = p.receive(stop, unbounded, &mut |piece| {
                    file.write_all_at(piece, at)?;
                    at += piece.len() as u64;
                    Ok(())
                });
                let (_, taken, failed) = came?;
                Ok((taken, failed))
            }
            // The kernel writes the file itself: what it took is what the
            // file holds once it is done.
            Link::Kernel(p) => p.receive_file(file, offset, unbounded, stop),
        }
    }
}
