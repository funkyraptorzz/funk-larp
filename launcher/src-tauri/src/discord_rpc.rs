// SPDX-License-Identifier: GPL-3.0-or-later
//! Lightweight Discord Rich Presence over Discord's local named-pipe IPC, with
//! no extra crates: `\\.\pipe\discord-ipc-0` (then 1..9), the same small
//! frame protocol Discord's own SDK speaks. It shows "Playing GTA VI - FUNK
//! 2.0" with a live session timer while the game runs, and fails silently
//! whenever Discord is not open (or does not answer): no window, no error.

use std::time::{Duration, Instant};

/// The Discord application the presence is attached to. Register an application
/// at discord.com/developers and put its id here; a missing or wrong id simply
/// makes Discord drop the handshake, which this module treats as "not open".
const CLIENT_ID: &str = "0";

/// The named pipes Discord listens on, in order.
const PIPES: u32 = 10;

/// How often the elapsed timer in the presence is refreshed.
const UPDATE_EVERY: Duration = Duration::from_secs(15);
/// How often the loop checks whether the game has closed.
const CHECK_EVERY: Duration = Duration::from_secs(1);

/// The wire opcodes of the IPC protocol.
const OP_HANDSHAKE: i32 = 0;
const OP_FRAME: i32 = 1;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const OPEN_EXISTING: u32 = 3;
const PIPE_READMODE_MESSAGE: u32 = 2;
const INVALID_HANDLE: isize = -1;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *mut core::ffi::c_void,
        disposition: u32,
        flags: u32,
        template: *mut core::ffi::c_void,
    ) -> isize;
    fn WriteFile(
        handle: isize,
        buffer: *const u8,
        size: u32,
        written: *mut u32,
        overlapped: *mut core::ffi::c_void,
    ) -> i32;
    fn ReadFile(
        handle: isize,
        buffer: *mut u8,
        size: u32,
        read: *mut u32,
        overlapped: *mut core::ffi::c_void,
    ) -> i32;
    fn SetNamedPipeHandleState(handle: isize, mode: *mut u32, cc: *mut u32, timeout: *mut u32) -> i32;
    fn CloseHandle(handle: isize) -> i32;
}

/// An open Discord IPC pipe. Closing it (Drop) tells Discord the presence is done.
struct Rpc {
    pipe: isize,
}

impl Rpc {
    fn connect() -> Option<Rpc> {
        for i in 0..PIPES {
            if let Some(rpc) = open_pipe(&format!(r"\\.\pipe\discord-ipc-{i}")) {
                return Some(rpc);
            }
        }
        None
    }

    fn write(&self, opcode: i32, payload: &[u8]) -> bool {
        let frame = frame(opcode, payload);
        let mut written = 0u32;
        // SAFETY: `frame` is valid for its length and `written` is a valid pointer.
        let ok = unsafe {
            WriteFile(
                self.pipe,
                frame.as_ptr(),
                frame.len() as u32,
                &mut written,
                std::ptr::null_mut(),
            )
        };
        ok != 0 && written as usize == frame.len()
    }

    fn read(&self) -> Option<(i32, Vec<u8>)> {
        let mut header = [0u8; 8];
        let mut read = 0u32;
        // SAFETY: `header` is valid for 8 bytes and `read` is a valid pointer.
        let ok = unsafe {
            ReadFile(
                self.pipe,
                header.as_mut_ptr(),
                header.len() as u32,
                &mut read,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || read != 8 {
            return None;
        }
        let opcode = i32::from_le_bytes(header[..4].try_into().ok()?);
        let len = u32::from_le_bytes(header[4..].try_into().ok()?) as usize;
        // A sane cap: presence frames are small, anything bigger is not ours.
        if len > 64 * 1024 {
            return None;
        }
        let mut data = vec![0u8; len];
        let mut got = 0u32;
        if len > 0 {
            // SAFETY: `data` is valid for `len` bytes and `got` is a valid pointer.
            let ok = unsafe {
                ReadFile(
                    self.pipe,
                    data.as_mut_ptr(),
                    len as u32,
                    &mut got,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return None;
            }
        }
        data.truncate(got as usize);
        Some((opcode, data))
    }

    fn set_activity(&self, details: &str, start_unix: u64) -> bool {
        let payload = format!(
            r#"{{"cmd":"SET_ACTIVITY","args":{{"pid":{},"activity":{{"state":"Playing GTA VI - FUNK 2.0","details":"{}","timestamps":{{"start":{}}}}} }},"nonce":"funk-launcher"}}"#,
            std::process::id(),
            json_escape(details),
            start_unix,
        );
        self.write(OP_FRAME, payload.as_bytes())
    }

    fn clear(&self) {
        let payload = format!(
            r#"{{"cmd":"SET_ACTIVITY","args":{{"pid":{},"activity":null}},"nonce":"funk-launcher"}}"#,
            std::process::id()
        );
        let _ = self.write(OP_FRAME, payload.as_bytes());
    }
}

impl Drop for Rpc {
    fn drop(&mut self) {
        if self.pipe != INVALID_HANDLE && self.pipe != 0 {
            // SAFETY: the handle came from CreateFileW and is owned here.
            unsafe { CloseHandle(self.pipe) };
        }
    }
}

/// A frame on the wire: opcode (i32 LE), length (u32 LE), then that many bytes.
fn frame(opcode: i32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&(opcode as u32).to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

fn open_pipe(name: &str) -> Option<Rpc> {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: `wide` is NUL-terminated; all other arguments are values or null.
    let pipe = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if pipe == INVALID_HANDLE || pipe == 0 {
        return None;
    }
    let rpc = Rpc { pipe };
    // Message mode, so a read is one frame, not a byte stream.
    let mut mode = PIPE_READMODE_MESSAGE;
    // SAFETY: `mode` is a valid pointer; the handle is valid.
    unsafe {
        SetNamedPipeHandleState(pipe, &mut mode, std::ptr::null_mut(), std::ptr::null_mut());
    }
    let handshake = format!(r#"{{"v":1,"client_id":"{CLIENT_ID}"}}"#);
    if !rpc.write(OP_HANDSHAKE, handshake.as_bytes()) {
        return None;
    }
    // Discord answers the handshake with a frame (DISPATCH READY, or ERROR). A
    // reply of any kind means it is listening; a missing reply means it closed.
    match rpc.read() {
        Some((opcode, _)) if opcode == OP_FRAME => Some(rpc),
        _ => None,
    }
}

/// `HH:MM:SS` for the elapsed session timer.
fn format_elapsed(total: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        total / 3600,
        (total % 3600) / 60,
        total % 60
    )
}

/// The few characters JSON needs escaped inside a double-quoted string.
fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Runs Rich Presence until `stopped` returns true, then clears it. Blocks the
/// calling thread; meant to be spawned. Returns silently if Discord is not open.
pub fn run_until(stopped: impl Fn() -> bool) {
    let Some(rpc) = Rpc::connect() else {
        return;
    };
    let start = Instant::now();
    let start_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut last = start.checked_sub(UPDATE_EVERY).unwrap_or(start);
    while !stopped() {
        if last.elapsed() >= UPDATE_EVERY {
            if !rpc.set_activity(&format!("Session: {}", format_elapsed(start.elapsed().as_secs())), start_unix) {
                break;
            }
            last = Instant::now();
        }
        std::thread::sleep(CHECK_EVERY);
    }
    rpc.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_timer_is_hours_minutes_seconds() {
        assert_eq!(format_elapsed(0), "00:00:00");
        assert_eq!(format_elapsed(59), "00:00:59");
        assert_eq!(format_elapsed(60), "00:01:00");
        assert_eq!(format_elapsed(3661), "01:01:01");
        assert_eq!(format_elapsed(100_000), "27:46:40");
    }

    #[test]
    fn frames_are_opcode_length_payload() {
        assert_eq!(frame(0, b"hi"), [0, 0, 0, 0, 2, 0, 0, 0, b'h', b'i']);
        assert_eq!(frame(1, b""), [1, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn json_strings_are_escaped_for_an_activity() {
        assert_eq!(json_escape("Session: 00:12:34"), "Session: 00:12:34");
        assert_eq!(json_escape("a\"b\\c"), "a\\\"b\\\\c");
        assert_eq!(json_escape("a\nb"), "a\\nb");
    }
}
