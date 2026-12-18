pub mod hidl;
pub mod parcel;
pub mod serve;
pub mod service;
pub mod status;

#[cfg(target_os = "android")]
pub mod driver;
#[cfg(any(target_os = "android", test))]
mod wire;
/// Mount the driver's own filesystem at `at`, where the kernel carries it
/// among the filesystems it knows.
#[cfg(target_os = "android")]
pub fn mount_binderfs(at: &str) -> anyhow::Result<()> {
    use std::ffi::CString;
    let source = CString::new("binder")?;
    let target = CString::new(at)?;
    let kind = CString::new("binder")?;
    let made = unsafe { libc::mount(source.as_ptr(), target.as_ptr(), kind.as_ptr(), 0, std::ptr::null()) };
    if made < 0 {
        let e = std::io::Error::last_os_error();
        // A filesystem mounted between the check and the call is no fault.
        if e.raw_os_error() != Some(libc::EBUSY) {
            return Err(e).map_err(|e| anyhow::Error::new(e).context(format!("mount binder on {at}")));
        }
    }
    Ok(())
}

/// Make one of the driver's nodes on the filesystem, under `name`, as the
/// phone's own init does: the filesystem's control node is told its name.
#[cfg(target_os = "android")]
pub fn make_binder_node(control: &str, name: &str) -> anyhow::Result<()> {
    use std::os::fd::AsRawFd;
    let mut data = [0u8; 256];
    let bytes = name.as_bytes();
    if bytes.len() >= data.len() {
        anyhow::bail!("{name} is longer than a node's name may be");
    }
    data[..bytes.len()].copy_from_slice(bytes);
    let file = std::fs::OpenOptions::new().write(true).open(control)?;
    // `BINDER_CTL_ADD`, which takes the name the node is to be made under.
    const ADD: libc::c_ulong = 0xC018_6201;
    let made = unsafe { libc::ioctl(file.as_raw_fd(), ADD as libc::c_int, data.as_mut_ptr()) };
    if made < 0 {
        let e = std::io::Error::last_os_error();
        if e.raw_os_error() != Some(libc::EEXIST) {
            return Err(e).map_err(|e| anyhow::Error::new(e).context(format!("make {name}")));
        }
    }
    Ok(())
}