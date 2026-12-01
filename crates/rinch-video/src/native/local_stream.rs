//! The one file an untrusted player may read.
//!
//! mpv is never given the file's path. The file is opened here, checked to be
//! a regular one, and read by mpv through a private protocol whose URL is good
//! for one opening. So mpv has no folder to look for neighbouring files in and
//! nothing to resolve a relative reference against, and a file swapped for
//! something else after the check is not what gets read.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, Prefix};
use std::sync::{Mutex, PoisonError};

use super::libmpv::ffi::{MPV_ERROR_LOADING_FAILED, MpvStreamCbInfo};
use crate::error::VideoError;

/// The file offered to a core, until it takes it.
#[derive(Debug, Default)]
pub(crate) struct LocalStream {
    offered: Mutex<Offered>,
}

#[derive(Debug, Default)]
struct Offered {
    /// How many files have been offered: the number in the latest URL.
    count: u64,
    file: Option<File>,
}

impl LocalStream {
    /// The protocol's name.
    pub const PROTOCOL: &CStr = c"rinchuntrusted";

    /// Offer `file`, replacing one not taken yet. Answers the URL that opens
    /// it, once.
    pub fn offer(&self, file: File) -> String {
        let mut offered = self.offered.lock().unwrap_or_else(PoisonError::into_inner);
        offered.count += 1;
        offered.file = Some(file);
        Self::url(offered.count)
    }

    /// Withdraw a file not taken yet.
    pub fn withdraw(&self) {
        let mut offered = self.offered.lock().unwrap_or_else(PoisonError::into_inner);
        offered.file = None;
    }

    fn url(count: u64) -> String {
        format!("{}://{count}", Self::PROTOCOL.to_string_lossy())
    }

    fn take(&self, url: &CStr) -> Option<File> {
        let mut offered = self.offered.lock().unwrap_or_else(PoisonError::into_inner);
        if url.to_bytes() != Self::url(offered.count).as_bytes() {
            return None;
        }
        offered.file.take()
    }

    /// mpv's `mpv_stream_cb_open_ro_fn`.
    ///
    /// # Safety
    ///
    /// `data` must point to a live `LocalStream`, and `url` and `info` must be
    /// what mpv calls the function with.
    pub unsafe extern "C" fn open(
        data: *mut c_void,
        url: *mut c_char,
        info: *mut MpvStreamCbInfo,
    ) -> c_int {
        // SAFETY: the caller's; a URL is NUL-terminated.
        let (stream, url) = unsafe { (&*data.cast::<Self>(), CStr::from_ptr(url)) };
        let Some(file) = stream.take(url) else {
            tracing::warn!("rinch-video: an untrusted player was asked to open another stream");
            return MPV_ERROR_LOADING_FAILED;
        };
        // SAFETY: `info` is mpv's to be filled in. The cookie is a boxed `File`
        // that `close` frees, the last of the functions mpv calls with it.
        unsafe {
            (*info).cookie = Box::into_raw(Box::new(file)).cast();
            (*info).read_fn = Some(read);
            (*info).seek_fn = Some(seek);
            (*info).size_fn = Some(size);
            (*info).close_fn = Some(close);
        }
        0
    }
}

/// # Safety
///
/// `cookie` must be the one `LocalStream::open` gave, not closed yet, used by
/// one thread at a time (as mpv does), and `buffer` must have room for `len`
/// bytes.
unsafe extern "C" fn read(cookie: *mut c_void, buffer: *mut c_char, len: u64) -> i64 {
    let Ok(len) = usize::try_from(len.min(i64::MAX as u64)) else {
        return -1;
    };
    // SAFETY: the caller's. The buffer is written before a slice of it exists,
    // because mpv does not promise it is initialized.
    let (file, buffer) = unsafe {
        buffer.cast::<u8>().write_bytes(0, len);
        (
            &mut *cookie.cast::<File>(),
            std::slice::from_raw_parts_mut(buffer.cast::<u8>(), len),
        )
    };
    loop {
        match file.read(buffer) {
            Ok(n) => return n as i64,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return -1,
        }
    }
}

/// # Safety
///
/// As for [`read`].
unsafe extern "C" fn seek(cookie: *mut c_void, offset: i64) -> i64 {
    // SAFETY: the caller's.
    let file = unsafe { &mut *cookie.cast::<File>() };
    u64::try_from(offset)
        .ok()
        .and_then(|offset| file.seek(SeekFrom::Start(offset)).ok())
        .and_then(|offset| i64::try_from(offset).ok())
        .unwrap_or(i64::from(MPV_ERROR_LOADING_FAILED))
}

/// # Safety
///
/// As for [`read`].
unsafe extern "C" fn size(cookie: *mut c_void) -> i64 {
    // SAFETY: the caller's.
    let file = unsafe { &*cookie.cast::<File>() };
    file.metadata()
        .ok()
        .and_then(|m| i64::try_from(m.len()).ok())
        .unwrap_or(i64::from(MPV_ERROR_LOADING_FAILED))
}

/// # Safety
///
/// As for [`read`], and nothing uses `cookie` after this.
unsafe extern "C" fn close(cookie: *mut c_void) {
    // SAFETY: the caller's; the box came from `LocalStream::open`.
    drop(unsafe { Box::from_raw(cookie.cast::<File>()) });
}

/// Open the regular local file at `path`.
///
/// A pipe, a device (a camera is one), a directory, a Windows network share or
/// device path is refused, and so is any URL: `path` is only ever a path.
///
/// On Windows that is judged by the path as written. A drive letter mapped to
/// a network share, and a link or a junction to a UNC path, look like a local
/// disk: they are accepted, and opening them reaches the network.
pub(crate) fn open_regular_file(path: &str) -> Result<File, VideoError> {
    let error = |message: &str| VideoError::Source(message.to_owned());
    if path.contains("://") {
        return Err(error("an untrusted player plays local files, not URLs"));
    }
    let path = Path::new(path);
    // Opening one of these can already reach the network, with the person's
    // credentials. Only Windows paths have prefixes.
    if let Some(Component::Prefix(prefix)) = path.components().next()
        && !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
    {
        return Err(error("not a path on a local disk"));
    }
    // Asked before opening, because opening a device or a pipe can do
    // something, and again of what was opened, because it may have changed.
    let regular = |m: std::fs::Metadata| m.is_file();
    let io = |e: std::io::Error| VideoError::Source(e.to_string());
    if !regular(std::fs::metadata(path).map_err(io)?) {
        return Err(error("not a regular file"));
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Without O_NONBLOCK, opening a pipe put there since would wait for a
        // writer. It has no effect on a regular file.
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    let file = options.open(path).map_err(io)?;
    if !regular(file.metadata().map_err(io)?) {
        return Err(error("not a regular file"));
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> std::ffi::CString {
        std::ffi::CString::new(s).unwrap()
    }

    #[test]
    fn a_url_opens_its_file_once() {
        let stream = LocalStream::default();
        let url = c(&stream.offer(tempfile::tempfile().unwrap()));
        assert!(stream.take(&c("rinchuntrusted://99")).is_none());
        assert!(stream.take(&url).is_some());
        assert!(stream.take(&url).is_none(), "taken");
    }

    #[test]
    fn a_new_file_makes_the_old_url_useless() {
        let stream = LocalStream::default();
        let old = c(&stream.offer(tempfile::tempfile().unwrap()));
        let new = c(&stream.offer(tempfile::tempfile().unwrap()));
        assert!(stream.take(&old).is_none());
        assert!(stream.take(&new).is_some());
    }

    #[test]
    fn a_withdrawn_file_is_not_opened() {
        let stream = LocalStream::default();
        let url = c(&stream.offer(tempfile::tempfile().unwrap()));
        stream.withdraw();
        assert!(stream.take(&url).is_none());
    }

    #[test]
    fn the_callbacks_read_seek_and_close_the_file() {
        use std::io::Write;
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(b"0123456789").unwrap();
        let stream = LocalStream::default();
        let url = c(&stream.offer(file));
        let mut info = MpvStreamCbInfo {
            cookie: std::ptr::null_mut(),
            read_fn: None,
            seek_fn: None,
            size_fn: None,
            close_fn: None,
            cancel_fn: None,
        };
        let mut buffer = [0u8; 4];
        // SAFETY: called as mpv calls them.
        unsafe {
            let data = (&raw const stream).cast_mut().cast();
            assert_eq!(
                LocalStream::open(data, url.as_ptr().cast_mut(), &mut info),
                0
            );
            assert_eq!(size(info.cookie), 10);
            assert_eq!(seek(info.cookie, 7), 7);
            assert_eq!(read(info.cookie, buffer.as_mut_ptr().cast(), 4), 3);
            assert_eq!(&buffer[..3], b"789");
            assert_eq!(read(info.cookie, buffer.as_mut_ptr().cast(), 4), 0, "end");
            assert!(seek(info.cookie, -1) < 0);
            close(info.cookie);
            assert_eq!(
                LocalStream::open(data, url.as_ptr().cast_mut(), &mut info),
                MPV_ERROR_LOADING_FAILED
            );
        }
    }

    #[test]
    fn only_a_regular_file_is_opened() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("video.mp4");
        std::fs::write(&file, b"x").unwrap();
        let file = file.to_str().unwrap();
        assert!(open_regular_file(file).is_ok(), "control");
        for source in [
            dir.path().to_str().unwrap(),
            &format!("{file}.missing"),
            &format!("file://{file}"),
            "http://127.0.0.1/video.mp4",
            "edl://video.mp4",
            "av://lavfi:testsrc",
            "fd://0",
            "-",
            "",
        ] {
            assert!(open_regular_file(source).is_err(), "{source}");
        }
        assert!(open_regular_file("a\0b").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_or_a_device_is_refused_without_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let pipe = dir.path().join("pipe");
        let name = c(pipe.to_str().unwrap());
        // SAFETY: a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(open_regular_file(pipe.to_str().unwrap()).is_err());
        assert!(open_regular_file("/dev/zero").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn network_and_device_paths_are_refused() {
        for path in [
            r"\\server\share\video.mp4",
            r"\\?\UNC\server\share\video.mp4",
            r"\\.\pipe\x",
            r"\\?\GLOBALROOT\Device\x",
            "//server/share/video.mp4",
        ] {
            let error = open_regular_file(path).unwrap_err();
            assert!(error.to_string().contains("local disk"), "{path}: {error}");
        }
    }
}
