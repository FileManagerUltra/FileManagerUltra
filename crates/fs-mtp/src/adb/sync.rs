//! The ADB file sync protocol on a "sync:" stream: stat, list, receive and send files.
//!
//! Requests are an id ("STAT", "LIST", "RECV", "SEND", …), a 32-bit length and a path.
//! Version 2 requests ("STA2", "LIS2"), used when the phone offers `stat_v2`/`ls_v2`, carry
//! 64-bit sizes and an error code. File data travels as "DATA" packets of at most 64 KiB,
//! several packed into one stream write. Everything the phone sends is checked: lengths
//! are capped, names validated, and a listing has a limit.

use std::io::{Read, Write};

use fm_vfs::MAX_DIR_ENTRIES;

use super::conn::{AdbError, Channel, Stream};

/// Largest data packet the protocol allows.
pub const DATA_MAX: usize = 64 * 1024;
/// Longest path a request may carry.
pub const PATH_MAX: usize = 1024;
/// Longest name or failure message we accept from the phone.
const TEXT_MAX: usize = 4096;
const S_IFMT: u32 = 0o170_000;
const S_IFDIR: u32 = 0o040_000;
const S_IFREG: u32 = 0o100_000;
const ENOENT: u32 = 2;
const EPERM: u32 = 1;
const EACCES: u32 = 13;

/// A file's type, size and modification time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stat {
    pub mode: u32,
    pub size: u64,
    /// Unix seconds.
    pub mtime: i64,
}

impl Stat {
    pub fn is_dir(&self) -> bool {
        self.mode & S_IFMT == S_IFDIR
    }

    pub fn is_file(&self) -> bool {
        self.mode & S_IFMT == S_IFREG
    }
}

/// One entry of a listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dirent {
    pub name: String,
    pub stat: Stat,
}

/// A sync session on one stream. A cancelled or failed transfer closes the stream (the
/// phone then drops a partly received file); open a new session afterwards. Dropping the
/// session closes its stream too.
pub struct Sync<C: Channel> {
    conn: C,
    stream: Option<Stream>,
    input: Vec<u8>,
    at: usize,
    v2_stat: bool,
    v2_list: bool,
}

fn word(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4)
        .and_then(|s| <[u8; 4]>::try_from(s).ok())
        .map_or(0, u32::from_le_bytes)
}

fn wide(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 8)
        .and_then(|s| <[u8; 8]>::try_from(s).ok())
        .map_or(0, u64::from_le_bytes)
}

/// A name from the phone that can stand in a path.
fn usable(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\0'])
}

fn check_path(path: &str) -> Result<(), AdbError> {
    if path.is_empty() || path.len() > PATH_MAX || path.contains('\0') || !path.starts_with('/') {
        return Err(AdbError::Refused(
            "this path cannot be used on the phone".into(),
        ));
    }
    Ok(())
}

impl<C: Channel> Drop for Sync<C> {
    fn drop(&mut self) {
        self.abandon();
    }
}

impl<C: Channel> Sync<C> {
    pub fn open(mut conn: C) -> Result<Self, AdbError> {
        let v2_stat = conn.has_feature("stat_v2");
        let v2_list = conn.has_feature("ls_v2");
        let stream = conn.open("sync:")?;
        Ok(Self {
            conn,
            stream: Some(stream),
            input: Vec::new(),
            at: 0,
            v2_stat,
            v2_list,
        })
    }

    fn stream(&self) -> Result<Stream, AdbError> {
        self.stream
            .ok_or(AdbError::Protocol("the sync session was closed"))
    }

    /// Close the stream after a failure or cancel.
    fn abandon(&mut self) {
        if let Some(s) = self.stream.take() {
            let _ = self.conn.close(s);
        }
    }

    fn request(&mut self, id: &[u8; 4], path: &str) -> Result<(), AdbError> {
        check_path(path)?;
        let mut req = Vec::with_capacity(8 + path.len());
        req.extend_from_slice(id);
        req.extend_from_slice(&(path.len() as u32).to_le_bytes());
        req.extend_from_slice(path.as_bytes());
        let s = self.stream()?;
        self.conn.write(s, &req)
    }

    /// The next `n` bytes the phone sent on this stream.
    fn take(&mut self, n: usize) -> Result<Vec<u8>, AdbError> {
        while self.input.len() - self.at < n {
            let s = self.stream()?;
            match self.conn.read(s)? {
                Some(more) => {
                    if self.at > 0 {
                        self.input.drain(..self.at);
                        self.at = 0;
                    }
                    self.input.extend_from_slice(&more);
                }
                None => {
                    self.stream = None;
                    return Err(AdbError::Protocol("the phone ended the sync session"));
                }
            }
        }
        let out = self
            .input
            .get(self.at..self.at + n)
            .map(<[u8]>::to_vec)
            .unwrap_or_default();
        self.at += n;
        Ok(out)
    }

    fn text(&mut self, len: u32) -> Result<String, AdbError> {
        let len = len as usize;
        if len > TEXT_MAX {
            return Err(AdbError::Protocol("text too long"));
        }
        let bytes = self.take(len)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// A "FAIL" response: its message.
    fn failure(&mut self, len: u32) -> AdbError {
        match self.text(len) {
            Ok(m) => AdbError::Refused(m),
            Err(e) => e,
        }
    }

    /// Type, size and time of `path`; `None` when it does not exist.
    pub fn stat(&mut self, path: &str) -> Result<Option<Stat>, AdbError> {
        if self.v2_stat {
            self.request(b"STA2", path)?;
            let r = self.take(72)?;
            if r.get(..4) != Some(b"STA2") {
                return Err(AdbError::Protocol("bad stat reply"));
            }
            return match word(&r, 4) {
                0 => Ok(Some(Stat {
                    mode: word(&r, 24),
                    size: wide(&r, 40),
                    mtime: wide(&r, 56) as i64,
                })),
                ENOENT => Ok(None),
                EACCES | EPERM => Err(AdbError::Refused("Permission denied".into())),
                errno => Err(AdbError::Refused(format!("error {errno}"))),
            };
        }
        self.request(b"STAT", path)?;
        let r = self.take(16)?;
        if r.get(..4) != Some(b"STAT") {
            return Err(AdbError::Protocol("bad stat reply"));
        }
        let mode = word(&r, 4);
        Ok((mode != 0).then(|| Stat {
            mode,
            size: u64::from(word(&r, 8)),
            mtime: i64::from(word(&r, 12)),
        }))
    }

    /// The entries of folder `path` (without "." and ".."; unusable names dropped).
    pub fn list(&mut self, path: &str) -> Result<Vec<Dirent>, AdbError> {
        let v2 = self.v2_list;
        self.request(if v2 { b"LIS2" } else { b"LIST" }, path)?;
        let (size, entry, done) = if v2 {
            (76, b"DNT2", b"DONE")
        } else {
            (20, b"DENT", b"DONE")
        };
        let mut out = Vec::new();
        loop {
            let r = self.take(size)?;
            let id = r.get(..4);
            if id == Some(done) {
                return Ok(out);
            }
            if id != Some(entry) {
                return Err(AdbError::Protocol("bad listing reply"));
            }
            let (stat, namelen) = if v2 {
                let stat = Stat {
                    mode: word(&r, 24),
                    size: wide(&r, 40),
                    mtime: wide(&r, 56) as i64,
                };
                (stat, word(&r, 72))
            } else {
                let stat = Stat {
                    mode: word(&r, 4),
                    size: u64::from(word(&r, 8)),
                    mtime: i64::from(word(&r, 12)),
                };
                (stat, word(&r, 16))
            };
            let name = self.text(namelen)?;
            if out.len() >= MAX_DIR_ENTRIES {
                return Err(AdbError::Refused(format!(
                    "folder too large (> {MAX_DIR_ENTRIES} entries)"
                )));
            }
            if usable(&name) {
                out.push(Dirent { name, stat });
            }
        }
    }

    /// Receive file `path` into `sink`; returns its length.
    pub fn recv(
        &mut self,
        path: &str,
        sink: &mut dyn Write,
        cancel: &dyn Fn() -> bool,
    ) -> Result<u64, AdbError> {
        self.request(b"RECV", path)?;
        let mut total = 0u64;
        loop {
            if cancel() {
                self.abandon();
                return Err(AdbError::Cancelled);
            }
            let r = self.take(8)?;
            let len = word(&r, 4);
            match r.get(..4) {
                Some(b"DATA") => {
                    if len as usize > DATA_MAX {
                        self.abandon();
                        return Err(AdbError::Protocol("data packet too large"));
                    }
                    let data = self.take(len as usize)?;
                    if let Err(e) = sink.write_all(&data) {
                        self.abandon();
                        return Err(AdbError::Io(e));
                    }
                    total += u64::from(len);
                }
                Some(b"DONE") => return Ok(total),
                Some(b"FAIL") => return Err(self.failure(len)),
                _ => {
                    self.abandon();
                    return Err(AdbError::Protocol("bad file data"));
                }
            }
        }
    }

    /// Send exactly `len` bytes from `src` as file `path` (`mode` like 0o644, `mtime` in
    /// Unix seconds). On failure or cancel the stream is closed and the phone drops the file.
    pub fn send(
        &mut self,
        path: &str,
        mode: u32,
        mtime: u32,
        len: u64,
        src: &mut dyn Read,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), AdbError> {
        self.request(b"SEND", &format!("{path},{}", S_IFREG | (mode & 0o7777)))?;
        let batch = self.conn.max_payload().max(DATA_MAX + 8);
        let mut out: Vec<u8> = Vec::with_capacity(batch);
        let mut buf = vec![0u8; DATA_MAX];
        let mut sent = 0u64;
        let result = (|| {
            while sent < len {
                if cancel() {
                    return Err(AdbError::Cancelled);
                }
                let want = (len - sent).min(DATA_MAX as u64) as usize;
                let dst = buf.get_mut(..want).ok_or(AdbError::Protocol("buffer"))?;
                let n = match src.read(dst) {
                    Ok(0) => {
                        return Err(AdbError::Io(std::io::Error::new(
                            std::io::ErrorKind::UnexpectedEof,
                            "the file got shorter while it was being copied",
                        )));
                    }
                    Ok(n) => n.min(want),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(AdbError::Io(e)),
                };
                if out.len() + 8 + n > batch {
                    let s = self.stream()?;
                    self.conn.write(s, &out)?;
                    out.clear();
                }
                out.extend_from_slice(b"DATA");
                out.extend_from_slice(&(n as u32).to_le_bytes());
                out.extend_from_slice(buf.get(..n).unwrap_or_default());
                sent += n as u64;
            }
            out.extend_from_slice(b"DONE");
            out.extend_from_slice(&mtime.to_le_bytes());
            let s = self.stream()?;
            self.conn.write(s, &out)?;
            Ok(())
        })();
        if let Err(e) = result {
            self.abandon();
            return Err(e);
        }
        let r = self.take(8)?;
        let n = word(&r, 4);
        match r.get(..4) {
            Some(b"OKAY") => Ok(()),
            Some(b"FAIL") => Err(self.failure(n)),
            _ => {
                self.abandon();
                Err(AdbError::Protocol("bad send reply"))
            }
        }
    }

    /// End the session politely.
    pub fn quit(mut self) -> Result<(), AdbError> {
        if let Some(s) = self.stream {
            let mut req = b"QUIT".to_vec();
            req.extend_from_slice(&0u32.to_le_bytes());
            self.conn.write(s, &req)?;
            self.abandon();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adb::conn::Connection;
    use crate::adb::fake::FakeAdb;
    use crate::adb::key::AdbKey;
    use crate::session::never;
    use std::time::Duration;

    fn connect(phone: &FakeAdb) -> Connection<crate::adb::fake::FakeAdbTransport> {
        let key = AdbKey::session().expect("key");
        Connection::connect(phone.transport(), &key, Duration::from_secs(5)).expect("connect")
    }

    fn pattern(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 31 % 251) as u8).collect()
    }

    #[test]
    fn stat_and_list_in_both_protocol_versions() {
        for v2 in [true, false] {
            let phone = FakeAdb::new();
            phone.protocol_v2(v2);
            phone.add_dir("/sdcard/DCIM");
            phone.add_file("/sdcard/DCIM/a.jpg", &pattern(1000));
            phone.add_file("/sdcard/DCIM/b.mp4", &pattern(70_000));
            phone.add_raw_name("/sdcard/DCIM", "bad/name");
            let mut c = connect(&phone);
            let mut s = Sync::open(&mut c).expect("sync");
            let st = s.stat("/sdcard/DCIM/b.mp4").expect("stat").expect("exists");
            assert!(st.is_file() && st.size == 70_000, "{st:?}");
            assert!(s.stat("/sdcard/DCIM").expect("stat").expect("dir").is_dir());
            assert_eq!(s.stat("/sdcard/nope").expect("stat"), None);
            let mut names: Vec<String> = s
                .list("/sdcard/DCIM")
                .expect("list")
                .into_iter()
                .map(|d| d.name)
                .collect();
            names.sort();
            assert_eq!(names, ["a.jpg", "b.mp4"], "v2={v2}: bad names dropped");
            s.quit().expect("quit");
        }
    }

    #[test]
    fn files_go_both_ways_intact() {
        let phone = FakeAdb::new();
        let data = pattern(3 << 20);
        phone.add_file("/sdcard/big.bin", &data);
        let mut c = connect(&phone);
        let mut s = Sync::open(&mut c).expect("sync");
        let mut got = Vec::new();
        assert_eq!(
            s.recv("/sdcard/big.bin", &mut got, &never).expect("recv"),
            data.len() as u64
        );
        assert_eq!(got, data);
        let up = pattern(2_500_000);
        s.send(
            "/sdcard/Download/new.bin",
            0o644,
            1_700_000_000,
            up.len() as u64,
            &mut up.as_slice(),
            &never,
        )
        .expect("send");
        assert_eq!(
            phone.file("/sdcard/Download/new.bin").as_deref(),
            Some(&up[..])
        );
        assert_eq!(phone.mtime("/sdcard/Download/new.bin"), Some(1_700_000_000));
        let e = s
            .recv("/sdcard/missing", &mut Vec::new(), &never)
            .expect_err("missing");
        assert!(matches!(e, AdbError::Refused(_)));
    }

    #[test]
    fn a_failed_or_cancelled_send_leaves_no_file_and_the_phone_stays_usable() {
        let phone = FakeAdb::new();
        let mut c = connect(&phone);
        {
            let mut s = Sync::open(&mut c).expect("sync");
            let short = pattern(1000);
            let e = s
                .send(
                    "/sdcard/x.bin",
                    0o644,
                    0,
                    5000,
                    &mut short.as_slice(),
                    &never,
                )
                .expect_err("source shorter than announced");
            assert!(matches!(e, AdbError::Io(_)));
        }
        assert_eq!(phone.file("/sdcard/x.bin"), None, "no partial file");
        {
            let mut s = Sync::open(&mut c).expect("sync again");
            let data = pattern(1 << 20);
            let calls = std::cell::Cell::new(0);
            let cancel = || {
                calls.set(calls.get() + 1);
                calls.get() > 3
            };
            let e = s
                .send(
                    "/sdcard/y.bin",
                    0o644,
                    0,
                    data.len() as u64,
                    &mut data.as_slice(),
                    &cancel,
                )
                .expect_err("cancelled");
            assert!(matches!(e, AdbError::Cancelled));
        }
        assert_eq!(phone.file("/sdcard/y.bin"), None);
        let mut s = Sync::open(&mut c).expect("usable after a cancel");
        assert_eq!(s.stat("/sdcard/y.bin").expect("stat"), None);
    }

    #[test]
    fn bad_paths_are_refused_before_anything_is_sent() {
        let phone = FakeAdb::new();
        let mut c = connect(&phone);
        let mut s = Sync::open(&mut c).expect("sync");
        let long = format!("/{}", "a".repeat(PATH_MAX));
        for bad in ["", "relative", "/nul\0here", long.as_str()] {
            assert!(matches!(s.stat(bad), Err(AdbError::Refused(_))), "{bad:?}");
        }
        assert_eq!(phone.sync_requests(), 0);
    }
}
