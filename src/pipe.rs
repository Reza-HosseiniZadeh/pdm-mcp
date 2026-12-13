//! Named-pipe client: connection, length-prefixed JSON frames and deadlines.
//!
//! A frame is a 4-byte little-endian length followed by that many bytes of
//! UTF-8 JSON, exactly as the daemon writes them.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;
use windows_sys::Win32::System::IO::CancelIoEx;

use crate::error::{Error, Result};
use crate::identity::ServerCheck;

/// Largest frame either side accepts.
pub const MAX_FRAME: usize = 1024 * 1024;

const ERROR_FILE_NOT_FOUND: i32 = 2;
const ERROR_PIPE_BUSY: i32 = 231;
const ERROR_OPERATION_ABORTED: i32 = 995;

/// Opens `name` and checks who serves it. `Ok(None)` means no server is
/// listening. Nothing is written before the check has passed.
pub fn connect(name: &str, check: &dyn ServerCheck) -> Result<Option<File>> {
    let started = Instant::now();
    let file = loop {
        // Asking for identification level only stops a program that squats on
        // the pipe name from acting with this user's rights.
        match OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(name)
        {
            Ok(file) => break file,
            Err(e) if e.raw_os_error() == Some(ERROR_FILE_NOT_FOUND) => return Ok(None),
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                if started.elapsed() > Duration::from_secs(5) {
                    return Err(Error::unavailable("the PDM service is busy"));
                }
                thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                return Err(Error::unavailable(format!(
                    "the PDM pipe could not be opened ({e})"
                )))
            }
        }
    };
    check.verify(&file)?;
    Ok(Some(file))
}

pub fn write_frame(out: &mut impl Write, payload: &[u8]) -> io::Result<()> {
    if payload.len() > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "frame too large",
        ));
    }
    out.write_all(&(payload.len() as u32).to_le_bytes())?;
    out.write_all(payload)?;
    out.flush()
}

pub fn read_frame(input: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut len = [0u8; 4];
    input.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame too large",
        ));
    }
    let mut body = vec![0u8; len];
    input.read_exact(&mut body)?;
    Ok(body)
}

/// Runs `op` on the pipe and aborts its blocking I/O when `timeout` passes.
pub fn with_deadline<T>(
    file: &File,
    timeout: Duration,
    op: impl FnOnce(&File) -> io::Result<T>,
) -> Result<T> {
    let handle = file.as_raw_handle() as usize;
    let (finished, watch) = mpsc::channel::<()>();
    let result = thread::scope(|scope| {
        scope.spawn(move || {
            if watch.recv_timeout(timeout) != Err(RecvTimeoutError::Timeout) {
                return;
            }
            // A cancel that lands before the read has started would be lost,
            // so keep cancelling until the caller is done.
            loop {
                // SAFETY: the caller keeps the file open until this thread ends.
                unsafe { CancelIoEx(handle as HANDLE, std::ptr::null()) };
                if watch.recv_timeout(Duration::from_millis(50)) != Err(RecvTimeoutError::Timeout) {
                    return;
                }
            }
        });
        let result = op(file);
        drop(finished);
        result
    });
    result.map_err(|e| {
        if e.raw_os_error() == Some(ERROR_OPERATION_ABORTED) {
            Error::unavailable("PDM did not answer in time")
        } else {
            Error::unavailable(format!("the connection to PDM failed ({})", e.kind()))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn frames_round_trip_with_a_little_endian_prefix() {
        let mut buf = Vec::new();
        write_frame(&mut buf, br#"{"a":1}"#).unwrap();
        assert_eq!(&buf[..4], &[7, 0, 0, 0]);
        assert_eq!(read_frame(&mut Cursor::new(buf)).unwrap(), br#"{"a":1}"#);
    }

    #[test]
    fn oversized_frames_are_refused_on_both_sides() {
        let mut sink = Vec::new();
        assert!(write_frame(&mut sink, &vec![0; MAX_FRAME + 1]).is_err());
        assert!(sink.is_empty());

        let mut header = ((MAX_FRAME + 1) as u32).to_le_bytes().to_vec();
        header.extend_from_slice(b"x");
        assert!(read_frame(&mut Cursor::new(header)).is_err());
    }

    #[test]
    fn a_truncated_frame_is_an_error() {
        let mut data = 10u32.to_le_bytes().to_vec();
        data.extend_from_slice(b"abc");
        assert!(read_frame(&mut Cursor::new(data)).is_err());
        assert!(read_frame(&mut Cursor::new(Vec::new())).is_err());
    }
}
