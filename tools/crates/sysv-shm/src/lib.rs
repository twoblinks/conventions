//! A safe interface to the System V shared memory calls that `rustix`
//! lacks, for `sysv-shm-gc`.
#![expect(
    unsafe_code,
    reason = "shmctl(2): rustix has no System V shared memory"
)]

use std::io::Error;

/// Removes segment `id` (`shmctl(id, IPC_RMID)`). A segment that a process
/// still attaches only loses its key: the kernel frees it when the last
/// process detaches.
///
/// The caller chooses the segment. This call does not check whether its
/// creator or any process using it is still running.
///
/// # Errors
///
/// The OS error: `EPERM` or `EACCES` for another user's segment, `EINVAL`
/// for one that does not exist.
pub fn remove(id: i32) -> Result<(), Error> {
    // SAFETY: IPC_RMID reads no buffer, so a null one is allowed. It only
    // marks the segment for removal: a mapping of it in this process stays
    // valid until it is detached, so any id is sound.
    if unsafe { libc::shmctl(id, libc::IPC_RMID, std::ptr::null_mut()) } == 0 {
        Ok(())
    } else {
        Err(Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removing_no_segment_is_an_os_error() {
        let e = remove(-1).unwrap_err();
        assert_eq!(e.raw_os_error(), Some(libc::EINVAL));
    }
}
