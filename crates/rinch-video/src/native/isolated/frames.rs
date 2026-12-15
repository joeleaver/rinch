//! The shared memory that carries pictures from the decoder process to the
//! app: a sealed `memfd` of two slots, each one RGBA picture.
//!
//! The child writes a slot, and the app copies it out and gives it back. The
//! app never hands app code a view of this memory, only its own copy: a child
//! that writes a slot it does not own garbles a picture and nothing else.

use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::ptr::NonNull;

use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, fcntl_get_seals, fstat, ftruncate};
use rustix::mm::{MapFlags, ProtFlags, mmap, munmap};

/// How many pictures a buffer holds.
pub(super) const SLOTS: usize = 2;

/// A buffer, mapped.
pub(super) struct Shared {
    fd: OwnedFd,
    ptr: NonNull<u8>,
    slot_bytes: usize,
}

// SAFETY: the mapping is plain memory, owned by this value; which slot may be
// written is the users' protocol, and every access goes through a raw copy.
unsafe impl Send for Shared {}

impl Shared {
    /// A new buffer for pictures of up to `slot_bytes`, mapped to be written
    /// (the child).
    pub fn create(slot_bytes: usize) -> io::Result<Self> {
        let len = Self::len_of(slot_bytes)?;
        let fd = rustix::fs::memfd_create(
            "rinch-video-frames",
            MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
        )?;
        ftruncate(&fd, len as u64)?;
        fcntl_add_seals(&fd, SealFlags::SHRINK | SealFlags::GROW | SealFlags::SEAL)?;
        Self::map(fd, slot_bytes, ProtFlags::READ | ProtFlags::WRITE)
    }

    /// The buffer the child sent, mapped to be read (the app). It must be
    /// exactly two slots of `slot_bytes`, no more than `max_slot_bytes`, and
    /// sealed against shrinking: a child that could shrink it would make the
    /// app's reads fault.
    pub fn open(fd: OwnedFd, slot_bytes: u64, max_slot_bytes: u64) -> Result<Self, String> {
        if slot_bytes == 0 || slot_bytes > max_slot_bytes {
            return Err(format!(
                "a frame buffer of {slot_bytes} bytes a picture, where at most {max_slot_bytes} are allowed"
            ));
        }
        let slot_bytes = usize::try_from(slot_bytes).map_err(|e| e.to_string())?;
        let len = Self::len_of(slot_bytes).map_err(|e| e.to_string())?;
        let size = fstat(&fd)
            .map_err(|e| format!("the frame buffer: {e}"))?
            .st_size;
        if u64::try_from(size).ok() != Some(len as u64) {
            return Err(format!("a frame buffer of {size} bytes, not {len}"));
        }
        let seals = fcntl_get_seals(&fd).map_err(|e| format!("the frame buffer: {e}"))?;
        if !seals.contains(SealFlags::SHRINK) {
            return Err("a frame buffer that can be shrunk".into());
        }
        Self::map(fd, slot_bytes, ProtFlags::READ).map_err(|e| format!("the frame buffer: {e}"))
    }

    fn len_of(slot_bytes: usize) -> io::Result<usize> {
        slot_bytes
            .checked_mul(SLOTS)
            .ok_or_else(|| io::Error::other("a frame buffer too large to address"))
    }

    fn map(fd: OwnedFd, slot_bytes: usize, prot: ProtFlags) -> io::Result<Self> {
        let len = Self::len_of(slot_bytes)?;
        // SAFETY: a new shared mapping of the whole file, at an address the
        // kernel picks; it is unmapped in `drop`, and the file cannot shrink
        // under it.
        let ptr = unsafe { mmap(std::ptr::null_mut(), len, prot, MapFlags::SHARED, &fd, 0)? };
        let ptr = NonNull::new(ptr.cast()).ok_or_else(|| io::Error::other("mmap answered null"))?;
        Ok(Self {
            fd,
            ptr,
            slot_bytes,
        })
    }

    pub fn slot_bytes(&self) -> usize {
        self.slot_bytes
    }

    pub fn fd(&self) -> impl AsFd + '_ {
        &self.fd
    }

    /// Copy `pixels` into `slot` (the child).
    pub fn write(&self, slot: usize, pixels: &[u8]) {
        assert!(slot < SLOTS && pixels.len() <= self.slot_bytes);
        // SAFETY: in bounds, by the assertion; the mapping is writable, and
        // the app reads a slot only between the `Frame` and the `FrameDone`.
        unsafe {
            std::ptr::copy_nonoverlapping(
                pixels.as_ptr(),
                self.ptr.as_ptr().add(slot * self.slot_bytes),
                pixels.len(),
            );
        }
    }

    /// Copy the first `len` bytes of `slot` into `out` (the app).
    pub fn read(&self, slot: usize, len: usize, out: &mut Vec<u8>) {
        assert!(slot < SLOTS && len <= self.slot_bytes);
        out.clear();
        out.reserve(len);
        // SAFETY: in bounds, by the assertion; `out` has room for `len`. The
        // source may be written by the child meanwhile if it breaks the
        // protocol: these are bytes with no invariant, copied as such.
        unsafe {
            std::ptr::copy_nonoverlapping(
                self.ptr.as_ptr().add(slot * self.slot_bytes),
                out.as_mut_ptr(),
                len,
            );
            out.set_len(len);
        }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: the mapping made in `map`, of that length, used by nothing
        // after this.
        let _ = unsafe { munmap(self.ptr.as_ptr().cast(), self.slot_bytes * SLOTS) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dup(shared: &Shared) -> OwnedFd {
        shared.fd.try_clone().unwrap()
    }

    #[test]
    fn a_picture_written_by_one_side_is_read_by_the_other() {
        let child = Shared::create(16).unwrap();
        let app = Shared::open(dup(&child), 16, 16).unwrap();
        child.write(1, &[7; 12]);
        let mut out = Vec::new();
        app.read(1, 12, &mut out);
        assert_eq!(out, [7; 12]);
        app.read(0, 4, &mut out);
        assert_eq!(out, [0; 4], "the other slot is untouched");
    }

    #[test]
    fn a_buffer_over_the_limit_is_refused() {
        let child = Shared::create(64).unwrap();
        let e = Shared::open(dup(&child), 64, 63).err().unwrap();
        assert!(e.contains("at most 63"), "{e}");
    }

    #[test]
    fn a_buffer_of_another_size_than_it_says_is_refused() {
        let child = Shared::create(64).unwrap();
        let e = Shared::open(dup(&child), 32, 64).err().unwrap();
        assert!(e.contains("not 64"), "{e}");
    }

    /// A child that could shrink the file under the app's mapping would make
    /// the app's next read of it a `SIGBUS`.
    #[test]
    fn a_buffer_that_can_shrink_is_refused() {
        let fd = rustix::fs::memfd_create("unsealed", MemfdFlags::CLOEXEC).unwrap();
        ftruncate(&fd, 128).unwrap();
        let e = Shared::open(fd, 64, 64).err().unwrap();
        assert!(e.contains("shrunk"), "{e}");
    }
}
