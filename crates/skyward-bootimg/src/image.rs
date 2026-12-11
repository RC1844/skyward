use abootimg_oxide::{binrw::io::Cursor, Header, HeaderV0, HeaderV0Versioned, HeaderV3};
use anyhow::{anyhow, ensure, Context, Result};
use sha1::{Digest, Sha1};
use std::fs;
use std::path::Path;

/// The page a version 3 or 4 image lays its parts out in, whatever it holds.
const PAGE_V3: usize = 4096;

/// The header a version 0-2 image starts with, before its page's padding.
const HEADER_V0: usize = 1660;

/// A boot image split into its header and the parts the header says where
/// they are: the kernel and ramdisk of every version, and of the images a
/// MediaTek phone of the Android 11 era boots, the second stage, the
/// recovery dtbo and the device tree the kernel finds its hardware in,
/// which a version 2 header names and which an image written without them
/// does not start.
pub struct BootImage {
    pub header: Header,
    pub kernel: Vec<u8>,
    pub ramdisk: Vec<u8>,
    /// The second stage a header before version 3 keeps after the ramdisk.
    pub second: Vec<u8>,
    /// The recovery dtbo a version 1 or 2 header names after the second
    /// stage.
    pub recovery_dtbo: Vec<u8>,
    /// The device tree a version 2 header names after the recovery dtbo.
    pub dtb: Vec<u8>,
}

fn section(bytes: &[u8], at: usize, len: usize, what: &str) -> Result<Vec<u8>> {
    if len == 0 {
        return Ok(Vec::new());
    }
    let end = at.checked_add(len).ok_or_else(|| anyhow!("{what} starts past the end of the image"))?;
    bytes.get(at..end).map(<[u8]>::to_vec).ok_or_else(|| anyhow!("{what} runs past the end of the image"))
}

impl BootImage {
    pub fn read(path: &Path) -> Result<Self> {
        let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
        BootImage::parse(&bytes).with_context(|| format!("read {}", path.display()))
    }

    /// The image `bytes` hold, as a partition holds it: the image, then
    /// whatever fills the partition after it.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let header = Header::parse(&mut Cursor::new(bytes)).context("header")?;
        match &header {
            Header::V3(h) => {
                let kernel = section(bytes, HeaderV3::kernel_position(), h.kernel_size as usize, "kernel")?;
                let ramdisk = section(bytes, h.ramdisk_position(), h.ramdisk_size as usize, "ramdisk")?;
                Ok(BootImage { header, kernel, ramdisk, second: Vec::new(), recovery_dtbo: Vec::new(), dtb: Vec::new() })
            }
            Header::V0(h) => {
                let kernel = section(bytes, h.kernel_position(), h.kernel_size as usize, "kernel")?;
                let ramdisk = section(bytes, h.ramdisk_position(), h.ramdisk_size as usize, "ramdisk")?;
                let second = section(bytes, h.second_bootloader_position(), h.second_bootloader_size as usize, "second stage")?;
                let (dtbo, dtb_size) = match h.versioned {
                    HeaderV0Versioned::V0 => (0, 0),
                    HeaderV0Versioned::V1 { recovery_dtbo_size, .. } => (recovery_dtbo_size as usize, 0),
                    HeaderV0Versioned::V2 { recovery_dtbo_size, dtb_size, .. } => (recovery_dtbo_size as usize, dtb_size as usize),
                };
                let recovery_dtbo = section(bytes, h.recovery_dtbo_position(), dtbo, "recovery dtbo")?;
                let dtb = match h.dtb_position() {
                    Some(at) => section(bytes, at, dtb_size, "device tree")?,
                    None => Vec::new(),
                };
                Ok(BootImage { header, kernel, ramdisk, second, recovery_dtbo, dtb })
            }
        }
    }

    /// The image with sizes taken from its parts. A version 4 header keeps its
    /// version but carries no boot signature; unlocked bootloaders do not ask
    /// for one. A header before version 3 keeps its layout, the second stage,
    /// the recovery dtbo and the device tree that go with it, and the SHA-1
    /// digest the bootloader checks them by.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        match &self.header {
            Header::V3(_) => self.modern(),
            Header::V0(h) => self.legacy(h),
        }
    }

    /// The header's version: 0, 1 or 2 for the layout that carries the
    /// device tree, 3 or 4 for the one that leaves the kernel to the vendor.
    pub fn header_version(&self) -> u32 {
        self.header.header_version()
    }

    /// The page the parts are laid out in, which the header of a version 2
    /// image names and is 4096 from version 3 on.
    pub fn page_size(&self) -> usize {
        match &self.header {
            Header::V0(h) => h.page_size as usize,
            Header::V3(_) => PAGE_V3,
        }
    }

    /// The image without the partition's zeros after it.
    pub fn image_size(&self) -> usize {
        match &self.header {
            Header::V0(h) => self.legacy_at(h).5,
            Header::V3(_) => self.modern_size(),
        }
    }

    fn modern_size(&self) -> usize {
        let pad = |n: usize| n.div_ceil(PAGE_V3) * PAGE_V3;
        PAGE_V3 + pad(self.kernel.len()) + pad(self.ramdisk.len())
    }

    fn modern(&self) -> Result<Vec<u8>> {
        let Header::V3(header) = &self.header else { anyhow::bail!("not a modern header") };
        let mut header = header.clone();
        header.kernel_size = u32::try_from(self.kernel.len()).context("kernel size")?;
        header.ramdisk_size = u32::try_from(self.ramdisk.len()).context("ramdisk size")?;
        header.v4_signature_size = header.v4_signature_size.map(|_| 0);
        let mut out = Vec::new();
        Header::V3(header).write(&mut out).context("write header")?;
        pad(&mut out);
        out.extend_from_slice(&self.kernel);
        pad(&mut out);
        out.extend_from_slice(&self.ramdisk);
        pad(&mut out);
        Ok(out)
    }

    /// Where each part of a version 0-2 image goes, in the page its header
    /// names: the kernel, the ramdisk, the second stage, the recovery dtbo
    /// and the device tree, each on its own page, and the length of the image
    /// with the device tree padded.
    fn legacy_at(&self, h: &HeaderV0) -> (usize, usize, usize, usize, usize, usize) {
        let page = h.page_size as usize;
        let pad = |n: usize| n.div_ceil(page) * page;
        let kernel_at = pad(HEADER_V0);
        let ramdisk_at = kernel_at + pad(self.kernel.len());
        let second_at = ramdisk_at + pad(self.ramdisk.len());
        let dtbo_at = second_at + pad(self.second.len());
        let dtb_at = dtbo_at + pad(self.recovery_dtbo.len());
        let end = dtb_at + pad(self.dtb.len());
        (kernel_at, ramdisk_at, second_at, dtbo_at, dtb_at, end)
    }

    /// The header with the sizes of the parts as they are held now, and the
    /// offset of the recovery dtbo where the next write puts it.
    fn legacy_sized(&self, parsed: &HeaderV0) -> HeaderV0 {
        let as_u32 = |n: usize| u32::try_from(n).expect("a part of an image in memory is smaller than 4 GiB");
        let mut header = parsed.clone();
        header.kernel_size = as_u32(self.kernel.len());
        header.ramdisk_size = as_u32(self.ramdisk.len());
        header.second_bootloader_size = as_u32(self.second.len());
        let (_, _, _, dtbo_at, _, _) = self.legacy_at(&header);
        match &mut header.versioned {
            HeaderV0Versioned::V0 => {}
            HeaderV0Versioned::V1 { recovery_dtbo_size, recovery_dtbo_addr, .. } => {
                *recovery_dtbo_size = as_u32(self.recovery_dtbo.len());
                *recovery_dtbo_addr = dtbo_at as u64;
            }
            HeaderV0Versioned::V2 { recovery_dtbo_size, recovery_dtbo_addr, dtb_size, .. } => {
                *recovery_dtbo_size = as_u32(self.recovery_dtbo.len());
                *recovery_dtbo_addr = dtbo_at as u64;
                *dtb_size = as_u32(self.dtb.len());
            }
        }
        header
    }

    fn legacy(&self, parsed: &HeaderV0) -> Result<Vec<u8>> {
        match &parsed.versioned {
            HeaderV0Versioned::V0 => {
                ensure!(self.recovery_dtbo.is_empty() && self.dtb.is_empty(), "a version 0 header names neither a recovery dtbo nor a device tree")
            }
            HeaderV0Versioned::V1 { .. } => ensure!(self.dtb.is_empty(), "a version 1 header names no device tree"),
            HeaderV0Versioned::V2 { .. } => {}
        }
        let mut header = self.legacy_sized(parsed);
        // The digest covers each part the header names, with the part's
        // length after it in little endian and nothing but a zero length for
        // a part the image does not carry.
        header.hash_digest = legacy_digest(&[&self.kernel, &self.ramdisk, &self.second, &self.recovery_dtbo, &self.dtb]);
        let (kernel_at, ramdisk_at, second_at, dtbo_at, dtb_at, end) = self.legacy_at(&header);

        // Each part goes where the header says, padded to a page, the pages
        // nothing fills left zeroed: a MediaTek kernel finds its hardware in
        // the device tree the last of them holds, so all of them are written
        // back.
        let mut out = Vec::with_capacity(end);
        Header::V0(header).write(&mut out).context("write the header")?;
        for (at, part) in [
            (kernel_at, &self.kernel),
            (ramdisk_at, &self.ramdisk),
            (second_at, &self.second),
            (dtbo_at, &self.recovery_dtbo),
            (dtb_at, &self.dtb),
        ] {
            out.resize(at, 0);
            out.extend_from_slice(part);
        }
        out.resize(end, 0);
        Ok(out)
    }
}

/// The SHA-1 digest a header before version 3 carries, in the 32 bytes the
/// field takes: the digest, then zeros.
fn legacy_digest(sections: &[&[u8]; 5]) -> [u8; 32] {
    let mut hasher = Sha1::new();
    for part in sections {
        hasher.update(part);
        hasher.update(u32::try_from(part.len()).expect("a part is smaller than 4 GiB").to_le_bytes());
    }
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out[..digest.len()].copy_from_slice(&digest);
    out
}

fn pad(out: &mut Vec<u8>) {
    out.resize(out.len().div_ceil(PAGE_V3) * PAGE_V3, 0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use abootimg_oxide::OsVersionPatch;

    /// A version 2 image of a MediaTek phone: a kernel, a ramdisk, a
    /// recovery dtbo and a device tree, laid out in pages of 2048 bytes.
    fn legacy_image(kernel: &[u8], ramdisk: &[u8], dtbo: &[u8], dtb: &[u8]) -> Vec<u8> {
        let header = HeaderV0 {
            kernel_size: kernel.len() as u32,
            kernel_addr: 0x0000_8000,
            ramdisk_size: ramdisk.len() as u32,
            ramdisk_addr: 0x07c0_8000,
            second_bootloader_size: 0,
            second_bootloader_addr: 0xbff8_8000,
            tags_addr: 0x0bc0_8000,
            page_size: 2048,
            osversionpatch: OsVersionPatch(0),
            board_name: [0; 16],
            cmdline: Box::new([0; 1536]),
            hash_digest: [0; 32],
            versioned: HeaderV0Versioned::V2 {
                recovery_dtbo_size: dtbo.len() as u32,
                recovery_dtbo_addr: 0x0bc0_8000,
                dtb_size: dtb.len() as u32,
                dtb_addr: 0x0bc0_8000,
            },
        };
        let mut out = Cursor::new(Vec::new());
        let mut k = Cursor::new(kernel);
        let mut rd = Cursor::new(ramdisk);
        let mut t = Cursor::new(dtbo);
        let mut d = Cursor::new(dtb);
        header.full_write(&mut out, Some(&mut k), Some(&mut rd), None, Some(&mut t), Some(&mut d)).unwrap();
        let mut bytes = out.into_inner();
        bytes.resize(header.boot_image_size(), 0);
        bytes
    }

    #[test]
    fn a_version_2_image_is_read_and_written_back_whole() {
        let kernel = vec![b'K'; 3000];
        let ramdisk = vec![b'R'; 5000];
        let dtbo = vec![b'T'; 100];
        let dtb = vec![b'D'; 700];
        let stock = legacy_image(&kernel, &ramdisk, &dtbo, &dtb);
        let image = BootImage::parse(&stock).unwrap();
        assert_eq!((image.header_version(), image.page_size()), (2, 2048));
        assert_eq!((image.kernel.as_slice(), image.ramdisk.as_slice()), (kernel.as_slice(), ramdisk.as_slice()));
        assert_eq!((image.recovery_dtbo.as_slice(), image.dtb.as_slice()), (dtbo.as_slice(), dtb.as_slice()));
        let bytes = image.to_bytes().unwrap();
        assert_eq!(bytes.len(), stock.len(), "the layout is kept page for page");
        // The parts go back where the stock image holds them, and the digest
        // the bootloader checks them by is the one they make.
        let Header::V0(h) = &BootImage::parse(&bytes).unwrap().header else { panic!("not a version 2 image") };
        assert_eq!((h.kernel_position(), h.ramdisk_position()), (2048, 6144));
        assert_eq!(h.dtb_position(), Some(14_336));
        assert_eq!(h.hash_digest, legacy_digest(&[&kernel, &ramdisk, &[], &dtbo, &dtb]));
        assert_eq!(BootImage::parse(&bytes).unwrap().to_bytes().unwrap(), bytes, "writing it again changes nothing");
    }

    #[test]
    fn a_new_ramdisk_moves_the_device_tree_it_goes_before() {
        let stock = legacy_image(&vec![b'K'; 3000], &vec![b'R'; 100], &vec![b'T'; 100], &vec![b'D'; 700]);
        let mut image = BootImage::parse(&stock).unwrap();
        let before = image.image_size();
        image.ramdisk = vec![b'n'; 4096];
        let bytes = image.to_bytes().unwrap();
        assert_eq!(bytes.len(), image.image_size(), "the image is as long as its header says");
        assert!(bytes.len() > before, "a longer ramdisk makes a longer image");
        let back = BootImage::parse(&bytes).unwrap();
        assert_eq!(back.ramdisk.len(), 4096);
        assert_eq!(back.recovery_dtbo, vec![b'T'; 100], "the recovery dtbo is carried through");
        assert_eq!(back.dtb, vec![b'D'; 700], "and the device tree with it");
        assert_eq!(back.kernel, vec![b'K'; 3000]);
    }

    #[test]
    fn the_legacy_digest_is_a_sha1_over_each_part_with_its_length() {
        let parts: [&[u8]; 5] = [b"kernel", b"ramdisk", b"", b"dtbo", b"dtb"];
        let mut expected = Sha1::new();
        for part in parts {
            expected.update(part);
            expected.update((part.len() as u32).to_le_bytes());
        }
        let expected = expected.finalize();
        let digest = legacy_digest(&parts);
        assert_eq!(digest[..20], expected[..]);
        assert_eq!(digest[20..], [0; 12], "the rest of the field is zeros");
    }

    #[test]
    fn a_truncated_image_is_refused() {
        let stock = legacy_image(&vec![b'K'; 3000], &vec![b'R'; 5000], &vec![b'T'; 100], &vec![b'D'; 700]);
        let short = &stock[..8192];
        assert!(BootImage::parse(short).is_err());
    }

    #[test]
    fn a_version_4_image_is_still_an_init_boot_image() {
        let header = HeaderV3 {
            kernel_size: 0,
            ramdisk_size: 4096,
            osversionpatch: OsVersionPatch(0),
            cmdline: Box::new([0; 1536]),
            v4_signature_size: Some(32),
        };
        let image = BootImage { header: Header::V3(header), kernel: Vec::new(), ramdisk: vec![b'r'; 4096], second: Vec::new(), recovery_dtbo: Vec::new(), dtb: Vec::new() };
        let bytes = image.to_bytes().unwrap();
        let back = BootImage::parse(&bytes).unwrap();
        assert_eq!(back.header_version(), 4);
        assert_eq!(back.ramdisk.len(), 4096);
        assert!(back.kernel.is_empty());
        assert_eq!(back.page_size(), 4096);
    }
}
