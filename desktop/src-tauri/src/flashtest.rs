//! Tests for drives without SMART (USB flash drives, SD cards):
//!
//! - quick check: reads a few hundred small windows of the raw device. A counterfeit
//!   drive that reports more space than it has usually "wraps around": past its real
//!   size it returns the data of its first sectors again. Read only, takes seconds.
//! - capacity test: fills the free space of a volume with files of known content, reads
//!   them back and compares (like H2testw / f3). Finds fake capacity and flash that
//!   loses data. Existing files are not touched; the test files are always deleted.
//! - speed test: sequential and random 4 KiB speeds in one temporary file, for the
//!   SD speed classes (Class 10, U1 / U3, V6..V90, A1 / A2).
//!
//! Every write / read bypasses the system cache (FILE_FLAG_NO_BUFFERING + write-through
//! on Windows, O_DIRECT on Linux): otherwise the test would read back RAM, not the flash.

use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use crate::collector::{log, now};

const CHUNK: usize = 4 << 20;
const FILE_SIZE: u64 = 1 << 30;
const ALIGN: usize = 4096;
/// left free on the volume during the capacity test
const RESERVE: u64 = 16 << 20;
/// name of the folder the test files go to (deleted afterwards)
pub const TEST_DIR: &str = "DiskGuardian-test";

// ------------------------------------------------------------------ helpers

/// Sector aligned buffer (unbuffered I/O needs one).
pub(crate) struct Buf {
    ptr: *mut u8,
    layout: std::alloc::Layout,
}

impl Buf {
    pub(crate) fn new(size: usize) -> Option<Buf> {
        let layout = std::alloc::Layout::from_size_align(size, ALIGN).ok()?;
        // SAFETY: non-zero size; freed in Drop with the same layout
        let ptr = unsafe { std::alloc::alloc_zeroed(layout) };
        (!ptr.is_null()).then_some(Buf { ptr, layout })
    }

    pub(crate) fn get(&mut self) -> &mut [u8] {
        // SAFETY: ptr points to layout.size() bytes owned by self
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.layout.size()) }
    }
}

impl Drop for Buf {
    fn drop(&mut self) {
        // SAFETY: allocated in new() with this layout
        unsafe { std::alloc::dealloc(self.ptr, self.layout) };
    }
}

// SAFETY: the memory belongs to this Buf alone
unsafe impl Send for Buf {}

fn splitmix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The test content at stream offset `pos`: every 8 bytes depend on the seed and on
/// their own position, so data written to the wrong place never matches.
pub(crate) fn fill(buf: &mut [u8], seed: u64, pos: u64) {
    for (i, w) in buf.chunks_exact_mut(8).enumerate() {
        w.copy_from_slice(&splitmix(seed ^ (pos / 8 + i as u64)).to_le_bytes());
    }
}

/// Bytes of `buf` that differ from the expected content, counted per 4 KiB sector.
fn bad_bytes(buf: &[u8], seed: u64, pos: u64) -> u64 {
    let mut bad = 0;
    for (s, sector) in buf.chunks(ALIGN).enumerate() {
        let base = pos / 8 + (s * ALIGN / 8) as u64;
        let ok = sector.chunks_exact(8).enumerate()
            .all(|(i, w)| w == splitmix(seed ^ (base + i as u64)).to_le_bytes());
        if !ok {
            bad += sector.len() as u64;
        }
    }
    bad
}

fn mbps(bytes: u64, secs: f64) -> Option<f64> {
    (secs > 0.0 && bytes > 0).then(|| (bytes as f64 / 1e6 / secs * 10.0).round() / 10.0)
}

fn is_disk_full(e: &std::io::Error) -> bool {
    if cfg!(windows) {
        matches!(e.raw_os_error(), Some(39 | 112)) // ERROR_HANDLE_DISK_FULL, ERROR_DISK_FULL
    } else {
        e.raw_os_error() == Some(28) // ENOSPC
    }
}

/// A file opened so that reads and writes go to the device, not the system cache.
/// `direct` is false when the file system refused (Linux FUSE): the cache is then
/// dropped before reading back.
struct Direct {
    f: fs::File,
    direct: bool,
}

/// `write`: a new file, or with `sync` (every write reaches the drive) the one from before.
fn open_direct(path: &Path, write: bool, sync: bool) -> std::io::Result<Direct> {
    let mut o = fs::OpenOptions::new();
    o.read(true);
    if write {
        o.write(true).create_new(!sync);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
        const FILE_FLAG_WRITE_THROUGH: u32 = 0x8000_0000;
        let _ = sync;
        o.custom_flags(FILE_FLAG_NO_BUFFERING | if write { FILE_FLAG_WRITE_THROUGH } else { 0 });
        o.open(path).map(|f| Direct { f, direct: true })
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        const O_DIRECT: i32 = if cfg!(any(target_arch = "aarch64", target_arch = "arm")) { 0o200000 } else { 0o40000 };
        const O_DSYNC: i32 = 0o10000;
        let mut d = o.clone();
        o.custom_flags(O_NOFOLLOW);
        d.custom_flags(O_DIRECT | O_NOFOLLOW | if sync { O_DSYNC } else { 0 });
        match d.open(path) {
            Ok(f) => Ok(Direct { f, direct: true }),
            // EINVAL: the file system has no direct I/O (FUSE, e.g. ntfs-3g)
            Err(e) if e.raw_os_error() == Some(22) => {
                if write && !sync {
                    let _ = fs::remove_file(path); // it may have been created all the same
                }
                o.open(path).map(|f| Direct { f, direct: false })
            }
            Err(e) => Err(e),
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (path, write, sync, o);
        Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "not supported on this system"))
    }
}

/// Linux without direct I/O: write the files out and drop the page cache, so the
/// read back comes from the drive.
fn drop_cache() {
    #[cfg(target_os = "linux")]
    {
        let _ = fs::write("/proc/sys/vm/drop_caches", "1");
    }
}

fn read_at(f: &mut fs::File, at: u64, buf: &mut [u8]) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    f.seek(SeekFrom::Start(at)).is_ok() && f.read_exact(buf).is_ok()
}

pub(crate) fn update(st: &Mutex<Value>, v: Value) {
    let mut s = st.lock().unwrap();
    if let (Some(o), Value::Object(e)) = (s.as_object_mut(), v) {
        o.extend(e);
    }
}

pub(crate) fn finish(st: &Mutex<Value>, v: Value) {
    update(st, v);
    let mut s = st.lock().unwrap();
    s["running"] = json!(false);
    s["finished"] = json!(now());
}

/// Raw device for reading, bypassing the cache (same as the surface read test).
pub(crate) fn open_raw(dev: &str) -> std::io::Result<fs::File> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        const O_DIRECT: i32 = if cfg!(any(target_arch = "aarch64", target_arch = "arm")) { 0o200000 } else { 0o40000 };
        fs::OpenOptions::new().read(true).custom_flags(O_DIRECT).open(dev)
    }
    #[cfg(not(target_os = "linux"))]
    {
        fs::File::open(dev)
    }
}

// ------------------------------------------------------------------ quick check

const WIN: usize = 256 << 10;
const PROBES: u64 = 64;
/// wrap-around is checked at every GiB up to this size, and at powers of two above
const WRAP_GIB_STEPS: u64 = 256;

/// Whether the quick check may also write (the write probe).
pub enum Probe {
    /// do not write: "readonly" (write-protected) or "unsupported"
    Skip(&'static str),
    /// write; on Windows the volumes of PhysicalDrive `disk` are locked first
    Run { disk: Option<u32> },
}

/// Quick check of the raw device `dev` (`total` bytes): a read pass (wrap-around of a
/// fake capacity, readable windows over the whole drive), then the write probe.
pub fn quick_check(dev: &str, total: u64, probe: Probe, st: &Mutex<Value>, stop: &AtomicBool) {
    let started = Instant::now();
    let mut f = match open_raw(dev) {
        Ok(f) => f,
        Err(e) => return finish(st, json!({"error": e.to_string()})),
    };
    let (Some(mut first), Some(mut buf)) = (Buf::new(WIN), Buf::new(WIN)) else {
        return finish(st, json!({"error": "out of memory"}));
    };
    let total = total - total % ALIGN as u64;
    if total < 2 * WIN as u64 || !read_at(&mut f, 0, first.get()) {
        return finish(st, json!({"error": "the start of the drive cannot be read"}));
    }
    // a uniform start (all zero / erased) cannot show a wrap-around
    let w0 = first.get().to_vec();
    let comparable = w0.iter().any(|&b| b != w0[0]);
    let mut offsets: Vec<u64> = (1..=WRAP_GIB_STEPS).map(|g| g << 30).collect();
    offsets.extend((27..64).map(|k| 1u64 << k));
    offsets.retain(|&o| o + WIN as u64 <= total);
    offsets.sort_unstable();
    offsets.dedup();
    let points: Vec<u64> = (0..PROBES).map(|i| {
        let o = total / PROBES * i + total / PROBES / 2;
        (o - o % ALIGN as u64).min(total - WIN as u64)
    }).chain(std::iter::once(total - WIN as u64)).collect();
    let steps = (if comparable { offsets.len() } else { 0 } + points.len()).max(1) as f64;
    // share of the progress bar for the read pass (the write probe takes the rest)
    let share = if matches!(probe, Probe::Run { .. }) { 30.0 } else { 100.0 };
    let mut done = 0.0;
    let mut wrap_at: Option<u64> = None;
    if comparable {
        for &o in &offsets {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            done += 1.0;
            if read_at(&mut f, o, buf.get()) && buf.get()[..] == w0[..] {
                wrap_at = Some(o);
                break;
            }
            update(st, json!({"progress": (done / steps * share * 10.0).round() / 10.0}));
        }
    }
    let (mut failed, mut first_bad) = (0u64, None::<u64>);
    for &o in &points {
        if stop.load(Ordering::SeqCst) || wrap_at.is_some() {
            break;
        }
        done += 1.0;
        if !read_at(&mut f, o, buf.get()) {
            failed += 1;
            first_bad = Some(first_bad.map_or(o, |b| b.min(o)));
        }
        update(st, json!({"progress": (done / steps * share * 10.0).round() / 10.0}));
    }
    // unreadable only from some point on, readable before it: typical of a fake
    // capacity without wrap-around ("limbo"); scattered: just unreadable areas
    let tail = first_bad.is_some_and(|b| points.iter().filter(|&&p| p >= b).count() as u64 == failed && failed >= 2);
    drop(f);
    let mut verdict = if stop.load(Ordering::SeqCst) {
        "aborted"
    } else if wrap_at.is_some() {
        "fake"
    } else if tail {
        "suspect"
    } else if failed > 0 {
        "errors"
    } else if comparable {
        "ok"
    } else {
        "ok_partial"
    };
    // ---- write probe: settles what reading alone cannot (an empty or zeroed fake)
    let mut out = json!({});
    let probe_state = match probe {
        _ if verdict == "aborted" => "skipped",
        Probe::Skip(why) => why,
        Probe::Run { disk } => match run_probe(dev, total, disk, st, stop) {
            Err(e) => {
                out["probe_error"] = json!(e);
                if e == "busy" { "busy" } else { "error" }
            }
            Ok(p) => {
                out["probe_points"] = json!(p.points);
                out["restore_failed"] = json!(p.restore_failed);
                if p.aborted {
                    verdict = "aborted";
                } else if let Some(from) = p.fake_from {
                    // most probes past the first bad one are bad: less real storage than
                    // reported; a few scattered ones: unreliable areas
                    if p.fake_share >= 0.9 {
                        verdict = "fake";
                        out["real_bytes"] = json!(p.real_bytes);
                        out["fake_from"] = json!(from);
                    } else if verdict != "fake" {
                        verdict = "errors";
                        out["probe_bad"] = json!(p.bad);
                    }
                } else if verdict == "fake" {
                    // every probe read back as written: what looked like a wrap-around is
                    // the same data stored twice
                    verdict = "ok";
                    wrap_at = None;
                } else if verdict == "ok_partial" {
                    verdict = "ok";
                }
                "done"
            }
        },
    };
    log(&format!("quick check {dev}: {verdict} (write probe: {probe_state})"));
    out.as_object_mut().unwrap().extend(json!({
        "verdict": verdict, "wrap_at": wrap_at, "first_bad": first_bad, "failed": failed,
        "points": points.len(), "wrap_checked": comparable, "total": total, "probe": probe_state, "phase": Value::Null,
        "aborted": verdict == "aborted", "progress": 100.0, "seconds": started.elapsed().as_secs(),
    }).as_object().unwrap().clone());
    finish(st, out);
}

// ------------------------------------------------------------------ write probe
//
// A fake drive's controller ignores the high address bits: past its real flash the
// addresses wrap around with a power-of-two period, or the writes are lost (f3probe
// models fakes the same way). A tagged block is written at points on a 1 GiB grid and at
// powers of two (all offset by PROBE_AT, which is probed too), so a wrap-around always
// lands on another probe: that probe then reads back a later tag. Every block written
// is backed up just before and restored afterwards in reverse order, which also
// restores the right data when two addresses hit the same flash.

const PROBE_BLOCK: usize = 4096;
/// offset of every probe and the first probe: inside the first 16 MiB, so the wrap
/// period of a small fake also lands on a probe
const PROBE_AT: u64 = 3 << 20;
const PROBE_GRID_MAX: u64 = 2048;

/// A raw device as the probe sees it (a fake one in the tests).
trait BlockDev {
    fn read_block(&mut self, at: u64, buf: &mut [u8]) -> bool;
    fn write_block(&mut self, at: u64, buf: &[u8]) -> bool;
}

impl BlockDev for fs::File {
    fn read_block(&mut self, at: u64, buf: &mut [u8]) -> bool {
        read_at(self, at, buf)
    }

    fn write_block(&mut self, at: u64, buf: &[u8]) -> bool {
        use std::io::{Seek, SeekFrom, Write};
        self.seek(SeekFrom::Start(at)).is_ok() && self.write_all(buf).is_ok()
    }
}

struct ProbeResult {
    points: usize,
    /// first probe that did not keep its data, and the share of bad probes from there on
    fake_from: Option<u64>,
    fake_share: f64,
    bad: usize,
    /// bytes from the start of the drive that kept their data (end of the last good probe
    /// before `fake_from`, whole MiB)
    real_bytes: u64,
    restore_failed: usize,
    aborted: bool,
}

fn probe_points(total: u64) -> Vec<u64> {
    let mut v = vec![PROBE_AT];
    v.extend((1..=PROBE_GRID_MAX).map(|g| (g << 30) + PROBE_AT));
    v.extend((24..63).map(|k| (1u64 << k) + PROBE_AT));
    v.retain(|&p| p + PROBE_BLOCK as u64 <= total);
    v.sort_unstable();
    v.dedup();
    v
}

/// Lock the volumes (Windows), open the device for writing and probe it.
fn run_probe(dev: &str, total: u64, disk: Option<u32>, st: &Mutex<Value>, stop: &AtomicBool) -> Result<ProbeResult, String> {
    #[cfg(windows)]
    let _lock = match disk {
        Some(n) => Some(lock_with_retry(n)?),
        None => None,
    };
    #[cfg(not(windows))]
    let _ = disk;
    let mut f = open_raw_rw(dev, true).map_err(|e| {
        // Linux O_EXCL: a partition of the drive is mounted
        if e.raw_os_error() == Some(16) { "busy".to_string() } else { e.to_string() }
    })?;
    Ok(write_probe(&mut f, total, st, stop))
}

#[cfg(windows)]
pub(crate) fn lock_with_retry(n: u32) -> Result<crate::windisk::VolumeLock, String> {
    // an antivirus or the indexer may hold a volume for a moment
    let mut last = String::new();
    for _ in 0..10 {
        match crate::windisk::lock_disk_volumes(n) {
            Ok(l) => return Ok(l),
            Err(e) => last = e,
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    Err(last)
}

/// Raw device for reading and writing, bypassing every cache; on Linux only when no
/// partition of it is mounted (O_EXCL, `alone`: for the first of several handles).
pub(crate) fn open_raw_rw(dev: &str, alone: bool) -> std::io::Result<fs::File> {
    let mut o = fs::OpenOptions::new();
    o.read(true).write(true);
    #[cfg(not(target_os = "linux"))]
    let _ = alone;
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        o.custom_flags(0x2000_0000 | 0x8000_0000); // FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        const O_DIRECT: i32 = if cfg!(any(target_arch = "aarch64", target_arch = "arm")) { 0o200000 } else { 0o40000 };
        const O_SYNC: i32 = 0o4010000;
        const O_EXCL: i32 = 0o200;
        // O_EXCL only means "not mounted" on a block device (a test image is a file)
        let excl = if alone && dev.starts_with("/dev/") { O_EXCL } else { 0 };
        o.custom_flags(O_DIRECT | O_SYNC | excl);
    }
    o.open(dev)
}

fn write_probe(dev: &mut impl BlockDev, total: u64, st: &Mutex<Value>, stop: &AtomicBool) -> ProbeResult {
    let pts = probe_points(total);
    let n = pts.len();
    let seed = splitmix(now() ^ u64::from(std::process::id()) ^ 0x5052_4F42);
    let mut io = Buf::new(PROBE_BLOCK).expect("4 KiB");
    // tag of probe i: its first 8 bytes identify it
    let first_word = |p: u64| splitmix(seed ^ (p / 8)).to_le_bytes();
    let owner: std::collections::HashMap<[u8; 8], usize> = pts.iter().enumerate().map(|(i, &p)| (first_word(p), i)).collect();
    let progress = |x: f64| update(st, json!({"progress": (300.0 + x * 700.0).round() / 10.0, "phase": "probe"}));
    // ---- write, each block backed up just before
    let mut backups: Vec<Option<Vec<u8>>> = Vec::with_capacity(n);
    let mut wrote = vec![false; n];
    for (i, &p) in pts.iter().enumerate() {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        backups.push(dev.read_block(p, io.get()).then(|| io.get().to_vec()));
        fill(io.get(), seed, p);
        wrote[i] = dev.write_block(p, io.get());
        if i % 16 == 0 {
            progress(i as f64 / n as f64 * 0.5);
        }
    }
    let done = backups.len();
    let aborted = done < n;
    // ---- read back: which probe's tag each one holds now
    #[derive(Clone, Copy, PartialEq)]
    enum Got { Tag(usize), Garbage }
    let mut got = vec![Got::Garbage; done];
    if !aborted {
        for (i, &p) in pts.iter().enumerate() {
            if wrote[i] && dev.read_block(p, io.get()) {
                let w: [u8; 8] = io.get()[..8].try_into().unwrap();
                if let Some(&j) = owner.get(&w) {
                    if bad_bytes(io.get(), seed, pts[j]) == 0 {
                        got[i] = Got::Tag(j);
                    }
                }
            }
            if i % 16 == 0 {
                progress(0.5 + i as f64 / n as f64 * 0.25);
            }
        }
    }
    // ---- restore, newest first: two addresses on the same flash end with the oldest data
    let mut restore_failed = 0;
    for i in (0..done).rev() {
        if let (true, Some(b)) = (wrote[i], &backups[i]) {
            io.get().copy_from_slice(b);
            if !dev.write_block(pts[i], io.get()) {
                restore_failed += 1;
            }
        }
        if i % 16 == 0 {
            progress(0.75 + (done - i) as f64 / done.max(1) as f64 * 0.2);
        }
    }
    if aborted {
        return ProbeResult { points: done, fake_from: None, fake_share: 0.0, bad: 0, real_bytes: 0, restore_failed, aborted };
    }
    // ---- judge: probes that read back the same tag share one piece of flash; only the
    // lowest of them can be real. A probe with no valid tag lost its data.
    let mut fake = vec![false; n];
    let mut readers: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    for i in 0..n {
        match got[i] {
            Got::Tag(j) => readers.entry(j).or_default().push(i),
            Got::Garbage => fake[i] = true,
        }
    }
    for r in readers.values() {
        let low = *r.iter().min().unwrap();
        for &i in r {
            fake[i] |= i != low;
        }
    }
    // the probes that kept their data still hold it after the restore
    for i in 0..n {
        if !fake[i] {
            if let Some(b) = &backups[i] {
                if !dev.read_block(pts[i], io.get()) || io.get() != &b[..] {
                    restore_failed += 1;
                }
            }
        }
    }
    let first = fake.iter().position(|&x| x);
    let bad = fake.iter().filter(|&&x| x).count();
    let (fake_share, real_bytes) = match first {
        Some(k) => {
            let share = fake[k..].iter().filter(|&&x| x).count() as f64 / (n - k) as f64;
            let good_end = (0..k).rev().find(|&i| !fake[i]).map_or(0, |i| pts[i] + PROBE_BLOCK as u64);
            (share, good_end >> 20 << 20)
        }
        None => (0.0, total),
    };
    progress(1.0);
    ProbeResult { points: n, fake_from: first.map(|k| pts[k]), fake_share, bad, real_bytes, restore_failed, aborted }
}

// ------------------------------------------------------------------ repair (limit a fake to its real size)

/// Label of the volume the repair creates.
const REPAIR_LABEL: &str = "FLASH";

/// Erase the drive and create one partition that ends inside its real storage
/// (`real_bytes`, from the write probe), formatted FAT32 (up to 32 GiB) or exFAT: the
/// fake drive then works as a smaller, honest one. Everything on it is deleted.
pub fn repair(dev: &str, disk: Option<u32>, real_bytes: u64, st: &Mutex<Value>) {
    let started = Instant::now();
    // 1 MiB before the partition, 1 MiB spare at its end
    let mb = (real_bytes >> 20).saturating_sub(2);
    if mb < 16 {
        return finish(st, json!({"error": "too little real storage"}));
    }
    let fs_name = if mb <= 32 << 10 { "fat32" } else { "exfat" };
    update(st, json!({"phase": "partition", "progress": 10.0}));
    let r = repair_run(dev, disk, mb, fs_name, st);
    log(&format!("repair {dev}: {mb} MiB {fs_name}: {r:?}"));
    match r {
        Ok(fs_used) => finish(st, json!({
            "verdict": "fixed", "size": mb << 20, "fs": fs_used, "label": REPAIR_LABEL,
            "progress": 100.0, "phase": Value::Null, "seconds": started.elapsed().as_secs(),
        })),
        Err(e) => finish(st, json!({"error": e, "phase": Value::Null})),
    }
}

/// Last lines of a tool's output, for the error message.
pub(crate) fn tail_lines(out: &str) -> String {
    let lines: Vec<&str> = out.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    lines[lines.len().saturating_sub(3)..].join(" / ")
}

#[cfg(windows)]
fn repair_run(_dev: &str, disk: Option<u32>, mb: u64, fs_name: &str, st: &Mutex<Value>) -> Result<String, String> {
    use std::process::Command;
    let n = disk.ok_or("no disk number")?;
    let script = std::env::temp_dir().join(format!("dg-repair-{}.txt", std::process::id()));
    fs::write(&script, format!(
        "select disk {n}\r\nclean\r\ncreate partition primary size={mb}\r\nformat fs={fs_name} quick label={REPAIR_LABEL}\r\nassign\r\nexit\r\n"
    )).map_err(|e| e.to_string())?;
    update(st, json!({"phase": "format", "progress": 40.0}));
    let mut cmd = Command::new("diskpart");
    cmd.arg("/s").arg(&script);
    let (rc, out) = crate::collector::run_capture(cmd, std::time::Duration::from_secs(600));
    let _ = fs::remove_file(&script);
    if rc != 0 {
        return Err(format!("diskpart {rc}: {}", tail_lines(&out)));
    }
    Ok(fs_name.to_string())
}

#[cfg(target_os = "linux")]
fn repair_run(dev: &str, _disk: Option<u32>, mb: u64, fs_name: &str, st: &Mutex<Value>) -> Result<String, String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    use std::time::Duration;
    // not while a partition of it is mounted
    drop(open_raw_rw(dev, true).map_err(|e| if e.raw_os_error() == Some(16) { "busy".to_string() } else { e.to_string() })?);
    let run = |cmd: Command, what: &str| -> Result<(), String> {
        let (rc, out) = crate::collector::run_capture(cmd, Duration::from_secs(600));
        if rc == 0 { Ok(()) } else { Err(format!("{what} {rc}: {}", tail_lines(&out))) }
    };
    // every tool is there before anything is erased
    let has = |tool: &str| ["/usr/sbin", "/sbin", "/usr/bin", "/bin"].iter().any(|d| Path::new(d).join(tool).is_file());
    for tool in ["wipefs", "sfdisk"] {
        if !has(tool) {
            return Err(format!("{tool} not found (util-linux)"));
        }
    }
    let fs_used = if fs_name == "exfat" && has("mkfs.exfat") { "exfat" } else { "fat32" };
    if fs_used == "fat32" && !has("mkfs.vfat") {
        return Err("mkfs.vfat not found: install dosfstools".into());
    }
    let mut c = Command::new("wipefs");
    c.args(["-a", dev]);
    run(c, "wipefs")?;
    let ty = if fs_name == "fat32" { "c" } else { "7" };
    let mut child = Command::new("sfdisk").args(["--wipe", "always", dev])
        .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("sfdisk: {e}"))?;
    child.stdin.take().unwrap().write_all(format!("label: dos\nstart=1MiB, size={mb}MiB, type={ty}\n").as_bytes()).map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("sfdisk: {}", tail_lines(&String::from_utf8_lossy(&out.stderr))));
    }
    let mut c = Command::new("udevadm");
    c.arg("settle");
    let _ = crate::collector::run_capture(c, Duration::from_secs(30));
    update(st, json!({"phase": "format", "progress": 40.0}));
    // /dev/sdb -> /dev/sdb1, /dev/mmcblk0 -> /dev/mmcblk0p1
    let part = if dev.ends_with(|c: char| c.is_ascii_digit()) { format!("{dev}p1") } else { format!("{dev}1") };
    let mut c = if fs_used == "exfat" {
        let mut c = Command::new("mkfs.exfat");
        c.args(["-n", REPAIR_LABEL, &part]);
        c
    } else {
        let mut c = Command::new("mkfs.vfat");
        c.args(["-F", "32", "-n", REPAIR_LABEL, &part]);
        c
    };
    c.stdin(Stdio::null());
    run(c, "mkfs")?;
    Ok(fs_used.to_string())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn repair_run(_dev: &str, _disk: Option<u32>, _mb: u64, _fs: &str, _st: &Mutex<Value>) -> Result<String, String> {
    Err("not supported on this system".into())
}

// ------------------------------------------------------------------ capacity test

/// A folder that is used through an open handle (Linux). The tests run as root on volumes
/// that other users can write to: whatever they put in its place, a link to a system
/// folder for example, is not where the files go.
pub(crate) struct Pinned {
    pub path: PathBuf,
    #[cfg(target_os = "linux")]
    _handle: fs::File,
}

#[cfg(target_os = "linux")]
pub(crate) const O_NOFOLLOW: i32 = if cfg!(any(target_arch = "aarch64", target_arch = "arm")) { 0o100000 } else { 0o400000 };

pub(crate) fn pin(dir: &Path) -> std::io::Result<Pinned> {
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::OpenOptionsExt;
        const O_DIRECTORY: i32 = if cfg!(any(target_arch = "aarch64", target_arch = "arm")) { 0o40000 } else { 0o200000 };
        let f = fs::OpenOptions::new().read(true).custom_flags(O_DIRECTORY | O_NOFOLLOW).open(dir)?;
        Ok(Pinned { path: PathBuf::from(format!("/proc/self/fd/{}", f.as_raw_fd())), _handle: f })
    }
    #[cfg(not(target_os = "linux"))]
    Ok(Pinned { path: dir.to_path_buf() })
}

/// The folder with the test files on the volume `root`; removes itself with them.
struct TestDir {
    name: PathBuf,
    dir: Pinned,
}

impl TestDir {
    fn create(root: &Path) -> std::io::Result<TestDir> {
        let name = root.join(TEST_DIR);
        // files that a crash left behind
        if let Ok(old) = pin(&name) {
            cleanup(&old.path, &name);
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::DirBuilderExt;
            let new = |p: &Path| fs::DirBuilder::new().mode(0o700).create(p);
            // never a folder that was already there: it may belong to somebody
            let name = match new(&name) {
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let other = root.join(format!("{TEST_DIR}-{:08x}", splitmix(now() ^ u64::from(std::process::id())) as u32));
                    new(&other)?;
                    other
                }
                r => r.map(|()| name)?,
            };
            Ok(TestDir { dir: pin(&name)?, name })
        }
        #[cfg(not(target_os = "linux"))]
        {
            fs::create_dir_all(&name)?;
            Ok(TestDir { dir: pin(&name)?, name })
        }
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        cleanup(&self.dir.path, &self.name);
    }
}

/// Deletes the test files in `dir`, then the folder by its name.
fn cleanup(dir: &Path, name: &Path) {
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "dgt") {
                let _ = fs::remove_file(p);
            }
        }
    }
    let _ = fs::remove_dir(name);
}

/// Fill the free space of the volume mounted at `root` (about `free` bytes) with test
/// files, read them back and compare. `used` = bytes in use on the volume before.
pub fn capacity_test(root: &Path, free: u64, used: u64, st: &Mutex<Value>, stop: &AtomicBool) {
    let started = Instant::now();
    let dir = match TestDir::create(root) {
        Ok(d) => d,
        Err(e) => return finish(st, json!({"error": e.to_string()})),
    };
    let Some(mut buf) = Buf::new(CHUNK) else {
        return finish(st, json!({"error": "out of memory"}));
    };
    let seed = splitmix(now() ^ u64::from(std::process::id()));
    let plan = free.saturating_sub(RESERVE) / CHUNK as u64 * CHUNK as u64;
    if plan < CHUNK as u64 {
        drop(dir);
        return finish(st, json!({"error": "not enough free space"}));
    }
    update(st, json!({"total": plan, "phase": "write"}));
    // ---- write
    let mut files: Vec<(PathBuf, u64)> = Vec::new();
    let (mut written, mut write_secs, mut min_w) = (0u64, 0f64, None::<f64>);
    // speed of every full chunk, in write order: the write map and the cache size
    let mut speeds: Vec<f64> = Vec::new();
    let mut write_error: Option<String> = None;
    let mut direct_all = true;
    'files: while written < plan && !stop.load(Ordering::SeqCst) {
        let path = dir.dir.path.join(format!("{:04}.dgt", files.len() + 1));
        let mut d = match open_direct(&path, true, false) {
            Ok(d) => d,
            Err(e) => {
                if !is_disk_full(&e) {
                    write_error = Some(e.to_string());
                }
                break;
            }
        };
        direct_all &= d.direct;
        let (mut len, mut full) = (0u64, false);
        while len < FILE_SIZE && written < plan && !stop.load(Ordering::SeqCst) {
            let n = (plan - written).min(CHUNK as u64) as usize;
            fill(&mut buf.get()[..n], seed, written);
            let t0 = Instant::now();
            let r = std::io::Write::write(&mut d.f, &buf.get()[..n]);
            let secs = t0.elapsed().as_secs_f64();
            let k = match r {
                Ok(k) => k - k % ALIGN, // a partial direct write ends on a sector
                Err(e) => {
                    if !is_disk_full(&e) {
                        write_error = Some(e.to_string());
                    }
                    0
                }
            };
            len += k as u64;
            written += k as u64;
            write_secs += secs;
            if k == CHUNK && secs > 0.0 {
                let s = CHUNK as f64 / 1e6 / secs;
                min_w = Some(min_w.map_or(s, |m: f64| m.min(s)));
                speeds.push(s);
            }
            update(st, json!({
                "written": written, "progress": (written as f64 / plan as f64 * 500.0).round() / 10.0,
                "write_mbps": mbps(written, write_secs),
            }));
            if k < n {
                full = true; // the volume is full (or the write failed)
                break;
            }
        }
        if !d.direct {
            let _ = d.f.sync_all();
        }
        drop(d);
        files.push((path, len));
        if full {
            break 'files;
        }
    }
    if !direct_all {
        drop_cache();
    }
    let aborted = stop.load(Ordering::SeqCst);
    // ---- verify (a stop ends the test: nothing is checked)
    let (mut verified, mut bad, mut read_secs, mut first_bad) = (0u64, 0u64, 0f64, None::<u64>);
    let mut bad_after_first = 0u64;
    if !aborted {
        update(st, json!({"phase": "verify"}));
        let mut pos = 0u64;
        for (path, len) in &files {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            let mut d = match open_direct(path, false, false) {
                Ok(d) => d,
                Err(_) => {
                    // a whole file lost
                    first_bad.get_or_insert(pos);
                    bad += len;
                    bad_after_first += len;
                    verified += len;
                    pos += len;
                    continue;
                }
            };
            let mut off = 0u64;
            while off < *len && !stop.load(Ordering::SeqCst) {
                let n = (*len - off).min(CHUNK as u64) as usize;
                let t0 = Instant::now();
                let ok = std::io::Read::read_exact(&mut d.f, &mut buf.get()[..n]).is_ok();
                read_secs += t0.elapsed().as_secs_f64();
                let b = if ok { bad_bytes(&buf.get()[..n], seed, pos + off) } else { n as u64 };
                if b > 0 {
                    first_bad.get_or_insert(pos + off);
                }
                if first_bad.is_some() {
                    bad_after_first += b;
                }
                bad += b;
                off += n as u64;
                verified += n as u64;
                update(st, json!({
                    "verified": verified, "bad": bad, "first_bad": first_bad,
                    "progress": 50.0 + (verified as f64 / written.max(1) as f64 * 500.0).round() / 10.0,
                    "read_mbps": mbps(verified, read_secs),
                }));
            }
            pos += len;
        }
    }
    drop(dir);
    let aborted = stop.load(Ordering::SeqCst);
    // nearly everything after the first bad sector is bad: the drive has less real
    // space than it reports (fake capacity); otherwise: scattered data loss
    let fake = first_bad.is_some_and(|fb| {
        let after = written.saturating_sub(fb);
        after > 0 && bad_after_first as f64 / after as f64 > 0.9
    });
    let verdict = if aborted {
        "aborted"
    } else if bad > 0 && fake {
        "fake"
    } else if bad > 0 {
        "errors"
    } else if write_error.is_some() {
        "write_error"
    } else {
        "ok"
    };
    log(&format!("capacity test {}: {verdict}, {written} bytes written, {bad} bad", root.display()));
    let prof = write_profile(&speeds);
    finish(st, json!({
        "wmap": prof.map, "wmedian_mbps": prof.median, "cache_bytes": prof.cache_bytes, "steady_mbps": prof.steady,
        "verdict": verdict, "aborted": aborted, "written": written, "verified": verified, "bad": bad,
        "ok_bytes": verified.saturating_sub(bad), "first_bad": first_bad, "used_before": used,
        // the real size of a fake: what was in use + what was written before the first bad sector
        "real_estimate": if fake { first_bad.map(|fb| used + fb) } else { None },
        "write_mbps": mbps(written, write_secs), "min_write_mbps": min_w.map(|m| (m * 10.0).round() / 10.0),
        "read_mbps": mbps(verified, read_secs), "write_error": write_error,
        "progress": 100.0, "phase": Value::Null, "seconds": started.elapsed().as_secs(),
    }));
}

struct WriteProfile {
    map: Vec<f64>,
    median: Option<f64>,
    cache_bytes: Option<u64>,
    steady: Option<f64>,
}

fn median(v: &[f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    Some(s[s.len() / 2])
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// Cells of the write map (like the read test's).
const WMAP_CELLS: usize = 100;
/// a cache shows only on a test this long (chunks of 4 MiB): 256 MiB
const CACHE_MIN_CHUNKS: usize = 64;

/// Write speed along the test (median per cell), and the size of a fast cache at the
/// start: many drives write the first GBs to fast SLC cache, then drop to the speed of
/// their real flash (the speed that counts when filming or copying a lot).
fn write_profile(speeds: &[f64]) -> WriteProfile {
    let n = speeds.len();
    let cells = WMAP_CELLS.min(n);
    let map: Vec<f64> = (0..cells)
        .filter_map(|c| median(&speeds[c * n / cells..((c + 1) * n / cells).max(c * n / cells + 1)]).map(round1))
        .collect();
    let mut prof = WriteProfile { map, median: median(speeds).map(round1), cache_bytes: None, steady: None };
    if n < CACHE_MIN_CHUNKS {
        return prof;
    }
    // steady speed: the second half; fast start: the first 16 chunks (64 MiB)
    let (Some(steady), Some(start)) = (median(&speeds[n / 2..]), median(&speeds[..16])) else { return prof };
    prof.steady = Some(round1(steady));
    if start < steady * 1.6 {
        return prof; // no cache to speak of: the same speed throughout
    }
    // the cache ends where the speed (median of 8 chunks) falls halfway to the steady speed
    let mid = (start + steady) / 2.0;
    if let Some(end) = (0..n.saturating_sub(8)).find(|&i| median(&speeds[i..i + 8]).is_some_and(|m| m < mid)) {
        prof.cache_bytes = Some((end * CHUNK) as u64);
    }
    prof
}

// ------------------------------------------------------------------ speed test

const SPEED_FILE: u64 = 256 << 20;
const RANDOM_SECS: f64 = 4.0;
const RANDOM_MAX_OPS: u64 = 40_000;

/// Sequential write / read and random 4 KiB read / write in one temporary file.
pub fn speed_test(root: &Path, free: u64, st: &Mutex<Value>, stop: &AtomicBool) {
    let started = Instant::now();
    let size = SPEED_FILE.min(free.saturating_sub(RESERVE) / 2) / CHUNK as u64 * CHUNK as u64;
    if size < 16 << 20 {
        return finish(st, json!({"error": "not enough free space"}));
    }
    let dir = match TestDir::create(root) {
        Ok(d) => d,
        Err(e) => return finish(st, json!({"error": e.to_string()})),
    };
    let result = speed_run(&dir.dir.path.join("speed.dgt"), size, st, stop);
    drop(dir);
    match result {
        Ok(mut v) => {
            let aborted = stop.load(Ordering::SeqCst);
            v["aborted"] = json!(aborted);
            v["size"] = json!(size);
            v["seconds"] = json!(started.elapsed().as_secs());
            v["progress"] = json!(100.0);
            v["phase"] = Value::Null;
            log(&format!("speed test {}: {v}", root.display()));
            finish(st, v);
        }
        Err(e) => finish(st, json!({"error": e})),
    }
}

fn speed_run(path: &Path, size: u64, st: &Mutex<Value>, stop: &AtomicBool) -> Result<Value, String> {
    use std::io::{Read, Seek, SeekFrom, Write};
    let mut buf = Buf::new(CHUNK).ok_or("out of memory")?;
    let seed = splitmix(now());
    // sequential write
    update(st, json!({"phase": "seq_write"}));
    let mut d = open_direct(path, true, false).map_err(|e| e.to_string())?;
    let direct = d.direct;
    let t0 = Instant::now();
    let mut pos = 0u64;
    while pos < size && !stop.load(Ordering::SeqCst) {
        fill(buf.get(), seed, pos);
        d.f.write_all(buf.get()).map_err(|e| e.to_string())?;
        pos += CHUNK as u64;
        update(st, json!({"progress": (pos as f64 / size as f64 * 400.0).round() / 10.0}));
    }
    d.f.sync_all().map_err(|e| e.to_string())?;
    let seq_write = mbps(pos, t0.elapsed().as_secs_f64());
    drop(d);
    if stop.load(Ordering::SeqCst) {
        return Ok(json!({"seq_write": seq_write}));
    }
    if !direct {
        drop_cache();
    }
    // sequential read
    update(st, json!({"phase": "seq_read", "seq_write": seq_write}));
    let mut d = open_direct(path, false, false).map_err(|e| e.to_string())?;
    let t0 = Instant::now();
    let mut pos = 0u64;
    while pos < size && !stop.load(Ordering::SeqCst) {
        d.f.read_exact(buf.get()).map_err(|e| e.to_string())?;
        pos += CHUNK as u64;
        update(st, json!({"progress": 40.0 + (pos as f64 / size as f64 * 300.0).round() / 10.0}));
    }
    let seq_read = mbps(pos, t0.elapsed().as_secs_f64());
    // random 4 KiB: meaningless through the page cache, so only with direct I/O
    let (mut iops_read, mut iops_write) = (None, None);
    if direct && !stop.load(Ordering::SeqCst) {
        let blocks = size / ALIGN as u64;
        let mut rng = seed | 1;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng % blocks * ALIGN as u64
        };
        update(st, json!({"phase": "rnd_read", "seq_read": seq_read}));
        let t0 = Instant::now();
        let mut ops = 0u64;
        while t0.elapsed().as_secs_f64() < RANDOM_SECS && ops < RANDOM_MAX_OPS && !stop.load(Ordering::SeqCst) {
            d.f.seek(SeekFrom::Start(next())).map_err(|e| e.to_string())?;
            d.f.read_exact(&mut buf.get()[..ALIGN]).map_err(|e| e.to_string())?;
            ops += 1;
            if ops % 256 == 0 {
                update(st, json!({"progress": 70.0 + (t0.elapsed().as_secs_f64() / RANDOM_SECS * 150.0).min(150.0).round() / 10.0}));
            }
        }
        iops_read = Some((ops as f64 / t0.elapsed().as_secs_f64()).round());
        drop(d);
        // random write, every write committed to the drive (write-through / O_DSYNC)
        update(st, json!({"phase": "rnd_write", "iops_read": iops_read}));
        let mut d = open_direct(path, true, true).map_err(|e| e.to_string())?;
        let t0 = Instant::now();
        let mut ops = 0u64;
        while t0.elapsed().as_secs_f64() < RANDOM_SECS && ops < RANDOM_MAX_OPS && !stop.load(Ordering::SeqCst) {
            let at = next();
            fill(&mut buf.get()[..ALIGN], seed, at);
            d.f.seek(SeekFrom::Start(at)).map_err(|e| e.to_string())?;
            d.f.write_all(&buf.get()[..ALIGN]).map_err(|e| e.to_string())?;
            ops += 1;
            if ops % 64 == 0 {
                update(st, json!({"progress": 85.0 + (t0.elapsed().as_secs_f64() / RANDOM_SECS * 150.0).min(150.0).round() / 10.0}));
            }
        }
        iops_write = Some((ops as f64 / t0.elapsed().as_secs_f64()).round());
    }
    Ok(json!({"seq_write": seq_write, "seq_read": seq_read, "iops_read": iops_read, "iops_write": iops_write, "direct": direct}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pattern_round_trip() {
        let mut b = vec![0u8; 3 * ALIGN];
        fill(&mut b, 7, 1 << 20);
        assert_eq!(bad_bytes(&b, 7, 1 << 20), 0);
        // the same data at another position (wrap-around) is all bad
        assert_eq!(bad_bytes(&b, 7, 2 << 20), 3 * ALIGN as u64);
        b[ALIGN + 5] ^= 1;
        assert_eq!(bad_bytes(&b, 7, 1 << 20), ALIGN as u64);
    }

    #[test]
    fn capacity_test_in_temp_dir() {
        let root = std::env::temp_dir().join(format!("dg-cap-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let st = Mutex::new(json!({"running": true}));
        let stop = AtomicBool::new(false);
        // 40 MiB "free": 24 MiB is written after the reserve
        capacity_test(&root, 40 << 20, 0, &st, &stop);
        let v = st.lock().unwrap().clone();
        assert_eq!(v["verdict"], "ok", "{v}");
        assert_eq!(v["bad"], 0);
        assert_eq!(v["written"], 24 << 20);
        assert!(!root.join(TEST_DIR).exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn quick_check_finds_wrap_around() {
        use std::io::{Seek, SeekFrom, Write};
        let path = std::env::temp_dir().join(format!("dg-quick-{}.img", std::process::id()));
        let mut start = vec![0u8; WIN];
        fill(&mut start, 3, 0);
        {
            let mut f = fs::File::create(&path).unwrap();
            f.set_len(4 << 30).unwrap();
            f.write_all(&start).unwrap();
            // a "4 GB" drive with 2 GiB of real flash: its first sectors again at 2 GiB
            f.seek(SeekFrom::Start(2 << 30)).unwrap();
            f.write_all(&start).unwrap();
        }
        let run = || {
            let st = Mutex::new(json!({"running": true}));
            quick_check(path.to_str().unwrap(), 4 << 30, Probe::Skip("unsupported"), &st, &AtomicBool::new(false));
            let v = st.lock().unwrap().clone();
            v
        };
        let v = run();
        assert_eq!(v["verdict"], "fake", "{v}");
        assert_eq!(v["wrap_at"], 2u64 << 30);
        // an honest drive
        fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(1 << 30).unwrap();
        {
            let mut f = fs::OpenOptions::new().write(true).open(&path).unwrap();
            f.set_len(4 << 30).unwrap();
            f.write_all(&start).unwrap();
        }
        assert_eq!(run()["verdict"], "ok");
        let _ = fs::remove_file(&path);
    }

    /// A drive in memory: `real` bytes of flash; past them the addresses wrap around
    /// (period `real`) or, with `lose`, writes vanish and reads return zeros.
    struct FakeDev {
        real: u64,
        lose: bool,
        blocks: std::collections::HashMap<u64, Vec<u8>>,
        bad: Vec<u64>,
    }

    impl FakeDev {
        fn new(real: u64, lose: bool) -> FakeDev {
            FakeDev { real, lose, blocks: Default::default(), bad: Vec::new() }
        }

        fn phys(&self, at: u64) -> Option<u64> {
            if at >= self.real && self.lose { None } else { Some(at % self.real) }
        }

        /// every probe point holds known data before the probe
        fn seed(&mut self, total: u64) {
            for p in probe_points(total) {
                let mut b = vec![0u8; PROBE_BLOCK];
                fill(&mut b, 99, p);
                if let Some(ph) = self.phys(p) {
                    self.blocks.insert(ph, b);
                }
            }
        }
    }

    impl BlockDev for FakeDev {
        fn read_block(&mut self, at: u64, buf: &mut [u8]) -> bool {
            match self.phys(at) {
                Some(p) => buf.copy_from_slice(self.blocks.get(&p).map_or(&[0u8; PROBE_BLOCK][..], |b| &b[..])),
                None => buf.fill(0),
            }
            true
        }

        fn write_block(&mut self, at: u64, buf: &[u8]) -> bool {
            if let Some(p) = self.phys(at) {
                let mut b = buf.to_vec();
                if self.bad.contains(&p) {
                    b[100] ^= 0xFF; // a weak block: the data comes back damaged
                }
                self.blocks.insert(p, b);
            }
            true
        }
    }

    fn probe(dev: &mut FakeDev, total: u64) -> ProbeResult {
        let st = Mutex::new(json!({"running": true}));
        write_probe(dev, total, &st, &AtomicBool::new(false))
    }

    const GIB: u64 = 1 << 30;

    #[test]
    fn write_probe_honest_drive_keeps_its_data() {
        let total = 64 * GIB;
        let mut dev = FakeDev::new(total, false);
        dev.seed(total);
        let before = dev.blocks.clone();
        let r = probe(&mut dev, total);
        assert!(r.fake_from.is_none() && r.bad == 0 && r.restore_failed == 0 && !r.aborted);
        assert_eq!(r.real_bytes, total);
        assert_eq!(dev.blocks, before, "every block restored");
    }

    #[test]
    fn write_probe_finds_wrap_around() {
        // "128 GB" with 8 GiB of flash
        let total = 128 * GIB;
        let mut dev = FakeDev::new(8 * GIB, false);
        dev.seed(total);
        let before = dev.blocks.clone();
        let r = probe(&mut dev, total);
        assert_eq!(r.fake_from, Some(8 * GIB + PROBE_AT));
        assert!(r.fake_share >= 0.9, "{}", r.fake_share);
        assert_eq!(r.real_bytes, (7 * GIB + PROBE_AT + PROBE_BLOCK as u64) >> 20 << 20);
        assert_eq!(r.restore_failed, 0);
        assert_eq!(dev.blocks, before, "the oldest data is back on every piece of flash");
        // a small fake: 512 MiB that says 64 GB
        let mut dev = FakeDev::new(512 << 20, false);
        let r = probe(&mut dev, 64 * GIB);
        assert_eq!(r.fake_from, Some((512 << 20) + PROBE_AT));
        assert_eq!(r.real_bytes, ((256 << 20) + PROBE_AT + PROBE_BLOCK as u64) >> 20 << 20);
    }

    #[test]
    fn write_probe_finds_lost_writes() {
        // 7.5 GiB of flash, writes past it vanish
        let total = 32 * GIB;
        let mut dev = FakeDev::new(15 * GIB / 2, true);
        dev.seed(total);
        let r = probe(&mut dev, total);
        assert_eq!(r.fake_from, Some(8 * GIB + PROBE_AT));
        assert!(r.fake_share >= 0.9);
        assert_eq!(r.real_bytes, (7 * GIB + PROBE_AT + PROBE_BLOCK as u64) >> 20 << 20);
    }

    #[test]
    fn write_probe_weak_block_is_not_a_fake() {
        let total = 64 * GIB;
        let mut dev = FakeDev::new(total, false);
        dev.bad.push(10 * GIB + PROBE_AT);
        let r = probe(&mut dev, total);
        assert_eq!(r.fake_from, Some(10 * GIB + PROBE_AT));
        assert_eq!(r.bad, 1);
        assert!(r.fake_share < 0.9);
    }

    #[test]
    fn write_profile_finds_the_cache() {
        // 2 GiB at 80 MB/s, then 30 GiB at 20 MB/s
        let mut v = vec![80.0; 512];
        v.extend(vec![20.0; 7680]);
        let p = write_profile(&v);
        assert_eq!(p.map.len(), 100);
        assert_eq!(p.steady, Some(20.0));
        let cache = p.cache_bytes.unwrap();
        assert!(cache.abs_diff(2 * GIB) <= 8 * CHUNK as u64, "{cache}");
        // the same speed throughout: no cache
        let p = write_profile(&vec![30.0; 1000]);
        assert_eq!(p.cache_bytes, None);
        assert_eq!(p.steady, Some(30.0));
        assert!(write_profile(&[]).map.is_empty());
    }

    #[test]
    fn quick_check_write_probe_on_an_image() {
        let path = std::env::temp_dir().join(format!("dg-probe-{}.img", std::process::id()));
        fs::File::create(&path).unwrap().set_len(2 * GIB).unwrap();
        let st = Mutex::new(json!({"running": true}));
        quick_check(path.to_str().unwrap(), 2 * GIB, Probe::Run { disk: None }, &st, &AtomicBool::new(false));
        let v = st.lock().unwrap().clone();
        assert_eq!(v["probe"], "done", "{v}");
        assert_eq!(v["verdict"], "ok", "{v}");
        assert_eq!(v["restore_failed"], 0);
        // the image is all zeros again
        let mut b = vec![1u8; PROBE_BLOCK];
        let mut f = fs::File::open(&path).unwrap();
        for p in probe_points(2 * GIB) {
            assert!(read_at(&mut f, p, &mut b) && b.iter().all(|&x| x == 0), "{p}");
        }
        drop(f);
        let _ = fs::remove_file(&path);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn links_lead_nowhere() {
        let root = std::env::temp_dir().join(format!("dg-links-{}", std::process::id()));
        let other = root.join("other");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("0001.dgt"), "keep").unwrap();
        std::os::unix::fs::symlink(&other, root.join(TEST_DIR)).unwrap();
        let t = TestDir::create(&root).unwrap();
        assert_ne!(t.name, root.join(TEST_DIR));
        // the folder is replaced while the test runs
        fs::rename(&t.name, root.join("moved")).unwrap();
        std::os::unix::fs::symlink(&other, &t.name).unwrap();
        open_direct(&t.dir.path.join("0002.dgt"), true, false).unwrap();
        assert!(root.join("moved/0002.dgt").exists() && !other.join("0002.dgt").exists());
        std::os::unix::fs::symlink(other.join("0001.dgt"), t.dir.path.join("0003.dgt")).unwrap();
        assert!(open_direct(&t.dir.path.join("0003.dgt"), true, false).is_err());
        assert!(open_direct(&t.dir.path.join("0003.dgt"), true, true).is_err());
        drop(t);
        assert_eq!(fs::read(other.join("0001.dgt")).unwrap(), b"keep");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn speed_test_in_temp_dir() {
        let root = std::env::temp_dir().join(format!("dg-speed-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let st = Mutex::new(json!({"running": true}));
        speed_test(&root, 48 << 20, &st, &AtomicBool::new(false));
        let v = st.lock().unwrap().clone();
        assert!(v["error"].is_null(), "{v}");
        assert!(v["seq_write"].as_f64().unwrap() > 0.0 && v["seq_read"].as_f64().unwrap() > 0.0, "{v}");
        assert!(v["iops_read"].as_f64().unwrap() > 0.0 && v["iops_write"].as_f64().unwrap() > 0.0, "{v}");
        assert!(!root.join(TEST_DIR).exists());
        let _ = fs::remove_dir_all(&root);
    }
}
