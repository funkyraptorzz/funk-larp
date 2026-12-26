//! SteelSeries Sonar's real output. Sonar is Windows' default output as a
//! virtual device that always says it is headphones, and passes the sound on
//! to the device chosen in its own window. Its web service on this computer
//! names that device: `coreProps.json` of SteelSeries GG has GG's address,
//! GG's `/subApps` has Sonar's. By r1vage, from
//! StuartVoid/dualsense-ps5-compatibility 1.2.3 (its pull request 4,
//! GPL-3.0-or-later).
//!
//! SteelSeries does not document the service: whatever is missing or
//! unexpected here gives `None`. Only 127.0.0.1 is ever asked, and nothing is
//! sent but the question.

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Networking::WinHttp::{
    SECURITY_FLAG_IGNORE_CERT_CN_INVALID, SECURITY_FLAG_IGNORE_CERT_DATE_INVALID, SECURITY_FLAG_IGNORE_CERT_WRONG_USAGE,
    SECURITY_FLAG_IGNORE_UNKNOWN_CA, WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_OPTION_SECURITY_FLAGS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData,
    WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
};
use windows_sys::w;

const TIMEOUT_MS: i32 = 1000;
/// The most that is read of an answer (GG's `/subApps` is about 2 KB).
const MOST: usize = 256 * 1024;
/// How long a lookup that failed waits before GG is asked again (GG not running, or not answering).
const RETRY: Duration = Duration::from_secs(30);

/// Which of Sonar's channels an output of this name is; `None`: it is not Sonar's.
pub(super) fn channel(name: &str) -> Option<&'static str> {
    const SONAR: &str = "steelseries sonar - ";
    let name = name.to_lowercase();
    let rest = &name[name.find(SONAR)? + SONAR.len()..];
    Some(["chat", "media", "aux"].into_iter().find(|channel| rest.starts_with(channel)).unwrap_or("game"))
}

/// Sonar's port, kept between questions, and when a lookup that failed may be tried again.
#[derive(Default)]
pub(super) struct Lookup {
    port: Option<u16>,
    again: Option<Instant>,
}

impl Lookup {
    /// The id of the device that Sonar plays `channel` on.
    pub(super) fn device(&mut self, channel: &str) -> Option<String> {
        if self.port.is_none() {
            let now = Instant::now();
            if !may_look(self.again, now) {
                return None;
            }
            self.port = find();
            self.again = self.port.is_none().then(|| now + RETRY);
        }
        let port = self.port?;
        let answers = get(port, false, "/mode").and_then(|mode| Some((mode, get(port, false, "/classicRedirections")?)));
        let Some((mode, redirections)) = answers else {
            // (GG began anew, perhaps on another port: looked up again next time.)
            self.port = None;
            return None;
        };
        // (Its other mode, for streamers, has lists of its own, which are not followed.)
        if mode.trim() == "\"classic\"" { redirected(&redirections, channel) } else { None }
    }
}

/// Whether GG may be looked up now: never failed, or `RETRY` has passed since it did.
fn may_look(retry_at: Option<Instant>, now: Instant) -> bool {
    retry_at.is_none_or(|at| now >= at)
}

fn find() -> Option<u16> {
    let folder = std::env::var_os("ProgramData")?;
    let props = std::path::Path::new(&folder).join(r"SteelSeries\SteelSeries Engine 3\coreProps.json");
    let props = std::fs::read_to_string(props).ok()?;
    let apps = get(local_port(string(&props, "ggEncryptedAddress")?)?, true, "/subApps")?;
    let sonar = &apps[apps.find("\"sonar\"")?..];
    local_port(string(sonar, "webServerAddress")?.strip_prefix("http://")?)
}

/// The port of an address on this computer; no other address is ever asked.
fn local_port(address: &str) -> Option<u16> {
    address.strip_prefix("127.0.0.1:")?.trim_end_matches('/').parse().ok()
}

/// The device of `channel` in Sonar's `/classicRedirections`: `[{"id":"game","deviceId":"{0.0.0...}.{...}",...},...]`.
/// The ids have braces of their own, so entries are told apart by their `"id"` key.
fn redirected(json: &str, channel: &str) -> Option<String> {
    let entry = json.split("\"id\"").skip(1).find(|e| value(e) == Some(channel))?;
    string(entry, "deviceId").filter(|id| !id.is_empty()).map(str::to_owned)
}

/// The first string under `key`. Enough for these answers, whose strings hold no escapes.
fn string<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let key = format!("\"{key}\"");
    value(&json[json.find(&key)? + key.len()..])
}

/// The string after a key: `: "value"`.
fn value(rest: &str) -> Option<&str> {
    rest.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?.split('"').next()
}

struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> Option<Self> {
        (!handle.is_null()).then_some(Self(handle))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a WinHTTP handle of ours, closed once.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// `GET` from 127.0.0.1; `None` unless it answers 200 with text.
fn get(port: u16, tls: bool, path: &str) -> Option<String> {
    let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
    // SAFETY: WinHTTP calls with handles and buffers of ours, which outlive them.
    unsafe {
        let session = Handle::new(WinHttpOpen(w!("Fidelity"), WINHTTP_ACCESS_TYPE_NO_PROXY, null(), null(), 0))?;
        WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS);
        let connection = Handle::new(WinHttpConnect(session.0, w!("127.0.0.1"), port, 0))?;
        let flags = if tls { WINHTTP_FLAG_SECURE } else { 0 };
        let request =
            Handle::new(WinHttpOpenRequest(connection.0, w!("GET"), path.as_ptr(), null(), null(), null(), flags))?;
        // No redirect may lead off this computer.
        let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        if WinHttpSetOption(request.0, WINHTTP_OPTION_REDIRECT_POLICY, (&raw const never).cast(), 4) == 0 {
            return None;
        }
        if tls {
            // GG signs its own certificate; only this computer is asked, and nothing is sent.
            let ignore = SECURITY_FLAG_IGNORE_UNKNOWN_CA
                | SECURITY_FLAG_IGNORE_CERT_CN_INVALID
                | SECURITY_FLAG_IGNORE_CERT_DATE_INVALID
                | SECURITY_FLAG_IGNORE_CERT_WRONG_USAGE;
            if WinHttpSetOption(request.0, WINHTTP_OPTION_SECURITY_FLAGS, (&raw const ignore).cast(), 4) == 0 {
                return None;
            }
        }
        if WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
        {
            return None;
        }
        let (mut status, mut size) = (0u32, 4u32);
        let query = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        if WinHttpQueryHeaders(request.0, query, null(), (&raw mut status).cast(), &mut size, null_mut()) == 0
            || status != 200
        {
            return None;
        }
        let mut body = Vec::new();
        let mut part = [0u8; 4096];
        loop {
            let mut got = 0;
            if WinHttpReadData(request.0, part.as_mut_ptr().cast(), part.len() as u32, &mut got) == 0
                || body.len() > MOST
            {
                return None;
            }
            if got == 0 {
                return String::from_utf8(body).ok();
            }
            body.extend_from_slice(&part[..got as usize]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_by_name() {
        assert_eq!(channel("SteelSeries Sonar - Gaming (SteelSeries Sonar Virtual Audio Device)"), Some("game"));
        assert_eq!(channel("SteelSeries Sonar - Media (SteelSeries Sonar Virtual Audio Device)"), Some("media"));
        assert_eq!(channel("Headphones (4- Arctis Nova 7)"), None);
    }

    #[test]
    fn device_of_a_channel() {
        let json = r#"[{"id":"chat","deviceId":"{0.0.0.00000000}.{aa}","isRunning":true},
            {"id": "game", "deviceId": "{0.0.0.00000000}.{bb}", "isRunning": true},{"id":"aux","deviceId":""}]"#;
        assert_eq!(redirected(json, "game").as_deref(), Some("{0.0.0.00000000}.{bb}"));
        assert_eq!(redirected(json, "chat").as_deref(), Some("{0.0.0.00000000}.{aa}"));
        assert_eq!(redirected(json, "aux"), None);
        assert_eq!(redirected(json, "media"), None);
        assert_eq!(redirected("404 page not found", "game"), None);
    }

    #[test]
    fn a_failed_lookup_waits_30_seconds() {
        let now = Instant::now();
        assert!(may_look(None, now));
        assert!(!may_look(Some(now + RETRY), now));
        assert!(!may_look(Some(now + RETRY), now + RETRY - Duration::from_millis(1)));
        assert!(may_look(Some(now + RETRY), now + RETRY));
    }

    #[test]
    fn only_this_computer_is_asked() {
        assert_eq!(local_port("127.0.0.1:53444"), Some(53444));
        assert_eq!(local_port("192.168.1.2:80"), None);
        assert_eq!(local_port("127.0.0.1:80@example.com"), None);
    }
    /// A service on this computer that answers as Sonar does.
    #[test]
    fn sonar_is_asked_for_its_device() {
        use std::io::{Read, Write};

        let sonar = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = sonar.local_addr().unwrap().port();
        let answers = std::thread::spawn(move || {
            let answer = |mode: &str, redirections: &str| {
                for (path, answer) in [("/mode", mode), ("/classicRedirections", redirections)] {
                    let (mut asked, _) = sonar.accept().unwrap();
                    let mut question = [0u8; 2048];
                    let read = asked.read(&mut question).unwrap();
                    assert!(question[..read].starts_with(format!("GET {path} HTTP/1.1\r\n").as_bytes()));
                    asked.write_all(answer.as_bytes()).unwrap();
                }
            };
            let ok = |text: &str| format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
            let redirections = ok(r#"[{"id":"game","deviceId":"{0.0.0.00000000}.{bb}"}]"#);
            answer(&ok("\"classic\""), &redirections);
            answer(&ok("\"stream\""), &redirections);
            answer(&ok("\"classic\""), "HTTP/1.1 302 Found\r\nLocation: http://example.com/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        });
        let mut lookup = Lookup { port: Some(port), again: None };
        assert_eq!(lookup.device("game").as_deref(), Some("{0.0.0.00000000}.{bb}"));
        assert_eq!(lookup.device("game"), None, "a mode that is not followed");
        assert_eq!(lookup.port, Some(port));
        assert_eq!(lookup.device("game"), None);
        assert_eq!(lookup.port, None, "it is looked up anew");
        answers.join().unwrap();
    }
}
