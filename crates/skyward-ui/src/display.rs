//! The recovery's panel, presented through whichever way the kernel makes it
//! available: the display driver's KMS where the kernel carries it, and the
//! plain framebuffer where it carries only that, as MediaTek's kernels of the
//! 4.14 era do.

use crate::canvas::Canvas;
use crate::surface::{Surface, kms};
use anyhow::{anyhow, Result};

/// Where the display driver is, and where the framebuffer is.
const CARD: &str = "/dev/dri/card0";
const FRAMEBUFFER: &str = "/dev/graphics/fb0";

/// The panel, whichever of the two backends presents it.
pub enum Display {
    Kms(Box<kms::KmsSurface>),
    Fb(fb::FbSurface),
}

impl Display {
    /// The panel the kernel makes available: through KMS where the display
    /// driver has it, else through the framebuffer, and through neither,
    /// what went wrong on both.
    pub fn open() -> Result<Display> {
        match kms::KmsSurface::open(CARD) {
            Ok(kms) => Ok(Display::Kms(Box::new(kms))),
            Err(kms) => match fb::FbSurface::open(FRAMEBUFFER) {
                Ok(framebuffer) => Ok(Display::Fb(framebuffer)),
                Err(framebuffer) => Err(anyhow!(
                    "the display driver could not be opened ({kms:#}), and neither could the framebuffer ({framebuffer:#})"
                )),
            },
        }
    }

    pub fn size(&self) -> (u32, u32) {
        match self {
            Display::Kms(s) => s.size(),
            Display::Fb(s) => s.size(),
        }
    }

    pub fn describe(&self) -> &str {
        match self {
            Display::Kms(s) => s.describe(),
            Display::Fb(s) => s.describe(),
        }
    }

    pub fn is_on(&self) -> bool {
        match self {
            Display::Kms(s) => s.is_on(),
            Display::Fb(s) => s.is_on(),
        }
    }

    pub fn is_off(&self) -> bool {
        match self {
            Display::Kms(s) => s.is_off(),
            Display::Fb(s) => s.is_off(),
        }
    }

    pub fn rest(&mut self) -> Result<()> {
        match self {
            Display::Kms(s) => s.rest(),
            Display::Fb(s) => s.rest(),
        }
    }

    pub fn turn_off(&mut self) -> Result<()> {
        match self {
            Display::Kms(s) => s.turn_off(),
            Display::Fb(s) => s.turn_off(),
        }
    }

    pub fn speed_up(&mut self) -> Result<()> {
        match self {
            Display::Kms(s) => s.speed_up(),
            Display::Fb(s) => s.speed_up(),
        }
    }
}

impl Surface for Display {
    fn size(&self) -> (u32, u32) {
        Display::size(self)
    }

    fn present(&mut self, canvas: &Canvas) -> Result<()> {
        match self {
            Display::Kms(s) => s.present(canvas),
            Display::Fb(s) => s.present(canvas),
        }
    }

    fn settle(&mut self) -> Result<()> {
        match self {
            Display::Kms(s) => s.settle(),
            Display::Fb(s) => s.settle(),
        }
    }
}

/// A present target for a phone whose kernel scans out through a plain
/// framebuffer rather than through KMS: the only node it makes is
/// `/dev/graphics/fb0`, and the panel is driven by writing the frame into the
/// memory that node maps, as the recovery that ships with such a phone does.
pub mod fb {
    use super::*;
    use anyhow::{Context, ensure};
    use std::fs::{File, OpenOptions};
    use std::os::fd::AsRawFd;

    /// FBIOGET_VSCREENINFO, FBIOGET_FSCREENINFO, FBIOPAN_DISPLAY and
    /// FBIOBLANK, from linux/fb.h. The first three take a struct by its
    /// address, the last takes its value.
    const GET_VSCREENINFO: libc::c_ulong = 0x4600;
    const GET_FSCREENINFO: libc::c_ulong = 0x4602;
    const PAN_DISPLAY: libc::c_ulong = 0x4606;
    const BLANK: libc::c_ulong = 0x4611;

    // The values fb_blank takes (linux/fb.h).
    /// The display shows what it is given.
    const FB_BLANK_UNBLANK: libc::c_int = 0;
    /// The display is blanked while its controller keeps the sync.
    const FB_BLANK_NORMAL: libc::c_int = 1;
    /// The display and its controller are off until a frame comes.
    const FB_BLANK_POWERDOWN: libc::c_int = 4;

    /// How the display stands, as this side of it last asked.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Power {
        On,
        Resting,
        Off,
    }

    /// `struct fb_fix_screeninfo`: the id, the mapped memory and its length,
    /// the row's length and the display's fixed geometry.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FixInfo {
        id: [u8; 16],
        smem_start: libc::c_ulong,
        smem_len: u32,
        kind: u32,
        type_aux: u32,
        visual: u32,
        xpanstep: u16,
        ypanstep: u16,
        ywrapstep: u16,
        line_length: u32,
        mmio_start: libc::c_ulong,
        mmio_len: u32,
        accel: u32,
        capabilities: u16,
        reserved: [u16; 2],
    }

    /// `struct fb_bitfield`: where a channel sits in a pixel and how many
    /// bits it takes.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct BitField {
        offset: u32,
        length: u32,
        msb_right: u32,
    }

    /// `struct fb_var_screeninfo`: the mode, the memory's size in rows, the
    /// window onto it and the layout of a pixel.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct VarInfo {
        xres: u32,
        yres: u32,
        xres_virtual: u32,
        yres_virtual: u32,
        xoffset: u32,
        yoffset: u32,
        bits_per_pixel: u32,
        grayscale: u32,
        red: BitField,
        green: BitField,
        blue: BitField,
        transp: BitField,
        nonstd: u32,
        activate: u32,
        height: u32,
        width: u32,
        accel_flags: u32,
        pixclock: u32,
        left_margin: u32,
        right_margin: u32,
        upper_margin: u32,
        lower_margin: u32,
        hsync_len: u32,
        vsync_len: u32,
        sync: u32,
        vmode: u32,
        rotate: u32,
        colorspace: u32,
        reserved: [u32; 4],
    }

    /// The framebuffer `path` names, its memory mapped and at its first frame.
    pub struct FbSurface {
        file: File,
        map: *mut u8,
        len: usize,
        w: u32,
        h: u32,
        /// The bytes of one row of the memory, which holds the row of a frame
        /// and the padding after it.
        stride: usize,
        /// Whether a pixel is written the other way round, blue first.
        swap: bool,
        /// How many frames the memory holds one below the other, of the two
        /// this shows in turn at most, and the one the next frame goes into.
        frames: u32,
        back: u32,
        power: Power,
        summary: String,
    }

    impl FbSurface {
        pub fn open(path: &str) -> Result<Self> {
            let file = OpenOptions::new().read(true).write(true).open(path).with_context(|| format!("open {path}"))?;
            let fd = file.as_raw_fd();
            let mut fix = FixInfo::default();
            ioctl(fd, GET_FSCREENINFO, &mut fix).with_context(|| format!("read the layout of {path}"))?;
            let mut var = VarInfo::default();
            ioctl(fd, GET_VSCREENINFO, &mut var).with_context(|| format!("read the mode of {path}"))?;
            ensure!(var.bits_per_pixel == 32, "{path} scans out {} bits a pixel, where a frame holds 32", var.bits_per_pixel);
            ensure!(var.xres > 0 && var.yres > 0, "{path} shows nothing: {}x{}", var.xres, var.yres);
            let stride = fix.line_length as usize;
            let len = fix.smem_len as usize;
            ensure!(stride >= var.xres as usize * 4, "{path} holds {stride} bytes a row for {} pixels", var.xres);
            ensure!(len >= stride * var.yres as usize, "{path} maps {len} bytes for {} rows", var.yres);
            let map = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, 0) };
            ensure!(map != libc::MAP_FAILED, "map {path}: {}", std::io::Error::last_os_error());
            let frames = (var.yres_virtual / var.yres).clamp(1, 2);
            // A pixel written red first of all is the canvas already; one
            // written blue first of all is the canvas with the two swapped.
            let swap = var.red.offset > var.blue.offset;
            let summary = format!(
                "{path}: {}x{} on {len} bytes, {stride} bytes a row, {} bits a pixel, {frames} frame{} of {}/{} rows, {} first",
                var.xres,
                var.yres,
                var.bits_per_pixel,
                if frames == 1 { "" } else { "s" },
                var.yres,
                var.yres_virtual,
                if swap { "blue" } else { "red" }
            );
            eprintln!("framebuffer {summary}");
            Ok(FbSurface { file, map: map.cast(), len, w: var.xres, h: var.yres, stride, swap, frames, back: 0, power: Power::On, summary })
        }

        pub fn describe(&self) -> &str {
            &self.summary
        }

        pub fn is_on(&self) -> bool {
            self.power == Power::On
        }

        pub fn is_off(&self) -> bool {
            self.power == Power::Off
        }

        /// Let the display rest without cutting it: blanked, its controller
        /// still in step, so the next frame is on the panel at once.
        pub fn rest(&mut self) -> Result<()> {
            if self.power != Power::On {
                return Ok(());
            }
            blank(self.file.as_raw_fd(), FB_BLANK_NORMAL).context("rest the display")?;
            self.power = Power::Resting;
            Ok(())
        }

        /// Turn the display off; the next frame turns it on again.
        pub fn turn_off(&mut self) -> Result<()> {
            if self.power == Power::Off {
                return Ok(());
            }
            blank(self.file.as_raw_fd(), FB_BLANK_POWERDOWN).context("turn the display off")?;
            self.power = Power::Off;
            Ok(())
        }

        /// A framebuffer scans out whatever its memory holds, at whatever rate
        /// the panel runs: there is no mode to switch to.
        pub fn speed_up(&mut self) -> Result<()> {
            Ok(())
        }

        fn light(&mut self) -> Result<()> {
            blank(self.file.as_raw_fd(), FB_BLANK_UNBLANK).context("light the display")?;
            self.power = Power::On;
            Ok(())
        }

        /// Show the frame `at` rows into the memory, the first one being the
        /// frame at no offset.
        fn window(&mut self, at: u32) -> Result<()> {
            let mut var = VarInfo::default();
            ioctl(self.file.as_raw_fd(), GET_VSCREENINFO, &mut var).context("read the mode to show in")?;
            var.yoffset = at;
            // FB_ACTIVATE_NOW: the new window is taken at once.
            var.activate = 0;
            ioctl(self.file.as_raw_fd(), PAN_DISPLAY, &mut var).context("show the frame")?;
            Ok(())
        }
    }

    impl Drop for FbSurface {
        fn drop(&mut self) {
            unsafe { libc::munmap(self.map.cast(), self.len) };
        }
    }

    impl Surface for FbSurface {
        fn size(&self) -> (u32, u32) {
            (self.w, self.h)
        }

        /// The canvas goes into the frame the display is not showing, and the
        /// window is moved onto it: the panel reads its own frame while this
        /// one is written.
        fn present(&mut self, canvas: &Canvas) -> Result<()> {
            if (canvas.w, canvas.h) != (self.w, self.h) {
                return Err(anyhow!("a {}x{} frame is not the {}x{} the display shows", canvas.w, canvas.h, self.w, self.h));
            }
            if self.power != Power::On {
                self.light()?;
            }
            let width = self.w as usize * 4;
            let top = (self.back * self.h) as usize;
            for y in 0..self.h as usize {
                let src = &canvas.data[y * width..(y + 1) * width];
                let at = (top + y) * self.stride;
                let row = unsafe { std::slice::from_raw_parts_mut(self.map.add(at), width) };
                if self.swap {
                    for (dst, src) in row.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0) {
                        dst[0] = src[2];
                        dst[1] = src[1];
                        dst[2] = src[0];
                        dst[3] = src[3];
                    }
                } else {
                    row.copy_from_slice(src);
                }
            }
            if self.frames > 1 {
                self.window(top as u32)?;
                self.back = 1 - self.back;
            }
            Ok(())
        }

        /// The window moved with the frame, so what it shows is on the panel
        /// as it is written.
        fn settle(&mut self) -> Result<()> {
            Ok(())
        }
    }

    /// The ioctl `request` with `arg`'s address, as the framebuffer's own
    /// queries take their structs.
    fn ioctl<T>(fd: libc::c_int, request: libc::c_ulong, arg: &mut T) -> std::io::Result<()> {
        if unsafe { libc::ioctl(fd, request as _, arg as *mut T) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    /// The blank `mode` ioctl, which takes its value.
    fn blank(fd: libc::c_int, mode: libc::c_int) -> std::io::Result<()> {
        if unsafe { libc::ioctl(fd, BLANK as _, mode) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
}
