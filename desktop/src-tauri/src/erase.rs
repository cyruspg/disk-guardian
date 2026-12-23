//! Secure erase of an NVMe SSD: the drive erases its own memory.
//!
//! - Sanitize (crypto / block erase): everything in the drive, also the spare areas and
//!   caches. Once started it cannot be stopped; the drive goes on after a power failure.
//! - Format with secure erase: the older command.
//!
//! Linux passes on both, Windows 11 only sanitize, Windows 10 (from 1903) only format.
//!
//! NVMe admin commands do not care about mounted volumes, so everything that protects the
//! user happens here and in collector.rs (erase_blocked): the drive is opened for
//! ourselves alone, and it is identified again through the very handle that gets the
//! command. Another method than the chosen one is never tried.
//!
//! A drive that reports success is not simply believed: blocks read before the erase are
//! read again afterwards and must not hold their old data any more.

use serde_json::{json, Value};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::flashtest::{finish, update, Buf};

const BLOCK: usize = 4096;
/// places compared before and after
const SAMPLES: u64 = 512;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Method {
    /// sanitize: the drive throws its encryption key away
    Crypto,
    /// sanitize: every memory block is erased
    Block,
    /// format with user data erase
    Format,
    /// format with cryptographic erase
    FormatCrypto,
}

impl Method {
    pub fn parse(s: &str) -> Option<Method> {
        Some(match s {
            "crypto" => Method::Crypto,
            "block" => Method::Block,
            "format" => Method::Format,
            "format_crypto" => Method::FormatCrypto,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Method::Crypto => "crypto",
            Method::Block => "block",
            Method::Format => "format",
            Method::FormatCrypto => "format_crypto",
        }
    }

    fn sanitize(self) -> bool {
        matches!(self, Method::Crypto | Method::Block)
    }
}

fn le(b: &[u8], at: usize, n: usize) -> u64 {
    b.get(at..at + n).map_or(0, |s| s.iter().rev().fold(0, |a, &x| a << 8 | u64::from(x)))
}

/// What the drive can do, from its identify controller data.
fn supported(ctrl: &[u8]) -> Vec<Method> {
    if ctrl.len() < 4096 {
        return Vec::new();
    }
    let (oacs, sanicap, fna) = (le(ctrl, 256, 2), le(ctrl, 328, 4), ctrl[524]);
    let format = oacs & 2 != 0;
    [(Method::Block, sanicap & 2 != 0), (Method::Crypto, sanicap & 1 != 0), (Method::Format, format), (Method::FormatCrypto, format && fna & 4 != 0)]
        .into_iter().filter(|m| m.1).map(|m| m.0).collect()
}

/// ... and the system can ask it for.
pub fn methods(ctrl: &[u8]) -> Vec<Method> {
    let (sanitize, format) = passed_on();
    supported(ctrl).into_iter().filter(|m| if m.sanitize() { sanitize } else { format }).collect()
}

/// Whether the system lets us send (sanitize, format) to a drive.
#[cfg(windows)]
fn passed_on() -> (bool, bool) {
    windows_way(crate::windisk::windows_build())
}

#[cfg(not(windows))]
fn passed_on() -> (bool, bool) {
    (cfg!(target_os = "linux"), cfg!(target_os = "linux"))
}

/// By Windows build. 20348 (Server 2022, then Windows 11) lets the caller choose the
/// sanitize method. Before, the same request only knew crypto erase, but the driver turns
/// SCSI SANITIZE into Format NVM; up to 1809 (17763) that is reserved for WinPE.
#[cfg(any(windows, test))]
fn windows_way(build: u32) -> (bool, bool) {
    (build >= 20_348, (18_362..20_348).contains(&build))
}

/// Windows too old for any of it.
pub fn system_too_old() -> bool {
    cfg!(windows) && passed_on() == (false, false)
}

/// The identify data the collector keeps as hex text.
pub fn from_hex(s: &str) -> Vec<u8> {
    s.as_bytes().chunks_exact(2).map_while(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect()
}

/// Letters and digits of a serial number: tools pad and separate it differently.
fn norm(s: &str) -> String {
    s.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_uppercase()
}

fn serial(ctrl: &[u8]) -> String {
    norm(&String::from_utf8_lossy(ctrl.get(4..24).unwrap_or_default()))
}

/// Size in bytes, from the identify namespace data.
fn ns_size(ns: &[u8]) -> u64 {
    let lbads = ns.get(128 + 4 * lba_format(ns) as usize + 2).copied().unwrap_or(0);
    if (9..=16).contains(&lbads) { le(ns, 0, 8).saturating_mul(1 << lbads) } else { 0 }
}

fn lba_format(ns: &[u8]) -> u8 {
    let f = ns.get(26).copied().unwrap_or(0);
    // bits 5-6 only count on a namespace with more than 16 formats
    if ns.get(25).copied().unwrap_or(0) > 15 { f & 0xF | (f >> 5 & 3) << 4 } else { f & 0xF }
}

/// Command dword 10 of Format NVM: erase, and keep the sector format as it is.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn format_cdw10(ns: &[u8], crypto: bool) -> u32 {
    let (lbaf, flbas, dps) = (u32::from(lba_format(ns)), u32::from(ns[26]), u32::from(ns[29]));
    let ses = if crypto { 2 } else { 1 };
    lbaf & 0xF | (flbas >> 4 & 1) << 4 | (dps & 7) << 5 | (dps >> 3 & 1) << 8 | ses << 9 | (lbaf >> 4) << 12
}

/// Sanitize status log page (81h).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Sanitize {
    Never,
    Running(f64),
    Done,
    Failed,
}

fn sanitize_status(page: &[u8]) -> Option<Sanitize> {
    if page.len() < 32 {
        return None;
    }
    Some(match page[2] & 7 {
        0 => Sanitize::Never,
        1 | 4 => Sanitize::Done,
        2 => Sanitize::Running(le(page, 0, 2) as f64 / 655.36),
        3 => Sanitize::Failed,
        _ => return None,
    })
}

/// An NVMe drive opened for ourselves (one in memory in the tests).
trait Drive {
    fn identify(&mut self, cns: u8) -> Option<Vec<u8>>;
    /// Log page 81h; also works while the drive erases itself.
    fn status(&mut self) -> Option<Sanitize>;
    /// Start (sanitize) or run (format) the erase. May return only when it is finished;
    /// `progress` is called now and then meanwhile.
    fn erase(&mut self, m: Method, ns: &[u8], progress: &mut dyn FnMut(f64)) -> Result<(), String>;
    /// After a failed sanitize the drive refuses to work: ask it to leave that state.
    fn recover(&mut self) {}
    fn read_at(&mut self, at: u64, buf: &mut [u8]) -> io::Result<()>;
}

/// The start and the end of the drive (partition tables, file system headers) and places
/// spread evenly over it.
fn places(total: u64) -> Vec<u64> {
    let blocks = total / BLOCK as u64;
    let edge = (SAMPLES / 8).min(blocks);
    let mut v: Vec<u64> = (0..edge).chain(blocks - edge..blocks)
        .chain((0..SAMPLES).map(|i| (u128::from(blocks) * u128::from(i) / u128::from(SAMPLES)) as u64)).collect();
    v.sort_unstable();
    v.dedup();
    v.into_iter().map(|b| b * BLOCK as u64).collect()
}

/// All bytes the same: an empty block, which proves nothing.
fn blank(b: &[u8]) -> bool {
    b.iter().all(|x| *x == b[0])
}

struct Job<'a> {
    serial: &'a str,
    total: u64,
    method: Method,
    /// between two looks at the status
    tick: Duration,
}

/// Err: nothing was erased, or the erase did not end well (`started` in the state tells).
fn run(dev: &mut dyn Drive, job: &Job, st: &Mutex<Value>, stop: &AtomicBool) -> Result<Value, String> {
    // ---- is it really the drive that was chosen, and alone on its controller?
    let ctrl = dev.identify(1).ok_or("no_identify")?;
    let ns = dev.identify(0).filter(|n| n.len() >= 4096).ok_or("no_identify")?;
    if job.serial.is_empty() || serial(&ctrl) != norm(job.serial) || ns_size(&ns) != job.total {
        return Err("another_drive".into());
    }
    // sanitize erases every namespace of the drive, not only this one
    let one = match dev.identify(2) {
        Some(l) if l.len() >= 8 => le(&l, 0, 4) != 0 && le(&l, 4, 4) == 0,
        _ => le(&ctrl, 516, 4) == 1,
    };
    if !one {
        return Err("namespaces".into());
    }
    if !methods(&ctrl).contains(&job.method) {
        return Err("unsupported".into());
    }
    if matches!(dev.status(), Some(Sanitize::Running(_))) {
        return Err("already_running".into());
    }
    // ---- what is there now?
    let mut buf = Buf::new(BLOCK).ok_or("out of memory")?;
    let buf = buf.get();
    let mut before: Vec<(u64, Vec<u8>)> = Vec::new();
    for at in places(job.total) {
        if stop.load(Ordering::SeqCst) {
            return Ok(json!({"aborted": true}));
        }
        if dev.read_at(at, buf).is_ok() && !blank(buf) {
            before.push((at, buf.to_vec()));
        }
    }
    // ---- from here on there is no way back
    update(st, json!({"phase": "erase", "started_erase": true}));
    dev.erase(job.method, &ns, &mut |p| update(st, json!({"progress": round1(p)})))?;
    if job.method.sanitize() {
        if let Err(e) = wait(dev, job.tick, st, stop) {
            if e == "erase_failed" {
                dev.recover();
            }
            return Err(e);
        }
    }
    // ---- is the old data gone?
    update(st, json!({"phase": "check", "progress": 100.0}));
    let (mut kept, mut unread) = (0u64, 0u64);
    for (at, old) in &before {
        // the first reads after an erase may come while the drive still tidies up
        let ok = (0..5).any(|i| {
            if i > 0 {
                std::thread::sleep(job.tick);
            }
            dev.read_at(*at, buf).is_ok()
        });
        if !ok {
            unread += 1;
            if unread >= 8 {
                break; // the rest would only take long
            }
        } else if buf[..] == old[..] {
            kept += 1;
        }
    }
    let verdict = if kept > 0 { "not_erased" } else if unread > 0 { "unreadable" } else { "erased" };
    Ok(json!({"verdict": verdict, "checked": before.len(), "kept": kept, "unreadable": unread}))
}

/// Follow a sanitize to its end.
fn wait(dev: &mut dyn Drive, tick: Duration, st: &Mutex<Value>, stop: &AtomicBool) -> Result<(), String> {
    let started = Instant::now();
    // the page may still show the result of an earlier sanitize for a moment
    let settle = tick * 5;
    let (mut seen, mut silent) = (false, 0);
    loop {
        if stop.load(Ordering::SeqCst) {
            return Err("service_ended".into()); // the drive goes on by itself
        }
        let sure = seen || started.elapsed() >= settle;
        match dev.status() {
            None => {
                silent += 1;
                if silent > 60 {
                    return Err("no_answer".into());
                }
            }
            Some(s) => {
                silent = 0;
                match s {
                    Sanitize::Running(p) => {
                        seen = true;
                        update(st, json!({"progress": round1(p)}));
                    }
                    Sanitize::Done if sure => return Ok(()),
                    Sanitize::Failed if sure => return Err("erase_failed".into()),
                    Sanitize::Never if started.elapsed() >= settle * 6 => return Err("no_answer".into()),
                    _ => {}
                }
            }
        }
        std::thread::sleep(tick);
    }
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// Erase the drive `dev` (Windows disk number `disk`), if it still is the one with this
/// serial number and size.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(unused_variables))]
pub fn secure_erase(dev: &str, disk: Option<u32>, total: u64, serial: &str, method: Method, st: &Mutex<Value>, stop: &AtomicBool) {
    let job = Job { serial, total, method, tick: Duration::from_secs(1) };
    #[cfg(target_os = "linux")]
    let r = linux::Nvme::open(dev).and_then(|mut d| run(&mut d, &job, st, stop));
    #[cfg(windows)]
    let r = (|| {
        let n = disk.ok_or("unsupported")?;
        let _lock = crate::flashtest::lock_with_retry(n)?;
        run(&mut windows::Nvme::open(n)?, &job, st, stop)
    })();
    #[cfg(not(any(windows, target_os = "linux")))]
    let r: Result<Value, String> = Err("unsupported".into());
    if st.lock().unwrap()["started_erase"] == true {
        crate::surface::reread_partitions(dev, disk);
    }
    finish(st, r.unwrap_or_else(|e| json!({"error": e})));
    update(st, json!({"phase": Value::Null}));
}

#[cfg(target_os = "linux")]
pub(crate) use linux::security_command;

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::os::fd::AsRawFd;

    /// struct nvme_admin_cmd of linux/nvme_ioctl.h
    #[repr(C)]
    #[derive(Default)]
    struct AdminCmd {
        opcode: u8,
        flags: u8,
        rsvd1: u16,
        nsid: u32,
        cdw2: u32,
        cdw3: u32,
        metadata: u64,
        addr: u64,
        metadata_len: u32,
        data_len: u32,
        cdw10: u32,
        cdw11: u32,
        cdw12: u32,
        cdw13: u32,
        cdw14: u32,
        cdw15: u32,
        timeout_ms: u32,
        result: u32,
    }
    const _: () = assert!(std::mem::size_of::<AdminCmd>() == 72);

    const NVME_IOCTL_ID: u32 = 0x4E40; // _IO('N', 0x40)
    const NVME_IOCTL_ADMIN_CMD: u32 = 0xC048_4E41; // _IOWR('N', 0x41, struct nvme_admin_cmd)
    const GET_LOG_PAGE: u8 = 0x02;
    const IDENTIFY: u8 = 0x06;
    const FORMAT_NVM: u8 = 0x80;
    const SECURITY_SEND: u8 = 0x81;
    const SECURITY_RECEIVE: u8 = 0x82;
    const SANITIZE: u8 = 0x84;

    extern "C" {
        fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
    }

    pub struct Nvme {
        file: std::fs::File,
        nsid: u32,
    }

    impl Nvme {
        pub fn open(dev: &str) -> Result<Nvme, String> {
            // O_EXCL: no partition of it is mounted, in a RAID, LVM, swap ...; kept until the end
            let file = crate::flashtest::open_raw_rw(dev, true)
                .map_err(|e| if e.raw_os_error() == Some(16) { "busy".to_string() } else { e.to_string() })?;
            // SAFETY: takes no argument
            let id = unsafe { ioctl(file.as_raw_fd(), NVME_IOCTL_ID.into()) };
            if id <= 0 {
                return Err("unsupported".into());
            }
            Ok(Nvme { file, nsid: id as u32 })
        }

        fn admin(&self, c: AdminCmd, data: Option<&mut [u8]>) -> io::Result<u32> {
            admin(&self.file, c, data)
        }

        fn send(&self, c: AdminCmd) -> Result<(), String> {
            match self.admin(c, None) {
                Ok(0) => Ok(()),
                Ok(s) => Err(refusal(s)),
                Err(e) => Err(e.to_string()),
            }
        }
    }

    /// 0 or the NVMe status of the command.
    fn admin(file: &std::fs::File, mut c: AdminCmd, data: Option<&mut [u8]>) -> io::Result<u32> {
        if let Some(d) = data {
            c.addr = d.as_mut_ptr() as u64;
            c.data_len = d.len() as u32;
        }
        // SAFETY: the command and its data live until the call returns
        let rc = unsafe { ioctl(file.as_raw_fd(), NVME_IOCTL_ADMIN_CMD.into(), &mut c as *mut AdminCmd) };
        if rc < 0 { Err(io::Error::last_os_error()) } else { Ok(rc as u32) }
    }

    /// Security Send / Receive (TCG, see unlock.rs).
    pub(crate) fn security_command(file: &std::fs::File, send: bool, protocol: u8, specific: u16, buf: &mut [u8]) -> io::Result<u32> {
        let c = AdminCmd {
            opcode: if send { SECURITY_SEND } else { SECURITY_RECEIVE }, cdw10: u32::from(protocol) << 24 | u32::from(specific) << 8,
            cdw11: buf.len() as u32, timeout_ms: 30_000, ..AdminCmd::default()
        };
        admin(file, c, Some(buf))
    }

    /// Status code type and status code -> what the user can do about it.
    pub(super) fn refusal(status: u32) -> String {
        match status & 0x7FF {
            0x15 | 0x286 => "locked".into(), // operation denied, access denied
            0x1D => "already_running".into(),
            s => format!("refused {s:#x}"),
        }
    }

    impl Drive for Nvme {
        fn identify(&mut self, cns: u8) -> Option<Vec<u8>> {
            let mut b = Buf::new(4096)?;
            let nsid = if cns == 0 { self.nsid } else { 0 };
            let c = AdminCmd { opcode: IDENTIFY, nsid, cdw10: cns.into(), ..AdminCmd::default() };
            matches!(self.admin(c, Some(b.get())), Ok(0)).then(|| b.get().to_vec())
        }

        fn status(&mut self) -> Option<Sanitize> {
            let mut b = Buf::new(512)?;
            let c = AdminCmd { opcode: GET_LOG_PAGE, nsid: u32::MAX, cdw10: 0x81 | (512 / 4 - 1) << 16, ..AdminCmd::default() };
            matches!(self.admin(c, Some(b.get())), Ok(0)).then(|| sanitize_status(b.get())).flatten()
        }

        fn erase(&mut self, m: Method, ns: &[u8], _: &mut dyn FnMut(f64)) -> Result<(), String> {
            // sanitize: action, and bit 3 = the drive may leave the failure state again
            let sanitize = |action: u32| AdminCmd { opcode: SANITIZE, cdw10: action | 1 << 3, timeout_ms: 60_000, ..AdminCmd::default() };
            self.send(match m {
                Method::Block => sanitize(2),
                Method::Crypto => sanitize(4),
                // returns when the drive is done; large old drives need long
                Method::Format | Method::FormatCrypto => AdminCmd {
                    opcode: FORMAT_NVM, nsid: self.nsid, cdw10: format_cdw10(ns, m == Method::FormatCrypto), timeout_ms: 2 * 3600 * 1000, ..AdminCmd::default()
                },
            })
        }

        fn recover(&mut self) {
            let r = self.send(AdminCmd { opcode: SANITIZE, cdw10: 1, timeout_ms: 60_000, ..AdminCmd::default() });
            crate::collector::log(&format!("secure erase failed; leaving the failure state: {r:?}"));
        }

        fn read_at(&mut self, at: u64, buf: &mut [u8]) -> io::Result<()> {
            use std::io::{Read, Seek, SeekFrom};
            self.file.seek(SeekFrom::Start(at))?;
            self.file.read_exact(buf)
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::windisk::NvmeDisk;

    /// How long Windows may stay silent once the drive reports the end of a sanitize.
    const SILENCE: Duration = Duration::from_secs(60);

    pub struct Nvme {
        /// gets the command; None when Windows never came back with its answer
        disk: Option<NvmeDisk>,
        /// a second handle: Windows runs the requests of one handle one at a time
        watch: NvmeDisk,
        file: std::fs::File,
    }

    impl Nvme {
        pub fn open(n: u32) -> Result<Nvme, String> {
            // asked again here: the collector's own check may be a moment old
            if crate::windisk::boot_disks().map_or(true, |b| b.contains(&n)) {
                return Err("boot".into());
            }
            let open = || NvmeDisk::open(n).ok_or("unsupported");
            let file = crate::flashtest::open_raw_rw(&format!(r"\\.\PhysicalDrive{n}"), true).map_err(|e| e.to_string())?;
            Ok(Nvme { disk: Some(open()?), watch: open()?, file })
        }
    }

    impl Drive for Nvme {
        fn identify(&mut self, cns: u8) -> Option<Vec<u8>> {
            self.disk.as_ref()?.identify(cns)
        }

        fn status(&mut self) -> Option<Sanitize> {
            sanitize_status(&self.watch.sanitize_log()?)
        }

        fn erase(&mut self, m: Method, _: &[u8], progress: &mut dyn FnMut(f64)) -> Result<(), String> {
            let mut disk = self.disk.take().ok_or("no_answer")?;
            let crypto = matches!(m, Method::Crypto | Method::FormatCrypto);
            if !m.sanitize() {
                // Windows 10. Nothing may be asked meanwhile: the drive answers nothing while
                // it formats, and Windows would reset it when that takes too long
                let r = disk.format(crypto);
                self.disk = Some(disk);
                return r;
            }
            let job = std::thread::spawn(move || {
                let r = disk.sanitize(crypto);
                (disk, r)
            });
            // Windows answers when the drive has told it about the end. Should that get
            // lost (or the sanitize fail), the status page decides: see wait()
            let (mut ran, mut ended) = (false, None);
            while !job.is_finished() {
                std::thread::sleep(Duration::from_millis(500));
                match self.status() {
                    Some(Sanitize::Running(p)) => {
                        (ran, ended) = (true, None);
                        progress(p);
                    }
                    Some(_) if ran => {
                        if ended.get_or_insert_with(Instant::now).elapsed() > SILENCE {
                            crate::collector::log("secure erase: the drive is done, but Windows does not answer");
                            return Ok(());
                        }
                    }
                    _ => {}
                }
            }
            let Ok((disk, r)) = job.join() else { return Err("no_answer".into()) };
            self.disk = Some(disk);
            r.map_err(|e| match e {
                5 => "locked".into(),
                e => format!("refused {e:#x}"),
            })
        }

        fn read_at(&mut self, at: u64, buf: &mut [u8]) -> io::Result<()> {
            use std::io::{Read, Seek, SeekFrom};
            self.file.seek(SeekFrom::Start(at))?;
            self.file.read_exact(buf)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    /// Identify controller data: serial number, OACS, SANICAP, FNA, number of namespaces.
    fn ctrl(oacs: u8, sanicap: u8, fna: u8) -> Vec<u8> {
        let mut c = vec![0u8; 4096];
        c[4..24].copy_from_slice(b"  SER-123           ");
        c[256] = oacs;
        c[328] = sanicap;
        c[516] = 1;
        c[524] = fna;
        c
    }

    fn ns(total: u64) -> Vec<u8> {
        let mut n = vec![0u8; 4096];
        n[..8].copy_from_slice(&(total / 512).to_le_bytes());
        n[25] = 1;
        n[130] = 9;
        n[134] = 12;
        n
    }

    /// A drive in memory. `log`: what the status page says from look to look (the last
    /// one stays); `wipes`: whether the erase really does something.
    struct Mem {
        ctrl: Vec<u8>,
        ns: Vec<u8>,
        active: Option<Vec<u8>>,
        data: Vec<u8>,
        log: Vec<Option<Sanitize>>,
        wipes: bool,
        refuse: Option<&'static str>,
        dead: bool,
        sent: Vec<Method>,
        recovered: bool,
    }

    impl Mem {
        fn new() -> Mem {
            let data = (0..4 * MB).map(|i| (i % 251) as u8 ^ (i / 4096) as u8).collect();
            Mem { ctrl: ctrl(2, 3, 4), ns: ns(4 * MB), active: None, data, log: vec![Some(Sanitize::Never), Some(Sanitize::Running(40.0)), Some(Sanitize::Done)],
                wipes: true, refuse: None, dead: false, sent: Vec::new(), recovered: false }
        }
    }

    impl Drive for Mem {
        fn identify(&mut self, cns: u8) -> Option<Vec<u8>> {
            match cns {
                0 => Some(self.ns.clone()),
                1 => Some(self.ctrl.clone()),
                _ => self.active.clone(),
            }
        }
        fn status(&mut self) -> Option<Sanitize> {
            if self.log.len() > 1 { self.log.remove(0) } else { self.log[0] }
        }
        fn erase(&mut self, m: Method, _: &[u8], _: &mut dyn FnMut(f64)) -> Result<(), String> {
            self.sent.push(m);
            if let Some(e) = self.refuse {
                return Err(e.into());
            }
            if self.wipes {
                self.data.fill(0);
            }
            Ok(())
        }
        fn recover(&mut self) {
            self.recovered = true;
        }
        fn read_at(&mut self, at: u64, buf: &mut [u8]) -> io::Result<()> {
            if self.dead && !self.sent.is_empty() {
                return Err(io::Error::from_raw_os_error(5));
            }
            buf.copy_from_slice(&self.data[at as usize..at as usize + buf.len()]);
            Ok(())
        }
    }

    fn go(m: &mut Mem, serial: &str, total: u64, method: Method) -> Result<Value, String> {
        let st = Mutex::new(json!({"running": true}));
        run(m, &Job { serial, total, method, tick: Duration::from_millis(1) }, &st, &AtomicBool::new(false))
    }

    // the methods of the running system; macOS has none
    #[cfg(any(windows, target_os = "linux"))]
    mod on_supported_systems {
        use super::*;

        #[test]
        fn erased_and_checked() {
            let mut m = Mem::new();
            let v = go(&mut m, "SER123", 4 * MB, Method::Block).unwrap();
            assert_eq!((&v["verdict"], &v["kept"]), (&json!("erased"), &json!(0)));
            assert!(v["checked"].as_u64().unwrap() > 400, "{v}");
            assert_eq!(m.sent, [Method::Block]);
        }

        #[test]
        fn a_false_success_is_noticed() {
            let mut m = Mem { wipes: false, ..Mem::new() };
            assert_eq!(go(&mut m, "SER123", 4 * MB, Method::Crypto).unwrap()["verdict"], "not_erased");
            let mut m = Mem { dead: true, ..Mem::new() };
            assert_eq!(go(&mut m, "SER123", 4 * MB, Method::Crypto).unwrap()["verdict"], "unreadable");
            // an empty drive: nothing to compare
            let mut m = Mem { data: vec![0; 4 << 20], ..Mem::new() };
            assert_eq!(go(&mut m, "SER123", 4 * MB, Method::Crypto).unwrap()["checked"], 0);
        }

        #[test]
        fn only_the_chosen_drive_gets_the_command() {
            let refused = |m: &mut Mem, serial: &str, total: u64, method: Method| {
                let before = m.data.clone();
                let e = go(m, serial, total, method).unwrap_err();
                assert!(m.sent.is_empty() && m.data == before, "{e}");
                e
            };
            assert_eq!(refused(&mut Mem::new(), "SER124", 4 * MB, Method::Block), "another_drive");
            assert_eq!(refused(&mut Mem::new(), "", 4 * MB, Method::Block), "another_drive");
            assert_eq!(refused(&mut Mem::new(), "SER123", 8 * MB, Method::Block), "another_drive");
            let mut two = Mem { active: Some([1u32.to_le_bytes(), 2u32.to_le_bytes()].concat()), ..Mem::new() };
            assert_eq!(refused(&mut two, "SER123", 4 * MB, Method::Block), "namespaces");
            let mut many = Mem::new();
            many.ctrl[516] = 32; // and the list of active ones cannot be read
            assert_eq!(refused(&mut many, "SER123", 4 * MB, Method::Block), "namespaces");
            let mut none = Mem { ctrl: ctrl(2, 1, 0), ..Mem::new() };
            assert_eq!(refused(&mut none, "SER123", 4 * MB, Method::Block), "unsupported");
            let mut busy = Mem { log: vec![Some(Sanitize::Running(3.0))], ..Mem::new() };
            assert_eq!(refused(&mut busy, "SER123", 4 * MB, Method::Block), "already_running");
        }

        #[test]
        fn a_failed_erase_is_an_error() {
            let mut m = Mem { log: vec![None, Some(Sanitize::Running(1.0)), Some(Sanitize::Failed)], ..Mem::new() };
            assert_eq!(go(&mut m, "SER123", 4 * MB, Method::Block).unwrap_err(), "erase_failed");
            assert!(m.recovered);
            let mut m = Mem { refuse: Some("locked"), ..Mem::new() };
            assert_eq!(go(&mut m, "SER123", 4 * MB, Method::Block).unwrap_err(), "locked");
            assert_eq!(m.sent.len(), 1); // no other method is tried
            let mut m = Mem { log: vec![None], ..Mem::new() };
            assert_eq!(go(&mut m, "SER123", 4 * MB, Method::Block).unwrap_err(), "no_answer");
        }

        #[test]
        fn the_result_of_an_earlier_sanitize_does_not_count() {
            // Done (old), Done (old), then the new one really runs and fails
            let mut m = Mem { log: vec![Some(Sanitize::Done), Some(Sanitize::Done), Some(Sanitize::Running(5.0)), Some(Sanitize::Failed)], ..Mem::new() };
            assert_eq!(go(&mut m, "SER123", 4 * MB, Method::Block).unwrap_err(), "erase_failed");
        }
    }

    #[test]
    fn methods_come_from_the_identify_data() {
        assert_eq!(supported(&ctrl(0x17, 3, 4)), [Method::Block, Method::Crypto, Method::Format, Method::FormatCrypto]); // Samsung 990 EVO Plus
        assert_eq!(supported(&ctrl(0x17, 2, 0)), [Method::Block, Method::Format]); // Lexar NM620
        assert_eq!(supported(&ctrl(0, 0, 4)), []);
        assert_eq!(supported(&[0; 100]), []);
        for m in [Method::Block, Method::Crypto, Method::Format, Method::FormatCrypto] {
            assert_eq!(Method::parse(m.name()), Some(m));
        }
        assert_eq!(from_hex("00ff10zz"), [0, 255, 16]);
    }

    #[test]
    fn what_each_windows_passes_on() {
        assert_eq!([17_763, 18_362, 19_045, 20_348, 22_000, 26_100].map(windows_way),
            [(false, false), (false, true), (false, true), (true, false), (true, false), (true, false)]);
    }

    #[test]
    fn format_keeps_the_sector_size() {
        let mut n = ns(4 * MB);
        assert_eq!((ns_size(&n), format_cdw10(&n, false)), (4 * MB, 1 << 9));
        n[26] = 1; // 4096-byte sectors
        assert_eq!((ns_size(&n), format_cdw10(&n, true)), (32 * MB, 2 << 9 | 1));
        n[26] = 1 | 1 << 4; // metadata at the end of the data
        n[29] = 1 | 1 << 3; // protection type 1, first bytes
        assert_eq!(format_cdw10(&n, false), 1 | 1 << 4 | 1 << 5 | 1 << 8 | 1 << 9);
        n[25] = 40; // more than 16 formats: bits 5-6 count
        n[26] = 2 | 1 << 5;
        n[29] = 0;
        assert_eq!(format_cdw10(&n, false), 2 | 1 << 9 | 1 << 12);
    }

    #[test]
    fn sanitize_status_page() {
        let page = |sprog: u16, sstat: u16| [&sprog.to_le_bytes()[..], &sstat.to_le_bytes()[..], &[0; 508][..]].concat();
        assert_eq!(sanitize_status(&page(0xFFFF, 0x100)), Some(Sanitize::Never));
        assert_eq!(sanitize_status(&page(0x8000, 2)), Some(Sanitize::Running(50.0)));
        assert_eq!(sanitize_status(&page(0xFFFF, 0x101)), Some(Sanitize::Done));
        assert_eq!(sanitize_status(&page(0xFFFF, 4)), Some(Sanitize::Done));
        assert_eq!(sanitize_status(&page(0xFFFF, 3)), Some(Sanitize::Failed));
        assert_eq!(sanitize_status(&[]), None);
    }

    #[test]
    fn places_are_inside_the_drive() {
        for total in [4096, 8192, MB, 4 * MB + 512, 2_000_398_934_016] {
            let v = places(total);
            assert!(v[0] == 0 && v.iter().all(|p| p % 4096 == 0 && p + 4096 <= total) && v.windows(2).all(|w| w[0] < w[1]), "{total}");
        }
    }
}
