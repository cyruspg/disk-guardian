//! Removing the lock of a drive, and making it usable again.
//!
//! - Self-encrypting drives (TCG Opal and relatives): the PSID printed on the label resets
//!   the drive to its factory state. It throws its key away, so all data is lost.
//! - Write protection by the system (disk attribute): is cleared.
//! - BitLocker without its key: only deleting everything and formatting is left.
//!
//! Nothing here gets at the data of a drive without its PSID.
//!
//! As in erase.rs the drive is identified again through the handle that gets the command,
//! and once more before it is formatted: a drive that was unlocked may come back as
//! another disk.

use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::flashtest::{finish, update};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lock {
    Psid,
    Readonly,
    Bitlocker,
}

impl Lock {
    pub fn parse(s: &str) -> Option<Lock> {
        Some(match s {
            "psid" => Lock::Psid,
            "readonly" => Lock::Readonly,
            "bitlocker" => Lock::Bitlocker,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Lock::Psid => "psid",
            Lock::Readonly => "readonly",
            Lock::Bitlocker => "bitlocker",
        }
    }

    /// The lock can go while the data stays.
    pub fn can_keep(self) -> bool {
        matches!(self, Lock::Readonly)
    }
}

pub struct Job {
    pub dev: String,
    /// Windows disk number
    pub disk: Option<u32>,
    pub total: u64,
    pub lock: Lock,
    /// only remove the lock; false: delete everything and format
    pub keep: bool,
    /// PSID
    pub secret: String,
    pub fs: String,
    pub removable: bool,
}

pub const FILE_SYSTEMS: &[&str] = if cfg!(windows) { &["ntfs", "exfat"] } else { &["ext4", "exfat"] };

// ------------------------------------------------------------------ commands to the drive

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Dir {
    /// a command that moves no data; no code issues one now
    #[allow(dead_code)]
    None,
    In,
    Out,
}

/// The registers of a 28 bit ATA command.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ata {
    pub command: u8,
    pub features: u8,
    pub count: u8,
    pub lba: [u8; 3],
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fail {
    /// the drive said no
    Drive,
    /// the command did not get to it (system, driver or USB case)
    System(String),
}

pub trait Port {
    fn ata(&mut self, c: Ata, dir: Dir, buf: &mut [u8], secs: u32) -> Result<(), Fail>;
    /// Security protocol (TCG) data from or to the drive.
    fn trusted(&mut self, send: bool, protocol: u8, specific: u16, buf: &mut [u8]) -> Result<(), Fail>;
}

const IDENTIFY: u8 = 0xEC;
pub const TRUSTED_RECEIVE: u8 = 0x5C;
pub const TRUSTED_SEND: u8 = 0x5E;

/// ATA PASS-THROUGH of the SCSI / ATA translation, as USB cases and Linux understand it.
pub fn sat_cdb(c: Ata, dir: Dir, short: bool) -> Vec<u8> {
    // non-data, PIO in, PIO out; the length is the sector count, in blocks
    let (protocol, flags) = match dir {
        Dir::None => (3 << 1, 0),
        Dir::In => (4 << 1, 0x0E),
        Dir::Out => (5 << 1, 0x06),
    };
    if short {
        vec![0xA1, protocol, flags, c.features, c.count, c.lba[0], c.lba[1], c.lba[2], 0, c.command, 0, 0]
    } else {
        vec![0x85, protocol, flags, 0, c.features, 0, c.count, 0, c.lba[0], 0, c.lba[1], 0, c.lba[2], 0, c.command, 0]
    }
}

/// SECURITY PROTOCOL IN / OUT.
pub fn protocol_cdb(send: bool, protocol: u8, specific: u16, len: usize) -> [u8; 12] {
    let (s, l) = (specific.to_be_bytes(), (len as u32).to_be_bytes());
    [if send { 0xB5 } else { 0xA2 }, protocol, s[0], s[1], 0, 0, l[0], l[1], l[2], l[3], 0, 0]
}

/// The same as an ATA command.
pub fn trusted_ata(send: bool, protocol: u8, specific: u16, len: usize) -> Ata {
    let s = specific.to_le_bytes();
    Ata { command: if send { TRUSTED_SEND } else { TRUSTED_RECEIVE }, features: protocol, count: (len / 512) as u8, lba: [0, s[0], s[1]] }
}

/// SCSI status and sense data of a finished pass-through command.
pub fn sense_result(status: u8, sense: &[u8]) -> Result<(), Fail> {
    let (key, asc) = match sense.first().map(|b| b & 0x7F) {
        Some(0x72 | 0x73) => (sense[1] & 0xF, sense[2]),
        Some(0x70 | 0x71) => (sense[2] & 0xF, sense[12]),
        _ => (0, 0),
    };
    match (status, key) {
        (0, _) | (2, 1) => Ok(()),
        // the USB case does not know the command
        (2, 5) if matches!(asc, 0x20 | 0x24) => Err(Fail::System("no_passthrough".into())),
        (2, _) => Err(Fail::Drive),
        (s, _) => Err(Fail::System(format!("SCSI status {s:#04x}"))),
    }
}

/// Word 48 of the identify data: the drive knows the TRUSTED commands (needed to reach a
/// self-encrypting drive over SATA / USB).
fn supports_trusted(p: &mut dyn Port) -> bool {
    let mut b = [0u8; 512];
    if p.ata(Ata { command: IDENTIFY, count: 1, ..Ata::default() }, Dir::In, &mut b, 15).is_err() {
        return false;
    }
    u16::from_le_bytes([b[96], b[97]]) & 0xC001 == 0x4001
}

// ------------------------------------------------------------------ self-encrypting drives

/// What a drive says about itself in the TCG "level 0 discovery".
#[derive(Debug, Clone, PartialEq)]
pub struct Tcg {
    pub kind: &'static str,
    pub com_id: u16,
    pub enabled: bool,
    pub locked: bool,
}

fn be(b: &[u8], at: usize, n: usize) -> u64 {
    b.get(at..at + n).map_or(0, |s| s.iter().fold(0, |a, &x| a << 8 | u64::from(x)))
}

fn parse_discovery(b: &[u8]) -> Option<Tcg> {
    let end = (be(b, 0, 4) as usize + 4).min(b.len());
    let (mut at, mut found, mut enabled, mut locked) = (48, None, false, false);
    while at + 4 <= end {
        let (code, len) = (be(b, at, 2) as u16, b[at + 3] as usize);
        let kind = match code {
            0x0002 => {
                let f = b.get(at + 4).copied().unwrap_or(0);
                (enabled, locked) = (f & 2 != 0, f & 4 != 0);
                None
            }
            0x0100 => Some("enterprise"),
            0x0200 => Some("opal1"),
            0x0203 => Some("opal2"),
            0x0301 => Some("opalite"),
            0x0302 | 0x0303 => Some("pyrite"),
            0x0304 => Some("ruby"),
            _ => None,
        };
        if let Some(k) = kind.filter(|_| len >= 4) {
            found = Some((k, be(b, at + 4, 2) as u16));
        }
        at += 4 + len;
    }
    let (kind, com_id) = found?;
    Some(Tcg { kind, com_id, enabled, locked })
}

/// Only reads.
pub fn discovery(p: &mut dyn Port) -> Option<Tcg> {
    let mut b = vec![0u8; 2048];
    p.trusted(false, 1, 1, &mut b).ok()?;
    parse_discovery(&b)
}

const CALL: u8 = 0xF8;
const END_OF_DATA: u8 = 0xF9;
const END_OF_SESSION: u8 = 0xFA;
const START_LIST: u8 = 0xF0;
const END_LIST: u8 = 0xF1;
const START_NAME: u8 = 0xF2;
const END_NAME: u8 = 0xF3;
const SESSION_MANAGER: [u8; 8] = [0, 0, 0, 0, 0, 0, 0, 0xFF];
const START_SESSION: [u8; 8] = [0, 0, 0, 0, 0, 0, 0xFF, 2];
const ADMIN_SP: [u8; 8] = [0, 0, 2, 5, 0, 0, 0, 1];
const PSID_AUTHORITY: [u8; 8] = [0, 0, 0, 9, 0, 1, 0xFF, 1];
const REVERT: [u8; 8] = [0, 0, 0, 6, 0, 0, 2, 2];
const HOST_SESSION: u8 = 0x69;

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(u64),
    Bytes(Vec<u8>),
    Control(u8),
}

fn put_bytes(out: &mut Vec<u8>, b: &[u8]) {
    if b.len() < 16 {
        out.push(0xA0 | b.len() as u8);
    } else {
        out.extend([0xD0 | (b.len() >> 8) as u8 & 7, b.len() as u8]);
    }
    out.extend(b);
}

fn tokens(b: &[u8]) -> Option<Vec<Token>> {
    let (mut out, mut at) = (Vec::new(), 0);
    while at < b.len() {
        let c = b[at];
        let (head, len, bytes) = match c {
            0..=0x3F => {
                out.push(Token::Number(c.into()));
                at += 1;
                continue;
            }
            0x80..=0xBF => (1, usize::from(c & 0xF), c & 0x20 != 0),
            0xC0..=0xDF => (2, usize::from(c & 7) << 8 | usize::from(*b.get(at + 1)?), c & 0x10 != 0),
            0xE0..=0xE3 => (4, be(b, at + 1, 3) as usize, c & 2 != 0),
            0xF0..=0xFE => {
                out.push(Token::Control(c));
                at += 1;
                continue;
            }
            0xFF => {
                at += 1;
                continue;
            }
            _ => return None, // negative numbers and reserved codes: not in these answers
        };
        let v = b.get(at + head..at + head + len)?;
        out.push(if bytes { Token::Bytes(v.to_vec()) } else if len <= 8 { Token::Number(be(v, 0, len)) } else { return None });
        at += head + len;
    }
    Some(out)
}

/// ComPacket, packet and subpacket around a method call.
fn packet(com_id: u16, tsn: u32, hsn: u32, payload: &[u8]) -> Vec<u8> {
    let mut data = payload.to_vec();
    data.extend([END_OF_DATA, START_LIST, 0, 0, 0, END_LIST]);
    let used = data.len();
    data.resize(used.next_multiple_of(4), 0);
    let mut b = vec![0u8; 56];
    b[4..6].copy_from_slice(&com_id.to_be_bytes());
    b[16..20].copy_from_slice(&(data.len() as u32 + 36).to_be_bytes());
    b[20..24].copy_from_slice(&tsn.to_be_bytes());
    b[24..28].copy_from_slice(&hsn.to_be_bytes());
    b[40..44].copy_from_slice(&(data.len() as u32 + 12).to_be_bytes());
    b[52..56].copy_from_slice(&(used as u32).to_be_bytes());
    b.extend(data);
    b.resize(b.len().next_multiple_of(512), 0);
    b
}

fn exchange(p: &mut dyn Port, com_id: u16, mut msg: Vec<u8>, limit: Duration) -> Result<Vec<Token>, String> {
    let text = |e| match e {
        Fail::Drive => "refused".to_string(),
        Fail::System(s) => s,
    };
    p.trusted(true, 1, com_id, &mut msg).map_err(text)?;
    let started = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(30));
        let mut b = vec![0u8; 2048];
        p.trusted(false, 1, com_id, &mut b).map_err(text)?;
        let len = be(&b, 52, 4) as usize;
        if be(&b, 16, 4) > 0 && len > 0 {
            return b.get(56..56 + len).and_then(tokens).ok_or_else(|| "bad_answer".into());
        }
        if started.elapsed() > limit {
            return Err("no_answer".into());
        }
    }
}

/// The status list at the end of an answer.
fn method_status(t: &[Token]) -> Result<(), String> {
    use Token::{Control, Number};
    if t.first() == Some(&Control(END_OF_SESSION)) {
        return Ok(());
    }
    let status = match t {
        [.., Control(START_LIST), Number(s), Number(_), Number(_), Control(END_LIST)] => *s,
        _ => return Err("bad_answer".into()),
    };
    match status {
        0 => Ok(()),
        1 => Err("wrong_psid".into()),
        // SP busy, no sessions left, too many tries
        3 | 7 | 0x12 => Err("power_cycle".into()),
        s => Err(format!("refused {s:#x}")),
    }
}

/// As printed: 32 letters and digits, sometimes with dashes or blanks between them.
fn clean_psid(s: &str) -> Result<String, String> {
    let s: String = s.chars().filter(|c| !c.is_whitespace() && *c != '-').collect::<String>().to_uppercase();
    if s.len() == 32 && s.bytes().all(|b| b.is_ascii_alphanumeric()) { Ok(s) } else { Err("bad_psid".into()) }
}

fn psid_revert(p: &mut dyn Port, secret: &str, st: &Mutex<Value>) -> Result<(), String> {
    let psid = clean_psid(secret)?;
    let tcg = discovery(p).ok_or("no_psid")?;
    if tcg.kind == "enterprise" || tcg.com_id == 0 {
        return Err("no_psid".into());
    }
    let mut m = vec![CALL];
    put_bytes(&mut m, &SESSION_MANAGER);
    put_bytes(&mut m, &START_SESSION);
    m.extend([START_LIST, 0x81, HOST_SESSION]);
    put_bytes(&mut m, &ADMIN_SP);
    m.extend([1, START_NAME, 0]); // read and write; 0 = HostChallenge
    put_bytes(&mut m, psid.as_bytes());
    m.extend([END_NAME, START_NAME, 3]); // 3 = HostSigningAuthority
    put_bytes(&mut m, &PSID_AUTHORITY);
    m.extend([END_NAME, END_LIST]);
    let t = exchange(p, tcg.com_id, packet(tcg.com_id, 0, 0, &m), Duration::from_secs(30))?;
    method_status(&t)?;
    let (Some(Token::Number(hsn)), Some(Token::Number(tsn))) = (t.get(4), t.get(5)) else { return Err("bad_answer".into()) };
    if *hsn != u64::from(HOST_SESSION) {
        return Err("bad_answer".into());
    }
    let mut m = vec![CALL];
    put_bytes(&mut m, &ADMIN_SP);
    put_bytes(&mut m, &REVERT);
    m.extend([START_LIST, END_LIST]);
    update(st, json!({"started_erase": true}));
    let r = exchange(p, tcg.com_id, packet(tcg.com_id, *tsn as u32, *hsn as u32, &m), Duration::from_secs(180))
        .and_then(|t| method_status(&t));
    // the drive ends the session itself, and its answer may get lost on the way
    match (r, discovery(p)) {
        (Ok(()), _) => Ok(()),
        (Err(e), Some(now)) if matches!(e.as_str(), "no_answer" | "bad_answer") && tcg.enabled && !now.enabled => Ok(()),
        (Err(e), _) => Err(e),
    }
}

// ------------------------------------------------------------------ the whole job

/// `started_erase` in the state: from then on data may be gone.
pub fn unlock(job: &Job, st: &Mutex<Value>) {
    let r = run(job, st);
    update(st, json!({"phase": Value::Null}));
    finish(st, r.unwrap_or_else(|e| json!({"error": e})));
}

fn run(job: &Job, st: &Mutex<Value>) -> Result<Value, String> {
    if job.keep && !job.lock.can_keep() || !job.keep && !FILE_SYSTEMS.contains(&job.fs.as_str()) {
        return Err("unsupported".into());
    }
    if !job.keep {
        sys::can_format(&job.fs)?; // before anything is deleted
    }
    let (who, size) = sys::identity(job).ok_or("no_identify")?;
    if size != Some(job.total) {
        return Err("another_drive".into());
    }
    update(st, json!({"phase": "unlock"}));
    let erased = match job.lock {
        Lock::Psid => {
            let mut port = sys::open(job)?;
            let r = psid_revert(&mut port, &job.secret, st);
            drop(port);
            r?;
            sys::changed(job);
            crate::surface::reread_partitions(&job.dev, job.disk);
            true
        }
        Lock::Readonly => {
            sys::clear_readonly(job)?;
            false
        }
        Lock::Bitlocker => false,
    };
    if job.keep {
        return Ok(json!({"verdict": "unlocked"}));
    }
    update(st, json!({"phase": "format", "started_erase": true}));
    // the drive may be away for a moment, or the system still busy with it
    let started = Instant::now();
    let same = loop {
        match sys::identity(job) {
            Some((w, Some(s))) if w == who && s == job.total => break true,
            _ if started.elapsed() > Duration::from_secs(90) => break false,
            _ => {
                std::thread::sleep(Duration::from_millis(500));
                sys::changed(job);
            }
        }
    };
    let formatted = if same { sys::format(job) } else { Err("reconnect".into()) };
    match formatted {
        Ok(()) => Ok(json!({"verdict": "formatted", "fs": job.fs, "erased": erased})),
        // the lock is gone all the same
        Err(e) if job.lock != Lock::Bitlocker => Ok(json!({"verdict": "unlocked", "format_error": e, "erased": erased})),
        Err(e) => Err(e),
    }
}

/// The file systems this computer can format with.
pub fn file_systems() -> Vec<&'static str> {
    FILE_SYSTEMS.iter().copied().filter(|f| sys::can_format(f).is_ok()).collect()
}

/// Discovery for the collector: {"kind", "enabled", "locked", "psid"} or null. A SATA
/// drive is only asked when it says that it knows the command.
pub fn check(dev: &str, disk: Option<u32>, nvme: bool) -> Value {
    let found = sys::open_read(dev, disk).and_then(|mut p| if nvme || supports_trusted(&mut p) { discovery(&mut p) } else { None });
    found.map_or(Value::Null, |t| json!({"kind": t.kind, "enabled": t.enabled, "locked": t.locked, "psid": t.kind != "enterprise" && t.com_id != 0}))
}

/// `disk-guardian --lock-check <disk number or /dev/sdX>` (as administrator): what the
/// drive says about a self-encrypting lock. Only asks.
pub fn report(dev: &str) -> Value {
    let started = Instant::now();
    let Some(mut p) = sys::open_read(dev, dev.parse().ok()) else { return json!({"error": "cannot be opened"}) };
    let trusted = dev.contains("nvme") || supports_trusted(&mut p);
    let tcg = if trusted { discovery(&mut p).map(|t| format!("{t:?}")) } else { None };
    json!({"trusted": trusted, "tcg": tcg, "seconds": started.elapsed().as_secs_f64()})
}

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::windisk::RawDisk;

    pub struct WinPort {
        disk: RawDisk,
        short: Option<bool>,
        _lock: Option<crate::windisk::VolumeLock>,
    }

    impl WinPort {
        fn sat(&mut self, c: Ata, dir: Dir, buf: &mut [u8], secs: u32, short: bool) -> Result<(), Fail> {
            let (status, sense) = self.disk.scsi(&sat_cdb(c, dir, short), dir, buf, secs).map_err(|e| Fail::System(format!("Windows error {e}")))?;
            sense_result(status, &sense)
        }
    }

    impl Port for WinPort {
        fn ata(&mut self, c: Ata, dir: Dir, buf: &mut [u8], secs: u32) -> Result<(), Fail> {
            if matches!(self.disk.bus.as_str(), "SATA" | "ATA") {
                return match self.disk.ata(c, dir, buf, secs) {
                    Ok(status) if status & 1 == 0 => Ok(()),
                    Ok(_) => Err(Fail::Drive),
                    Err(e) => Err(Fail::System(format!("Windows error {e}"))),
                };
            }
            if let Some(short) = self.short {
                return self.sat(c, dir, buf, secs, short);
            }
            // some USB cases only know the short form; found out with a command that only asks
            let mut id = [0u8; 512];
            let ask = Ata { command: IDENTIFY, count: 1, ..Ata::default() };
            let short = [false, true].into_iter().find(|s| self.sat(ask, Dir::In, &mut id, 15, *s).is_ok() && id.iter().any(|b| *b != 0))
                .ok_or_else(|| Fail::System("no_passthrough".into()))?;
            self.short = Some(short);
            self.sat(c, dir, buf, secs, short)
        }

        fn trusted(&mut self, send: bool, protocol: u8, specific: u16, buf: &mut [u8]) -> Result<(), Fail> {
            let dir = if send { Dir::Out } else { Dir::In };
            if self.disk.bus != "NVMe" {
                match self.ata(trusted_ata(send, protocol, specific, buf.len()), dir, buf, 30) {
                    Err(Fail::System(_)) => {}
                    r => return r,
                }
            }
            let cdb = protocol_cdb(send, protocol, specific, buf.len());
            let (status, sense) = self.disk.scsi(&cdb, dir, buf, 30).map_err(|e| Fail::System(format!("Windows error {e}")))?;
            sense_result(status, &sense)
        }
    }

    pub fn open(job: &Job) -> Result<WinPort, String> {
        let n = target(job)?;
        let lock = crate::flashtest::lock_with_retry(n)?;
        Ok(WinPort { disk: RawDisk::open(n).ok_or("no_identify")?, short: None, _lock: Some(lock) })
    }

    pub fn open_read(_: &str, disk: Option<u32>) -> Option<WinPort> {
        Some(WinPort { disk: RawDisk::open(disk?)?, short: None, _lock: None })
    }

    /// Asked again right before every step that changes something.
    fn target(job: &Job) -> Result<u32, String> {
        let n = job.disk.ok_or("unsupported")?;
        if crate::windisk::boot_disks().map_or(true, |b| b.contains(&n)) {
            return Err("boot".into());
        }
        Ok(n)
    }

    pub fn identity(job: &Job) -> Option<(String, Option<u64>)> {
        crate::windisk::identity(job.disk?)
    }

    /// The drive is another one now: what was noted about it does not count any more.
    pub fn changed(job: &Job) {
        if let Some(n) = job.disk {
            crate::windisk::forget_stuck(n);
        }
    }

    pub fn can_format(_: &str) -> Result<(), String> {
        Ok(())
    }

    fn diskpart(lines: &[String]) -> Result<(), String> {
        // where only administrators can write: in the common temp folder a user could
        // prepare the file and put other commands into it
        let script = crate::paths::authorized_dir().join(format!("dg-unlock-{}.txt", std::process::id()));
        std::fs::write(&script, lines.join("\r\n") + "\r\nexit\r\n").map_err(|e| e.to_string())?;
        let mut cmd = std::process::Command::new("diskpart");
        cmd.arg("/s").arg(&script);
        let (rc, out) = crate::collector::run_capture(cmd, Duration::from_secs(900));
        let _ = std::fs::remove_file(&script);
        if rc == 0 { Ok(()) } else { Err(format!("diskpart {rc}: {}", crate::flashtest::tail_lines(&out))) }
    }

    pub fn clear_readonly(job: &Job) -> Result<(), String> {
        let n = target(job)?;
        if crate::windisk::write_protect_policy() {
            return Err("policy".into());
        }
        let mut s = vec![format!("select disk {n}"), "attributes disk clear readonly noerr".into()];
        for l in crate::windisk::letters(n) {
            s.extend([format!("select volume {l}"), "attributes volume clear readonly noerr".into()]);
        }
        diskpart(&s)?;
        if crate::windisk::read_only(n) == Some(true) { Err("hardware".into()) } else { Ok(()) }
    }

    pub fn format(job: &Job) -> Result<(), String> {
        let n = target(job)?;
        let mut s = vec![format!("select disk {n}"), "online disk noerr".into(), "attributes disk clear readonly noerr".into(), "clean".into()];
        // cameras and televisions want the old partition table on sticks and cards
        if !job.removable || job.total > 2 << 40 {
            s.push("convert gpt noerr".into());
        }
        s.extend(["create partition primary".into(), format!("format fs={} quick", job.fs), "assign noerr".into()]);
        diskpart(&s)
    }
}

#[cfg(target_os = "linux")]
mod sys {
    use super::*;
    use std::fs;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    use std::path::Path;

    extern "C" {
        fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
    }

    /// struct sg_io_hdr of scsi/sg.h
    #[repr(C)]
    struct SgIo {
        interface_id: i32,
        dxfer_direction: i32,
        cmd_len: u8,
        mx_sb_len: u8,
        iovec_count: u16,
        dxfer_len: u32,
        dxferp: *mut u8,
        cmdp: *mut u8,
        sbp: *mut u8,
        timeout: u32,
        flags: u32,
        pack_id: i32,
        usr_ptr: *mut u8,
        status: u8,
        masked_status: u8,
        msg_status: u8,
        sb_len_wr: u8,
        host_status: u16,
        driver_status: u16,
        resid: i32,
        duration: u32,
        info: u32,
    }
    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(std::mem::size_of::<SgIo>() == 88);

    pub struct LinuxPort {
        file: fs::File,
        nvme: bool,
        short: Option<bool>,
    }

    impl LinuxPort {
        fn scsi(&self, cdb: &[u8], dir: Dir, buf: &mut [u8], secs: u32) -> Result<(), Fail> {
            const SG_IO: std::ffi::c_ulong = 0x2285;
            let (mut cdb, mut sense) = (cdb.to_vec(), [0u8; 64]);
            // SAFETY: an all-zero header is valid; the buffers live until the call returns
            let (rc, h) = unsafe {
                let mut h: SgIo = std::mem::zeroed();
                h.interface_id = 'S' as i32;
                h.dxfer_direction = match dir { Dir::None => -1, Dir::Out => -2, Dir::In => -3 };
                (h.cmd_len, h.cmdp) = (cdb.len() as u8, cdb.as_mut_ptr());
                (h.mx_sb_len, h.sbp) = (sense.len() as u8, sense.as_mut_ptr());
                if dir != Dir::None {
                    (h.dxfer_len, h.dxferp) = (buf.len() as u32, buf.as_mut_ptr());
                }
                h.timeout = secs.saturating_mul(1000);
                (ioctl(self.file.as_raw_fd(), SG_IO, &mut h as *mut SgIo), h)
            };
            if rc < 0 {
                return Err(Fail::System(std::io::Error::last_os_error().to_string()));
            }
            if h.host_status != 0 {
                return Err(Fail::System(format!("no answer ({:#x})", h.host_status)));
            }
            sense_result(h.status, &sense)
        }
    }

    impl Port for LinuxPort {
        fn ata(&mut self, c: Ata, dir: Dir, buf: &mut [u8], secs: u32) -> Result<(), Fail> {
            if self.nvme {
                return Err(Fail::System("unsupported".into()));
            }
            if self.short.is_none() {
                let mut id = [0u8; 512];
                let ask = Ata { command: IDENTIFY, count: 1, ..Ata::default() };
                self.short = [false, true].into_iter().find(|s| self.scsi(&sat_cdb(ask, Dir::In, *s), Dir::In, &mut id, 15).is_ok() && id.iter().any(|b| *b != 0));
            }
            let short = self.short.ok_or_else(|| Fail::System("no_passthrough".into()))?;
            self.scsi(&sat_cdb(c, dir, short), dir, buf, secs)
        }

        fn trusted(&mut self, send: bool, protocol: u8, specific: u16, buf: &mut [u8]) -> Result<(), Fail> {
            if self.nvme {
                return match crate::erase::security_command(&self.file, send, protocol, specific, buf) {
                    Ok(0) => Ok(()),
                    Ok(_) => Err(Fail::Drive),
                    Err(e) => Err(Fail::System(e.to_string())),
                };
            }
            let dir = if send { Dir::Out } else { Dir::In };
            match self.ata(trusted_ata(send, protocol, specific, buf.len()), dir, buf, 30) {
                Err(Fail::System(_)) => self.scsi(&protocol_cdb(send, protocol, specific, buf.len()), dir, buf, 30),
                r => r,
            }
        }
    }

    /// O_EXCL on a block device: no partition of it is mounted.
    fn open_alone(dev: &str) -> Result<fs::File, String> {
        const O_EXCL: i32 = 0o200;
        const O_NONBLOCK: i32 = 0o4000;
        fs::OpenOptions::new().read(true).custom_flags(O_EXCL | O_NONBLOCK).open(dev)
            .map_err(|e| if e.raw_os_error() == Some(16) { "busy".to_string() } else { e.to_string() })
    }

    pub fn open(job: &Job) -> Result<LinuxPort, String> {
        target(job)?;
        Ok(LinuxPort { file: open_alone(&job.dev)?, nvme: job.dev.contains("nvme"), short: None })
    }

    pub fn open_read(dev: &str, _: Option<u32>) -> Option<LinuxPort> {
        Some(LinuxPort { file: fs::File::open(dev).ok()?, nvme: dev.contains("nvme"), short: None })
    }

    fn target(job: &Job) -> Result<(), String> {
        if crate::linux::boot_disk(&job.dev) { Err("boot".into()) } else { Ok(()) }
    }

    pub fn identity(job: &Job) -> Option<(String, Option<u64>)> {
        let dir = Path::new("/sys/block").join(job.dev.strip_prefix("/dev/")?);
        let read = |f: &str| fs::read(dir.join(f)).map(|b| String::from_utf8_lossy(&b).trim().to_string()).unwrap_or_default();
        let size = read("size").parse::<u64>().ok()? * 512;
        Some((["device/model", "device/serial", "device/wwid", "wwid", "device/vpd_pg80"].map(read).join("|"), (size > 0).then_some(size)))
    }

    pub fn changed(_: &Job) {}

    fn has(tool: &str) -> bool {
        ["/usr/sbin", "/sbin", "/usr/bin", "/bin"].iter().any(|d| Path::new(d).join(tool).is_file())
    }

    pub fn can_format(fs: &str) -> Result<(), String> {
        for (tool, package) in [("wipefs", "util-linux"), ("sfdisk", "util-linux"), if fs == "ext4" { ("mkfs.ext4", "e2fsprogs") } else { ("mkfs.exfat", "exfatprogs") }] {
            if !has(tool) {
                return Err(format!("missing {tool} ({package})"));
            }
        }
        Ok(())
    }

    pub fn clear_readonly(job: &Job) -> Result<(), String> {
        const BLKROSET: std::ffi::c_ulong = 0x125D;
        target(job)?;
        // the kernel keeps what the drive said about its write protection until it is told
        // to ask again
        if let Some(name) = job.dev.strip_prefix("/dev/") {
            let _ = fs::write(Path::new("/sys/block").join(name).join("device/rescan"), "1");
        }
        let f = open_alone(&job.dev)?;
        let off = 0i32;
        // SAFETY: takes a pointer to an int
        if unsafe { ioctl(f.as_raw_fd(), BLKROSET, &off as *const i32) } != 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        drop(f);
        // write the first block back as it is: a drive with a switch refuses
        let mut b = crate::flashtest::Buf::new(4096).ok_or("out of memory")?;
        let same = |b: &mut [u8]| -> std::io::Result<()> {
            use std::io::{Read, Seek, SeekFrom, Write};
            let mut f = crate::flashtest::open_raw_rw(&job.dev, true)?;
            f.read_exact(b)?;
            f.seek(SeekFrom::Start(0))?;
            f.write_all(b)?;
            f.sync_all()
        };
        same(b.get()).map_err(|_| "hardware".into())
    }

    pub fn format(job: &Job) -> Result<(), String> {
        use std::io::Write;
        use std::process::{Command, Stdio};
        target(job)?;
        drop(open_alone(&job.dev)?);
        let run = |mut c: Command, what: &str| {
            c.stdin(Stdio::null());
            let (rc, out) = crate::collector::run_capture(c, Duration::from_secs(900));
            if rc == 0 { Ok(()) } else { Err(format!("{what} {rc}: {}", crate::flashtest::tail_lines(&out))) }
        };
        let mut c = Command::new("wipefs");
        c.args(["-a", &job.dev]);
        run(c, "wipefs")?;
        let gpt = !job.removable || job.total > 2 << 40;
        let kind = match (gpt, job.fs.as_str()) {
            (true, "ext4") => "0FC63DAF-8483-4772-8E79-3D69D8477DE4",
            (true, _) => "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7",
            (false, "ext4") => "83",
            (false, _) => "7",
        };
        let mut child = Command::new("sfdisk").args(["--wipe", "always", &job.dev])
            .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("sfdisk: {e}"))?;
        child.stdin.take().expect("piped").write_all(format!("label: {}\nstart=1MiB, type={kind}\n", if gpt { "gpt" } else { "dos" }).as_bytes()).map_err(|e| e.to_string())?;
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(format!("sfdisk: {}", crate::flashtest::tail_lines(&String::from_utf8_lossy(&out.stderr))));
        }
        let mut c = Command::new("udevadm");
        c.arg("settle");
        let _ = crate::collector::run_capture(c, Duration::from_secs(30));
        // /dev/sdb -> /dev/sdb1, /dev/nvme0n1 -> /dev/nvme0n1p1
        let part = if job.dev.ends_with(|c: char| c.is_ascii_digit()) { format!("{}p1", job.dev) } else { format!("{}1", job.dev) };
        for _ in 0..20 {
            if Path::new(&part).exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let mut c = Command::new(if job.fs == "ext4" { "mkfs.ext4" } else { "mkfs.exfat" });
        if job.fs == "ext4" {
            c.args(["-F", "-q"]);
        }
        c.arg(&part);
        run(c, "mkfs")
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod sys {
    use super::*;

    pub struct NoPort;

    impl Port for NoPort {
        fn ata(&mut self, _: Ata, _: Dir, _: &mut [u8], _: u32) -> Result<(), Fail> {
            Err(Fail::System("unsupported".into()))
        }
        fn trusted(&mut self, _: bool, _: u8, _: u16, _: &mut [u8]) -> Result<(), Fail> {
            Err(Fail::System("unsupported".into()))
        }
    }

    pub fn open(_: &Job) -> Result<NoPort, String> {
        Err("unsupported".into())
    }
    pub fn open_read(_: &str, _: Option<u32>) -> Option<NoPort> {
        None
    }
    pub fn identity(_: &Job) -> Option<(String, Option<u64>)> {
        None
    }
    pub fn changed(_: &Job) {}
    pub fn can_format(_: &str) -> Result<(), String> {
        Err("unsupported".into())
    }
    pub fn clear_readonly(_: &Job) -> Result<(), String> {
        Err("unsupported".into())
    }
    pub fn format(_: &Job) -> Result<(), String> {
        Err("unsupported".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A self-encrypting drive with a TCG part, as the standard describes it.
    struct Mem {
        data: &'static str,
        psid: &'static str,
        tcg: bool,
        session: bool,
        answer: Vec<u8>,
        tcg_locked: bool,
    }

    const PSID: &str = "ABCD1234EFGH5678IJKL9012MNOP3456";

    impl Mem {
        fn new() -> Mem {
            Mem { data: "old", psid: PSID, tcg: true, session: false, answer: Vec::new(), tcg_locked: true }
        }
    }

    impl Port for Mem {
        fn ata(&mut self, _: Ata, _: Dir, _: &mut [u8], _: u32) -> Result<(), Fail> {
            Err(Fail::Drive)
        }

        fn trusted(&mut self, send: bool, protocol: u8, specific: u16, buf: &mut [u8]) -> Result<(), Fail> {
            assert_eq!((protocol, buf.len() % 512), (1, 0));
            if !self.tcg {
                return Err(Fail::Drive);
            }
            if !send && specific == 1 {
                buf[..4].copy_from_slice(&(48u32 - 4 + 16 + 20).to_be_bytes());
                buf[48..52].copy_from_slice(&[0, 2, 0x10, 12]);
                buf[52] = if self.tcg_locked { 0b111 } else { 1 };
                buf[64..68].copy_from_slice(&[2, 3, 0x10, 16]);
                buf[68..70].copy_from_slice(&0x07FEu16.to_be_bytes());
                return Ok(());
            }
            assert_eq!(specific, 0x07FE);
            if !send {
                if self.answer.is_empty() {
                    return Ok(()); // still at work
                }
                let a = std::mem::take(&mut self.answer);
                buf[16..20].copy_from_slice(&(a.len() as u32 + 36).to_be_bytes());
                buf[52..56].copy_from_slice(&(a.len() as u32).to_be_bytes());
                buf[56..56 + a.len()].copy_from_slice(&a);
                return Ok(());
            }
            let len = be(buf, 52, 4) as usize;
            let t = tokens(&buf[56..56 + len]).unwrap();
            if t[2] == Token::Bytes(START_SESSION.to_vec()) {
                assert_eq!(be(buf, 20, 8), 0);
                let ok = t.contains(&Token::Bytes(self.psid.as_bytes().to_vec())) && t.contains(&Token::Bytes(PSID_AUTHORITY.to_vec()));
                self.session = ok;
                let mut a = vec![CALL];
                put_bytes(&mut a, &SESSION_MANAGER);
                put_bytes(&mut a, &[0, 0, 0, 0, 0, 0, 0xFF, 3]);
                a.push(START_LIST);
                if ok {
                    a.extend([0x81, HOST_SESSION, 0x82, 0x10, 0x01]);
                }
                a.extend([END_LIST, END_OF_DATA, START_LIST, u8::from(!ok), 0, 0, END_LIST]);
                self.answer = a;
            } else {
                assert_eq!((be(buf, 20, 4), be(buf, 24, 4), self.session), (0x1001, HOST_SESSION.into(), true));
                assert_eq!(t[1..3], [Token::Bytes(ADMIN_SP.to_vec()), Token::Bytes(REVERT.to_vec())]);
                (self.data, self.tcg_locked) = ("", false);
                self.answer = vec![START_LIST, END_LIST, END_OF_DATA, START_LIST, 0, 0, 0, END_LIST];
            }
            Ok(())
        }
    }

    #[test]
    fn the_psid_resets_a_self_encrypting_drive() {
        let st = Mutex::new(json!({}));
        let mut m = Mem::new();
        assert_eq!(discovery(&mut m), Some(Tcg { kind: "opal2", com_id: 0x07FE, enabled: true, locked: true }));
        // as printed on some labels
        assert_eq!(psid_revert(&mut m, "abcd-1234-efgh-5678 IJKL-9012-MNOP-3456", &st), Ok(()));
        assert!(m.data.is_empty() && !m.tcg_locked);
        let mut m = Mem::new();
        assert_eq!(psid_revert(&mut m, "XBCD1234EFGH5678IJKL9012MNOP3456", &st), Err("wrong_psid".into()));
        assert_eq!(psid_revert(&mut m, "ABCD", &st), Err("bad_psid".into()));
        assert_eq!(m.data, "old");
        assert_eq!(psid_revert(&mut Mem { tcg: false, ..Mem::new() }, PSID, &st), Err("no_psid".into()));
    }

    #[test]
    fn bytes_on_the_wire() {
        let p = packet(0x07FE, 0x1001, 0x69, &[CALL, 1, 2]);
        assert_eq!((p.len(), &p[4..8]), (512, &[7, 0xFE, 0, 0][..]));
        // 3 + 6 bytes of tokens, 3 of padding
        assert_eq!((be(&p, 16, 4), be(&p, 40, 4), be(&p, 52, 4)), (48, 24, 9));
        assert_eq!(sat_cdb(Ata { command: 0xF2, count: 1, ..Ata::default() }, Dir::Out, false), [0x85, 0x0A, 6, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0xF2, 0]);
        assert_eq!(sat_cdb(Ata { command: 0xEC, count: 1, ..Ata::default() }, Dir::In, true), [0xA1, 8, 0x0E, 0, 1, 0, 0, 0, 0, 0xEC, 0, 0]);
        let t = trusted_ata(false, 1, 0x07FE, 2048);
        assert_eq!((t.command, t.features, t.count, t.lba), (0x5C, 1, 4, [0, 0xFE, 7]));
        assert_eq!(protocol_cdb(true, 1, 0x07FE, 512)[..10], [0xB5, 1, 7, 0xFE, 0, 0, 0, 0, 2, 0]);
        assert!(tokens(&[0xD0]).is_none() && tokens(&[0xA8, 1]).is_none());
        let mut s = [0u8; 32];
        (s[0], s[2], s[12]) = (0x70, 5, 0x20);
        assert_eq!(sense_result(2, &s), Err(Fail::System("no_passthrough".into())));
        s[2] = 0xB;
        assert_eq!(sense_result(2, &s), Err(Fail::Drive));
        assert_eq!(sense_result(0, &s), Ok(()));
    }
}
