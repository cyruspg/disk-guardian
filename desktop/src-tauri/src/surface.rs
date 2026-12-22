//! Surface test and sector repair, on the raw device:
//!
//! - surface test: goes over the whole drive (or a part of it), two blocks at a time on
//!   SSDs, and narrows every bad block down to 4 KiB, so the exact bad places are known.
//!   Read only, or writing: see Mode.
//! - quick fix: repairs only the places already known to be bad (from the last test and
//!   from the drive's own SMART logs) instead of scanning everything. A bad sector is
//!   read again several times to save its data and is then rewritten: the write makes the
//!   drive replace the sector with a spare one. Only what stays unreadable is lost.
//!
//! What the quick fix and the refresh may write: a block's own data, or zeros in the
//! sectors of it that cannot be read. Every place is read again first, so a wrong
//! position (an old test, a misread log) is found readable and left alone.

use serde_json::{json, Value};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::collector::log;
use crate::flashtest::{finish, update, Buf};

/// smallest piece looked at: the physical sector of current drives
const UNIT: u64 = 4096;
const CHUNK: usize = 4 << 20;
const MID: usize = 64 << 10;
/// single 4 KiB failures looked for in one 4 MiB block; past them whole 64 KiB pieces
/// count as bad (a failing read can take seconds, a dead zone would take days)
const FINE_BUDGET: usize = 32;
/// bad areas kept in a result
const BAD_KEEP: usize = 1000;
/// Cells of the read test speed map.
const MAP_CELLS: usize = 100;
/// Squares of the block view.
const VIEW_CELLS: usize = 800;
/// map values that are not a speed
const CELL_BAD: i64 = -1;
const CELL_REPAIRED: i64 = -2;

// ------------------------------------------------------------------ device

/// A raw device (one in memory in the tests).
trait RawDev {
    fn read_at(&mut self, at: u64, buf: &mut [u8]) -> io::Result<()>;
    fn write_at(&mut self, at: u64, buf: &[u8]) -> io::Result<()>;
}

impl RawDev for std::fs::File {
    fn read_at(&mut self, at: u64, buf: &mut [u8]) -> io::Result<()> {
        use std::io::{Read, Seek, SeekFrom};
        #[cfg(debug_assertions)]
        faults::read(at, buf.len())?;
        self.seek(SeekFrom::Start(at))?;
        self.read_exact(buf)
    }

    fn write_at(&mut self, at: u64, buf: &[u8]) -> io::Result<()> {
        use std::io::{Seek, SeekFrom, Write};
        self.seek(SeekFrom::Start(at))?;
        self.write_all(buf)?;
        #[cfg(debug_assertions)]
        faults::written(at, buf.len());
        Ok(())
    }
}

/// Development only: makes sectors of a virtual test disk unreadable, for systems without
/// scsi_debug. DG_FAULTS names a file with one 512-byte sector number per line; writing a
/// sector heals it, unless its line starts with "!". A line "slow 50" makes every read
/// take 50 ms longer.
#[cfg(debug_assertions)]
mod faults {
    use std::sync::Mutex;
    static LOCK: Mutex<()> = Mutex::new(());

    fn lines() -> Option<(std::ffi::OsString, Vec<String>)> {
        let path = std::env::var_os("DG_FAULTS")?;
        let text = std::fs::read_to_string(&path).ok()?;
        Some((path, text.lines().map(str::to_string).collect()))
    }

    fn inside(line: &str, at: u64, len: usize) -> bool {
        line.trim_start_matches('!').trim().parse::<u64>().is_ok_and(|n| n * 512 + 512 > at && n * 512 < at + len as u64)
    }

    pub fn read(at: u64, len: usize) -> std::io::Result<()> {
        let _guard = LOCK.lock().unwrap();
        let found = lines();
        if let Some(ms) = found.iter().flat_map(|f| &f.1).find_map(|l| l.strip_prefix("slow ")?.parse().ok()) {
            std::thread::sleep(std::time::Duration::from_millis(ms));
        }
        match found {
            Some((_, l)) if l.iter().any(|x| inside(x, at, len)) => Err(std::io::Error::from_raw_os_error(if cfg!(windows) { 23 } else { 61 })),
            _ => Ok(()),
        }
    }

    pub fn written(at: u64, len: usize) {
        let _guard = LOCK.lock().unwrap();
        if let Some((path, l)) = lines() {
            let left: Vec<&str> = l.iter().filter(|x| x.starts_with('!') || !inside(x, at, len)).map(String::as_str).collect();
            if left.len() < l.len() {
                let _ = std::fs::write(path, left.join("\n"));
            }
        }
    }
}

/// Open for reading, past the system cache.
fn open_read(dev: &str) -> io::Result<std::fs::File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).custom_flags(0x2000_0000).open(dev) // FILE_FLAG_NO_BUFFERING
    }
    #[cfg(not(windows))]
    {
        crate::flashtest::open_raw(dev)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Fail {
    /// the drive answered: this sector cannot be read
    Media,
    /// the drive is not there any more
    Gone,
    /// anything else (timeout, reset, refused): says nothing about the sector
    Other,
}

fn classify(e: &io::Error) -> Fail {
    if e.kind() == io::ErrorKind::UnexpectedEof {
        return Fail::Gone; // Linux: a removed device has size 0
    }
    let Some(code) = e.raw_os_error() else { return Fail::Other };
    if cfg!(windows) {
        match code {
            // CRC, SECTOR_NOT_FOUND, READ_FAULT, DEVICE_HARDWARE_ERROR, IO_DEVICE
            23 | 27 | 30 | 483 | 1117 => Fail::Media,
            // FILE_NOT_FOUND, NOT_READY, DEV_NOT_EXIST, NO_SUCH_DEVICE, NO_MEDIA_IN_DRIVE, DEVICE_NOT_CONNECTED
            2 | 21 | 55 | 433 | 1112 | 1167 => Fail::Gone,
            _ => Fail::Other,
        }
    } else {
        match code {
            5 | 61 | 84 => Fail::Media,       // EIO, ENODATA (medium error), EILSEQ
            6 | 19 | 123 => Fail::Gone,       // ENXIO, ENODEV, ENOMEDIUM
            _ => Fail::Other,
        }
    }
}

/// A 512-byte read refused by a drive with 4096-byte sectors (INVALID_PARAMETER / EINVAL).
fn too_small(e: &io::Error) -> bool {
    e.raw_os_error() == Some(if cfg!(windows) { 87 } else { 22 })
}

/// A place that can be read: when it cannot be read any more, the drive has a problem
/// (unplugged, hanging), not the sector being looked at.
fn find_control(dev: &mut dyn RawDev, total: u64, buf: &mut [u8]) -> Option<u64> {
    (0..16u64).map(|i| total / 16 * i / UNIT * UNIT).find(|&p| p + UNIT <= total && dev.read_at(p, &mut buf[..UNIT as usize]).is_ok())
}

fn alive(dev: &mut dyn RawDev, control: Option<u64>, buf: &mut [u8]) -> bool {
    let Some(at) = control else { return false };
    for i in 0..3 {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(if cfg!(test) { 1 } else { 300 }));
        }
        if dev.read_at(at, &mut buf[..UNIT as usize]).is_ok() {
            return true;
        }
    }
    false
}

/// Sorted, overlapping and touching ranges joined.
fn merge(mut v: Vec<(u64, u64)>) -> Vec<(u64, u64)> {
    v.sort_unstable();
    let mut out: Vec<(u64, u64)> = Vec::with_capacity(v.len());
    for (at, len) in v {
        match out.last_mut() {
            Some(l) if at <= l.0 + l.1 => l.1 = l.1.max(at + len - l.0),
            _ => out.push((at, len)),
        }
    }
    out
}

fn ranges_json(v: &[(u64, u64)]) -> Value {
    Value::Array(v.iter().take(BAD_KEEP).map(|r| json!([r.0, r.1])).collect())
}

/// `[[offset, length], ..]` of a result.
pub fn ranges_of(v: &Value) -> Vec<(u64, u64)> {
    v.as_array().into_iter().flatten().filter_map(|r| Some((r.get(0)?.as_u64()?, r.get(1)?.as_u64()?))).collect()
}

/// The bad 4 KiB blocks of a block that failed as a whole. Nothing is found when it
/// works in pieces (a one-time error).
fn narrow(dev: &mut dyn RawDev, pass: Pass, at: u64, len: usize, buf: &mut [u8], stop: &AtomicBool) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    let mut budget = FINE_BUDGET;
    let mut off = 0;
    while off < len && !stop.load(Ordering::SeqCst) {
        let n = MID.min(len - off);
        let base = at + off as u64;
        off += n;
        if piece(dev, pass, base, &mut buf[..n]).is_ok() {
            continue;
        }
        let mut u = 0;
        while u < n {
            if budget == 0 {
                out.push((base + u as u64, (n - u) as u64));
                break;
            }
            let m = (UNIT as usize).min(n - u);
            if piece(dev, pass, base + u as u64, &mut buf[..m]).is_err() {
                out.push((base + u as u64, m as u64));
                budget -= 1;
            }
            u += m;
        }
    }
    merge(out)
}

// ------------------------------------------------------------------ surface test

/// Blocks read at the same time. Measured (bench_readers): two make NVMe drives 10 to 70 %
/// faster, the fast ones most, and more than two add nothing. A hard disk or a USB stick
/// reads one block after the other anyway.
pub fn workers_for(media: &str, usb: bool) -> usize {
    if media == "ssd" && !usb { 2 } else { 1 }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Read,
    /// overwrite everything (all data lost)
    Write,
    /// overwrite everything, then read it back and compare (all data lost)
    WriteRead,
    /// read every block, write the same data back and check it (the data stays)
    Refresh,
    /// overwrite with alternating bits, then with zeros, then check (all data lost)
    Reinit,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Mode> {
        Some(match s {
            "read" => Mode::Read,
            "write" => Mode::Write,
            "write_read" => Mode::WriteRead,
            "refresh" => Mode::Refresh,
            "reinit" => Mode::Reinit,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Read => "read",
            Mode::Write => "write",
            Mode::WriteRead => "write_read",
            Mode::Refresh => "refresh",
            Mode::Reinit => "reinit",
        }
    }

    pub fn writes(self) -> bool {
        self != Mode::Read
    }

    pub fn destroys(self) -> bool {
        matches!(self, Mode::Write | Mode::WriteRead | Mode::Reinit)
    }

    fn passes(self, o: &Options) -> Vec<Pass> {
        let p = o.pattern;
        match self {
            Mode::Read => vec![Pass::Read],
            Mode::Write => vec![Pass::Write(p)],
            Mode::WriteRead => vec![Pass::Write(p), Pass::Verify(p)],
            Mode::Refresh => vec![Pass::Refresh],
            Mode::Reinit => {
                // the last cycle leaves zeros; the ones before it flip every bit
                let mut v: Vec<Pass> = (1..o.level).map(|i| Pass::Write(if i % 2 == 1 { Pattern::Alternate } else { Pattern::One })).collect();
                v.extend([Pass::Write(Pattern::Zero), Pass::Verify(Pattern::Zero)]);
                v
            }
        }
    }
}

/// What a write test writes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pattern {
    Zero,
    One,
    /// 55 AA 55 AA..
    Alternate,
    /// every 8 bytes depend on the seed and their position: also shows data that comes
    /// back from the wrong place
    Random(u64),
}

impl Pattern {
    pub fn parse(s: &str) -> Pattern {
        match s {
            "zero" => Pattern::Zero,
            "one" => Pattern::One,
            "alternate" => Pattern::Alternate,
            _ => Pattern::Random(crate::collector::now().wrapping_mul(0x9E37_79B9_7F4A_7C15)),
        }
    }

    fn fill(self, buf: &mut [u8], at: u64) {
        match self {
            Pattern::Zero => buf.fill(0),
            Pattern::One => buf.fill(0xFF),
            Pattern::Alternate => buf.chunks_exact_mut(2).for_each(|w| w.copy_from_slice(&[0x55, 0xAA])),
            Pattern::Random(seed) => crate::flashtest::fill(buf, seed, at),
        }
    }

    fn holds(self, buf: &[u8], at: u64) -> bool {
        let mut want = [0u8; UNIT as usize];
        buf.chunks(UNIT as usize).enumerate().all(|(i, b)| {
            self.fill(&mut want[..b.len()], at + i as u64 * UNIT);
            *b == want[..b.len()]
        })
    }
}

/// Overwrite cycles of the reinitialize test at most.
const MAX_LEVEL: u64 = 10;

/// The way through the drive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Order {
    Forward,
    Backward,
    Random,
    /// from both ends to the middle: the longest head movements of a hard disk
    Butterfly,
}

impl Order {
    pub fn parse(s: &str) -> Order {
        match s {
            "backward" => Order::Backward,
            "random" => Order::Random,
            "butterfly" => Order::Butterfly,
            _ => Order::Forward,
        }
    }

    /// Block number of step `i` of `n`; every block comes exactly once.
    fn block(self, i: u64, n: u64) -> u64 {
        match self {
            Order::Forward => i,
            Order::Backward => n - 1 - i,
            Order::Butterfly => if i % 2 == 0 { i / 2 } else { n - 1 - i / 2 },
            Order::Random => {
                // steps of about 0.618 n, coprime to n: jumps all over the drive
                let gcd = |mut a: u64, mut b: u64| { while b > 0 { (a, b) = (b, a % b); } a };
                let mut step = ((n as f64 * 0.618_033_988_75) as u64).max(1);
                while gcd(step, n) != 1 {
                    step += 1;
                }
                (i as u128 * step as u128 % n as u128) as u64
            }
        }
    }
}

pub struct Options {
    /// part of the drive to test (bytes)
    pub from: u64,
    pub to: u64,
    pub order: Order,
    pub pattern: Pattern,
    /// stop at this many bad areas (0 = never)
    pub stop_errors: u64,
    /// reinitialize: how many times everything is overwritten
    pub level: u64,
    /// refresh: overwrite every block once with its opposite before its data goes back
    pub extensive: bool,
}

impl Options {
    #[cfg(test)]
    pub fn whole(total: u64) -> Options {
        Options { from: 0, to: total, order: Order::Forward, pattern: Pattern::Zero, stop_errors: 0, level: 2, extensive: false }
    }

    /// From a request: from / to in percent, order, pattern, stop_errors.
    pub fn parse(v: &Value, total: u64) -> Options {
        let pos = |k: &str, or: f64| ((v[k].as_f64().unwrap_or(or).clamp(0.0, 100.0) / 100.0 * total as f64) as u64).min(total) / CHUNK as u64 * CHUNK as u64;
        let (from, to) = (pos("from", 0.0), if v["to"].as_f64().map_or(true, |t| t >= 100.0) { total } else { pos("to", 100.0) });
        let (from, to) = if from < to { (from, to) } else { (0, total) };
        Options {
            from, to,
            order: Order::parse(v["order"].as_str().unwrap_or("")),
            pattern: Pattern::parse(v["pattern"].as_str().unwrap_or("")),
            stop_errors: v["stop_errors"].as_u64().unwrap_or(0),
            level: v["level"].as_u64().unwrap_or(2).clamp(1, MAX_LEVEL),
            extensive: v["extensive"] == true,
        }
    }
}

/// One way over the drive.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Pass {
    Read,
    Write(Pattern),
    Verify(Pattern),
    Refresh,
}

impl Pass {
    fn name(self) -> &'static str {
        match self {
            Pass::Read => "read",
            Pass::Write(_) => "write",
            Pass::Verify(_) => "verify",
            Pass::Refresh => "refresh",
        }
    }
}

/// Do one piece of a pass; returns the seconds the drive took.
fn piece(dev: &mut dyn RawDev, pass: Pass, at: u64, buf: &mut [u8]) -> io::Result<f64> {
    if let Pass::Write(p) = pass {
        p.fill(buf, at);
    }
    let t0 = Instant::now();
    if let Pass::Write(_) = pass {
        dev.write_at(at, buf)?;
    } else {
        dev.read_at(at, buf)?;
    }
    let secs = t0.elapsed().as_secs_f64();
    match pass {
        Pass::Verify(p) if !p.holds(buf, at) => Err(io::Error::new(io::ErrorKind::InvalidData, "other data came back")),
        _ => Ok(secs),
    }
}

fn cell_of(at: u64, from: u64, to: u64, n: usize) -> usize {
    ((at.saturating_sub(from) as f64 / to.saturating_sub(from).max(1) as f64 * n as f64) as usize).min(n.max(1) - 1)
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// Speed of each part of the tested area.
struct Cells {
    bytes: Vec<f64>,
    secs: Vec<f64>,
    failed: Vec<bool>,
}

impl Cells {
    fn new(n: usize) -> Cells {
        Cells { bytes: vec![0.0; n], secs: vec![0.0; n], failed: vec![false; n] }
    }

    fn json(&self) -> Value {
        Value::Array((0..self.bytes.len()).map(|i| {
            if self.failed[i] {
                json!(CELL_BAD)
            } else if self.secs[i] > 0.0 {
                json!(round1(self.bytes[i] / 1e6 / self.secs[i]))
            } else {
                Value::Null
            }
        }).collect())
    }
}

/// What the readers found so far in one pass.
struct Found {
    done: u64,
    bad: Vec<(u64, u64)>,
    /// the speed map (MAP_CELLS bars) and the block view (up to VIEW_CELLS squares)
    map: Cells,
    view: Cells,
    /// (offset, seconds) of every full block
    times: Vec<(u64, f32)>,
    slowest: f32,
    /// refresh: 4 KiB blocks whose data was saved / that had to be zeroed, bytes lost
    recovered: u64,
    zeroed: u64,
    lost: u64,
    gone: bool,
    limit: bool,
    published: Instant,
}

/// The fixed facts of a pass.
struct Plan<'a> {
    pass: Pass,
    index: usize,
    count: usize,
    workers: usize,
    o: &'a Options,
    control: u64,
    started: Instant,
    pass_started: Instant,
    st: &'a Mutex<Value>,
    stop: &'a AtomicBool,
}

impl Plan<'_> {
    /// `workers` blocks are on their way at any time, so a block that took t seconds
    /// stands for a drive speed of workers * size / t.
    fn speed(&self, secs: f64) -> f64 {
        round1((CHUNK * self.workers) as f64 / 1e6 / secs)
    }

    fn publish(&self, f: &mut Found) {
        f.published = Instant::now();
        f.bad = merge(std::mem::take(&mut f.bad));
        let share = (self.index as f64 + f.done as f64 / (self.o.to - self.o.from).max(1) as f64) / self.count as f64;
        let elapsed = self.started.elapsed().as_secs_f64();
        update(self.st, json!({
            "done": f.done,
            "progress": round1(share * 100.0),
            "left": (share > 0.0 && elapsed > 3.0).then(|| (elapsed / share * (1.0 - share)).round()),
            "errors": f.bad.len(),
            "bad_bytes": f.bad.iter().map(|r| r.1).sum::<u64>(),
            "avg_mbps": round1(f.done as f64 / 1e6 / self.pass_started.elapsed().as_secs_f64().max(0.001)),
            "min_mbps": (f.slowest > 0.0).then(|| self.speed(f64::from(f.slowest))),
            "map": f.map.json(),
            "blocks": f.view.json(),
        }));
    }
}

/// Test the device (\\.\PhysicalDriveN / /dev/sdX) past the cache. A mode that writes
/// takes the volumes of the drive (Windows disk number `disk`) offline first.
#[allow(clippy::too_many_arguments)]
pub fn surface_test(dev: &str, disk: Option<u32>, total: u64, mode: Mode, o: &Options, workers: usize, st: &Mutex<Value>, stop: &AtomicBool) {
    let o = Options { to: o.to.min(total - total % UNIT), ..*o };
    let r = (|| -> Result<(), String> {
        #[cfg(windows)]
        let _lock = match disk {
            Some(n) if mode.writes() => Some(crate::flashtest::lock_with_retry(n)?),
            _ => None,
        };
        // one handle per reader: Windows runs the requests of one handle one at a time
        let mut files = Vec::new();
        for i in 0..workers.max(1) {
            let f = if mode.writes() { crate::flashtest::open_raw_rw(dev, i == 0) } else { open_read(dev) };
            match f {
                Ok(f) => files.push(f),
                Err(e) if files.is_empty() => {
                    // Linux O_EXCL: a partition of the drive is mounted
                    return Err(if cfg!(target_os = "linux") && e.raw_os_error() == Some(16) { "busy".into() } else { e.to_string() });
                }
                Err(_) => break,
            }
        }
        run_passes(&mut files, total, mode, &o, st, stop);
        Ok(())
    })();
    if mode.destroys() {
        reread_partitions(dev, disk);
    }
    if let Err(e) = r {
        finish(st, json!({"error": e, "phase": Value::Null}));
    }
    let v = st.lock().unwrap();
    log(&format!("{} test {dev}: {} bad areas, {} MB/s, aborted={} error={}",
        mode.name(), v["errors"], v["avg_mbps"], v["aborted"], v["error"]));
}

/// The partition table was overwritten: the system still knows the old one.
pub(crate) fn reread_partitions(dev: &str, disk: Option<u32>) {
    #[cfg(windows)]
    {
        let _ = dev;
        if let Some(n) = disk {
            crate::windisk::update_properties(n);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = disk;
        let mut c = std::process::Command::new("blockdev");
        c.args(["--rereadpt", dev]);
        let _ = crate::collector::run_capture(c, Duration::from_secs(30));
    }
}

fn run_passes<D: RawDev + Send>(devs: &mut [D], total: u64, mode: Mode, o: &Options, st: &Mutex<Value>, stop: &AtomicBool) {
    let started = Instant::now();
    let mut bufs: Vec<Buf> = (0..devs.len()).filter_map(|_| Buf::new(CHUNK)).collect();
    if bufs.len() < devs.len() {
        return finish(st, json!({"error": "out of memory"}));
    }
    let Some(control) = find_control(&mut devs[0], total, bufs[0].get()) else {
        return finish(st, json!({"error": "no_answer"}));
    };
    let passes = mode.passes(o);
    let mut before: Vec<(u64, u64)> = Vec::new();
    let mut out = json!({"phase": Value::Null});
    for (index, &pass) in passes.iter().enumerate() {
        let plan = Plan { pass, index, count: passes.len(), workers: devs.len(), o, control, started, pass_started: Instant::now(), st, stop };
        update(st, json!({"phase": pass.name(), "pass": index + 1, "passes": passes.len()}));
        // what could not be written counts, unless a later check finds it good
        let carry = if matches!(pass, Pass::Verify(_)) { Vec::new() } else { std::mem::take(&mut before) };
        let mut f = run_pass(devs, &mut bufs, carry, &plan);
        plan.publish(&mut f);
        let ended = f.gone || f.limit || stop.load(Ordering::SeqCst);
        let speed = f.done as f64 / 1e6 / plan.pass_started.elapsed().as_secs_f64().max(0.001);
        out[if matches!(pass, Pass::Write(_)) { "write_mbps" } else { "read_mbps" }] = json!(round1(speed));
        if ended || index + 1 == passes.len() {
            let seconds = started.elapsed().as_secs();
            // slow areas: blocks read at less than a third of the typical (median) speed, the
            // first sign of weak flash cells (the controller retries / corrects them)
            let mut sorted: Vec<f32> = f.times.iter().map(|t| t.1).collect();
            sorted.sort_by(f32::total_cmp);
            let median = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
            let suspects: Vec<(u64, f32)> = f.times.iter().copied().filter(|t| median > 0.0 && t.1 > median * 3.0).collect();
            // writing slows down when the fast cache is full: says nothing about the cells
            let slow = if matches!(pass, Pass::Write(_)) {
                0
            } else if suspects.is_empty() || ended {
                suspects.len()
            } else {
                update(st, json!({"phase": "slow"}));
                let typical: Vec<u64> = f.times.iter().filter(|t| t.1 <= median * 1.5).map(|t| t.0).collect();
                confirm_slow(&mut devs[0], suspects, &typical, bufs[0].get(), stop)
            };
            let more = json!({
                "slow": slow, "chunks": f.times.len(), "left": Value::Null,
                "median_mbps": if median > 0.0 { plan.speed(f64::from(median)) } else { 0.0 },
                "bad": ranges_json(&f.bad), "aborted": ended && !f.gone, "limit": f.limit, "seconds": seconds,
                "recovered": f.recovered, "zeroed": f.zeroed, "lost_bytes": f.lost,
            });
            out.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            if f.gone {
                out["error"] = json!("disconnected");
            }
            break;
        }
        before = f.bad;
    }
    finish(st, out);
}

fn run_pass<D: RawDev + Send>(devs: &mut [D], bufs: &mut [Buf], bad: Vec<(u64, u64)>, p: &Plan) -> Found {
    let (from, to) = (p.o.from, p.o.to);
    let blocks = (to - from).div_ceil(CHUNK as u64);
    let next = AtomicU64::new(0);
    let end = AtomicBool::new(false);
    let found = Mutex::new(Found {
        done: 0, bad, map: Cells::new(MAP_CELLS), view: Cells::new(VIEW_CELLS.min(blocks.max(1) as usize)),
        times: Vec::new(), slowest: 0.0, recovered: 0, zeroed: 0, lost: 0, gone: false, limit: false, published: p.started,
    });
    std::thread::scope(|s| {
        for (dev, buf) in devs.iter_mut().zip(bufs.iter_mut()) {
            let (next, end, found) = (&next, &end, &found);
            s.spawn(move || {
                let buf = buf.get();
                let mut copy = Vec::new();
                while !p.stop.load(Ordering::SeqCst) && !end.load(Ordering::SeqCst) {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= blocks {
                        break;
                    }
                    let at = from + p.o.order.block(i, blocks) * CHUNK as u64;
                    let n = (to - at).min(CHUNK as u64) as usize;
                    let r = if p.pass == Pass::Refresh {
                        refresh_block(dev, at, &mut buf[..n], &mut copy, p.o.extensive, p.control, p.stop)
                    } else {
                        test_block(dev, p.pass, at, &mut buf[..n], p.control, p.stop)
                    };
                    let mut f = found.lock().unwrap();
                    let Some(b) = r else {
                        // an unplugged drive is not a drive full of bad sectors
                        f.gone = true;
                        end.store(true, Ordering::SeqCst);
                        break;
                    };
                    f.done += n as u64;
                    if let Some(secs) = b.secs {
                        for c in [true, false] {
                            let c = if c { &mut f.map } else { &mut f.view };
                            let cell = cell_of(at, from, to, c.bytes.len());
                            c.bytes[cell] += n as f64;
                            c.secs[cell] += secs / p.workers as f64;
                        }
                        if n == CHUNK && secs > 0.0 {
                            f.times.push((at, secs as f32));
                            f.slowest = f.slowest.max(secs as f32);
                        }
                    }
                    for r in &b.bad {
                        let (m, v) = (cell_of(r.0, from, to, f.map.bytes.len()), cell_of(r.0, from, to, f.view.bytes.len()));
                        f.map.failed[m] = true;
                        f.view.failed[v] = true;
                    }
                    f.recovered += b.recovered;
                    f.zeroed += b.zeroed;
                    f.lost += b.lost;
                    let new = !b.bad.is_empty();
                    f.bad.extend(b.bad);
                    if new && p.o.stop_errors > 0 {
                        f.bad = merge(std::mem::take(&mut f.bad));
                        if f.bad.len() as u64 >= p.o.stop_errors {
                            f.limit = true;
                            end.store(true, Ordering::SeqCst);
                        }
                    }
                    if f.published.elapsed() >= Duration::from_millis(250) {
                        p.publish(&mut f);
                    }
                }
            });
        }
    });
    found.into_inner().unwrap()
}

/// What happened to one block.
#[derive(Default)]
struct Tested {
    /// seconds the drive took, when the block went through whole
    secs: Option<f64>,
    bad: Vec<(u64, u64)>,
    recovered: u64,
    zeroed: u64,
    lost: u64,
}

/// Read, write or check one block. None: the drive is gone.
fn test_block(dev: &mut dyn RawDev, pass: Pass, at: u64, buf: &mut [u8], control: u64, stop: &AtomicBool) -> Option<Tested> {
    let e = match piece(dev, pass, at, buf) {
        Ok(secs) => return Some(Tested { secs: Some(secs), ..Tested::default() }),
        Err(e) => e,
    };
    if classify(&e) == Fail::Gone || !alive(dev, Some(control), buf) {
        return None;
    }
    let bad = narrow(dev, pass, at, buf.len(), buf, stop);
    if !bad.is_empty() && !alive(dev, Some(control), buf) {
        return None;
    }
    Some(Tested { bad, ..Tested::default() })
}

/// Read one block, write the same data back and check it; unreadable sectors in it are
/// repaired like the quick fix does. None: the drive is gone.
fn refresh_block(dev: &mut dyn RawDev, at: u64, buf: &mut [u8], copy: &mut Vec<u8>, extensive: bool, control: u64, stop: &AtomicBool) -> Option<Tested> {
    let mut t = test_block(dev, Pass::Read, at, buf, control, stop)?;
    if t.secs.is_none() {
        for (b, len) in std::mem::take(&mut t.bad) {
            for u in (0..len).step_by(UNIT as usize) {
                match fix_block(dev, b + u, control, &mut buf[..], stop).ok()? {
                    Block::Readable => {}
                    Block::Recovered => t.recovered += 1,
                    Block::Zeroed(n) => {
                        t.zeroed += 1;
                        t.lost += n;
                    }
                    Block::Failed | Block::Stopped => t.bad.push((b + u, UNIT)),
                }
            }
        }
        t.bad = merge(t.bad);
        if !t.bad.is_empty() || stop.load(Ordering::SeqCst) || dev.read_at(at, buf).is_err() {
            return Some(t); // nothing else of this block is written
        }
    }
    copy.clear();
    copy.extend_from_slice(buf);
    if extensive {
        // From here until the data is back, the drive does not hold it: `stop` is not
        // looked at, and nothing but the writes below may end this block.
        buf.iter_mut().for_each(|b| *b = !*b);
        let _ = dev.write_at(at, buf);
    }
    for _ in 0..if extensive { 6 } else { 3 } {
        buf.copy_from_slice(copy);
        match dev.write_at(at, buf) {
            Err(e) if classify(&e) == Fail::Gone && !extensive => return None,
            Err(_) => {
                if extensive {
                    std::thread::sleep(Duration::from_millis(200)); // a drive being reset comes back
                }
                continue;
            }
            Ok(()) => {}
        }
        if dev.read_at(at, buf).is_ok() && buf[..] == copy[..] {
            return Some(t);
        }
    }
    if !alive(dev, Some(control), buf) {
        return None;
    }
    // piece by piece: the good parts of the block get their data back
    for (i, want) in copy.chunks(UNIT as usize).enumerate() {
        let (p, io) = (at + i as u64 * UNIT, &mut buf[..want.len()]);
        if dev.read_at(p, io).is_ok() && io[..] == want[..] {
            continue;
        }
        io.copy_from_slice(want);
        if dev.write_at(p, io).is_err() || dev.read_at(p, io).is_err() || io[..] != want[..] {
            t.bad.push((p, UNIT));
            if extensive {
                t.lost += want.len() as u64; // its data was overwritten and could not be put back
            }
        }
    }
    t.bad = merge(t.bad);
    t.secs = None;
    Some(t)
}

/// Read the slow blocks once more, alone: a block that was slow only because another
/// program used the drive at that moment is fast now. Returns how many stay slow.
fn confirm_slow(dev: &mut dyn RawDev, mut suspects: Vec<(u64, f32)>, typical: &[u64], buf: &mut [u8], stop: &AtomicBool) -> usize {
    const MOST: usize = 256;
    const LIMIT: Duration = Duration::from_secs(60);
    let mut time = |at: u64| -> Option<f64> {
        let t0 = Instant::now();
        dev.read_at(at, &mut buf[..CHUNK]).ok().map(|()| t0.elapsed().as_secs_f64())
    };
    // what a normal block takes when read alone, with a jump before it like the suspects
    let mut base: Vec<f64> = (0..15).filter_map(|i| typical.get(typical.len() * i / 15)).filter_map(|&at| time(at)).collect();
    base.sort_by(f64::total_cmp);
    let Some(&normal) = base.get(base.len() / 2) else { return suspects.len() };
    suspects.sort_by(|a, b| b.1.total_cmp(&a.1));
    let rest = suspects.len().saturating_sub(MOST);
    suspects.truncate(MOST);
    let started = Instant::now();
    rest + suspects.iter().filter(|s| {
        started.elapsed() > LIMIT || stop.load(Ordering::SeqCst) || time(s.0).map_or(true, |t| t > normal * 3.0)
    }).count()
}

// ------------------------------------------------------------------ quick fix

/// more reads of a sector that failed, to save its data before it is overwritten
const RETRIES: usize = 8;
/// reads of one 512-byte piece of it
const PIECE_TRIES: usize = 3;
/// repairs that fail in a row before the drive is given up
const GIVE_UP: usize = 32;
/// blocks repaired in one run (256 MiB)
const MAX_BLOCKS: usize = 65_536;
/// a self-test stops at the first bad sector it meets: this much around it is read too
const AROUND: u64 = 4 << 20;
/// ... on each side of an area the read test found (it has read the rest already)
const BESIDE: u64 = 1 << 20;
/// the start and the end of the drive: partition table and its copy
const SYSTEM_AREA: u64 = 1 << 20;

#[derive(Debug, PartialEq)]
enum Block {
    /// reads now: nothing written
    Readable,
    /// all its data saved and rewritten
    Recovered,
    /// rewritten, but this many bytes could not be saved (zeros now)
    Zeroed(u64),
    /// the drive does not take the repair (or the error is not about the sector)
    Failed,
    /// stopped before anything was written
    Stopped,
}

/// Repair one 4 KiB block. Err: the drive does not answer any more.
fn fix_block(dev: &mut dyn RawDev, at: u64, control: u64, io: &mut [u8], stop: &AtomicBool) -> Result<Block, &'static str> {
    const GONE: &str = "disconnected";
    let unit = UNIT as usize;
    let mut last = match dev.read_at(at, &mut io[..unit]) {
        Ok(()) => return Ok(Block::Readable),
        Err(e) => classify(&e),
    };
    let mut data: Option<Vec<u8>> = None;
    for _ in 0..RETRIES {
        if stop.load(Ordering::SeqCst) {
            return Ok(Block::Stopped);
        }
        // a good place read in between shows that the drive still answers
        if last == Fail::Gone || !alive(dev, Some(control), io) {
            return Err(GONE);
        }
        match dev.read_at(at, &mut io[..unit]) {
            Ok(()) => {
                data = Some(io[..unit].to_vec());
                break;
            }
            Err(e) => last = classify(&e),
        }
    }
    let mut lost = 0u64;
    let data = match data {
        Some(d) => d,
        None => {
            // drives with 512-byte sectors: only some of the eight may be bad
            // (on a 4096-byte sector drive these reads are refused and nothing is saved)
            let mut d = vec![0u8; unit];
            for piece in 0..unit / 512 {
                let (from, to) = (piece * 512, piece * 512 + 512);
                let mut r = Err(Fail::Other);
                for _ in 0..PIECE_TRIES {
                    r = dev.read_at(at + from as u64, &mut io[..512]).map_err(|e| if too_small(&e) { Fail::Media } else { classify(&e) });
                    if r.is_ok() {
                        d[from..to].copy_from_slice(&io[..512]);
                        break;
                    }
                }
                match r {
                    Ok(()) => {}
                    Err(Fail::Gone) => return Err(GONE),
                    Err(Fail::Media) => lost += 512,
                    Err(Fail::Other) => return Ok(Block::Failed),
                }
            }
            // zeros only where the drive itself says the sector is unreadable, never
            // after a timeout, and only while it reads other places
            if lost > 0 && last != Fail::Media {
                return Ok(Block::Failed);
            }
            if stop.load(Ordering::SeqCst) {
                return Ok(Block::Stopped);
            }
            if !alive(dev, Some(control), io) {
                return Err(GONE);
            }
            d
        }
    };
    for _ in 0..2 {
        io[..unit].copy_from_slice(&data);
        match dev.write_at(at, &io[..unit]) {
            Err(e) if classify(&e) == Fail::Gone => return Err(GONE),
            Err(_) => continue,
            Ok(()) => {}
        }
        if dev.read_at(at, &mut io[..unit]).is_ok() && io[..unit] == data[..] {
            return Ok(if lost > 0 { Block::Zeroed(lost) } else { Block::Recovered });
        }
    }
    Ok(Block::Failed)
}

/// Where the quick fix looks: `bad` areas (offset, length) and single places `near`
/// (from the SMART logs) whose surroundings are read as well.
pub struct Targets {
    pub bad: Vec<(u64, u64)>,
    pub near: Vec<u64>,
}

/// Read only: the 4 KiB blocks at the targets that cannot be read now.
/// Returns them and the number of blocks looked at in the known areas.
fn search(dev: &mut dyn RawDev, total: u64, t: &Targets, control: u64, buf: &mut [u8], st: &Mutex<Value>, stop: &AtomicBool) -> Result<(Vec<u64>, usize), &'static str> {
    let system = [(0, SYSTEM_AREA), (total.saturating_sub(SYSTEM_AREA), SYSTEM_AREA)];
    let mut areas: Vec<(u64, u64)> = t.bad.iter().map(|&(at, len): &(u64, u64)| (at.saturating_sub(BESIDE), len.saturating_add(at.min(BESIDE) + BESIDE)))
        .chain(t.near.iter().map(|&p| (p.saturating_sub(AROUND), 2 * AROUND)))
        .chain(system)
        .filter(|r| r.0 < total)
        .map(|(at, len)| {
            let from = at / UNIT * UNIT;
            (from, (at.saturating_add(len).min(total)).div_ceil(UNIT) * UNIT - from)
        })
        .collect();
    areas = merge(areas);
    let all: u64 = areas.iter().map(|r| r.1).sum();
    let (mut done, mut out) = (0u64, Vec::new());
    for (at, len) in areas {
        let mut off = 0;
        while off < len && !stop.load(Ordering::SeqCst) && out.len() < MAX_BLOCKS {
            let n = (len - off).min(CHUNK as u64) as usize;
            if let Err(e) = dev.read_at(at + off, &mut buf[..n]) {
                if classify(&e) == Fail::Gone || !alive(dev, Some(control), buf) {
                    return Err("disconnected");
                }
                for (b, l) in narrow(dev, Pass::Read, at + off, n, buf, stop) {
                    out.extend((0..l / UNIT).map(|i| b + i * UNIT));
                }
            }
            off += n as u64;
            done += n as u64;
            update(st, json!({"progress": round1(done as f64 / all.max(1) as f64 * 30.0)}));
        }
    }
    out.truncate(MAX_BLOCKS);
    Ok((out, (all / UNIT) as usize))
}

/// Repair `blocks`; progress 30..100 %.
/// Also returns the places whose data is lost or still unreadable.
fn repair(dev: &mut dyn RawDev, blocks: &[u64], control: u64, buf: &mut [u8], st: &Mutex<Value>, stop: &AtomicBool) -> (Value, Vec<(u64, u64)>) {
    let (mut recovered, mut readable, mut lost) = (Vec::new(), 0usize, 0u64);
    let mut zeroed: Vec<(u64, u64)> = Vec::new();
    let mut remaining: Vec<(u64, u64)> = Vec::new();
    let (mut failed, mut in_a_row) = (0usize, 0usize);
    let mut error = None;
    let mut looked = 0;
    for (i, &at) in blocks.iter().enumerate() {
        if stop.load(Ordering::SeqCst) || in_a_row >= GIVE_UP {
            break;
        }
        match fix_block(dev, at, control, buf, stop) {
            Err(e) => {
                error = Some(e);
                break;
            }
            Ok(Block::Stopped) => break,
            Ok(Block::Readable) => readable += 1,
            Ok(Block::Recovered) => recovered.push(at),
            Ok(Block::Zeroed(n)) => {
                zeroed.push((at, n));
                lost += n;
            }
            Ok(Block::Failed) => {
                remaining.push((at, UNIT));
                failed += 1;
                in_a_row += 1;
                looked = i + 1;
                continue;
            }
        }
        in_a_row = 0;
        looked = i + 1;
        update(st, json!({"done": looked, "progress": round1(30.0 + looked as f64 / blocks.len() as f64 * 65.0)}));
    }
    remaining.extend(blocks[looked..].iter().map(|&b| (b, UNIT)));
    // the drive may have answered the check right after a write from its own cache: read
    // everything once more at the end
    if error.is_none() {
        let mut holds = |at: u64| dev.read_at(at, &mut buf[..UNIT as usize]).is_ok();
        let mut again = |at: u64| {
            let ok = holds(at);
            if !ok {
                remaining.push((at, UNIT));
                failed += 1;
            }
            ok
        };
        recovered.retain(|&at| again(at));
        zeroed.retain(|&(at, _)| again(at));
    }
    let remaining = merge(remaining);
    let aborted = stop.load(Ordering::SeqCst) && looked < blocks.len();
    let mut v = json!({
        "verdict": if remaining.is_empty() { "fixed" } else if recovered.is_empty() && zeroed.is_empty() { "failed" } else { "partial" },
        "blocks": blocks.len(), "readable": readable, "recovered": recovered.len(), "zeroed": zeroed.len(),
        "lost_bytes": lost, "failed": failed, "gave_up": in_a_row >= GIVE_UP, "aborted": aborted,
        "remaining": ranges_json(&remaining), "remaining_count": remaining.len(),
        "remaining_bytes": remaining.iter().map(|r| r.1).sum::<u64>(),
        "zeroed_at": ranges_json(&merge(zeroed.iter().map(|z| (z.0, UNIT)).collect())),
    });
    if let Some(e) = error {
        v["error"] = json!(e);
    }
    let damaged = merge(zeroed.iter().map(|z| (z.0, UNIT)).chain(remaining).collect());
    (v, damaged)
}

/// Files listed at most.
const FILES_KEEP: usize = 200;

/// The files on the repaired places, those that lost data first.
fn files_json(owners: &crate::files::Owners, damaged: &[(u64, u64)]) -> Value {
    let hurt = |p: &u64| damaged.iter().any(|r| (r.0..r.0 + r.1).contains(p));
    let mut list: Vec<(bool, &String)> = owners.files.iter().map(|(name, places)| (!places.iter().any(hurt), name)).collect();
    list.sort();
    json!({
        "list": list.iter().take(FILES_KEEP).map(|(ok, name)| json!({"path": name.chars().take(1000).collect::<String>(), "damaged": !ok})).collect::<Vec<_>>(),
        "count": list.len(), "unknown": owners.unknown,
    })
}

/// Quick fix of the raw device `dev`. The volumes on it (Windows disk number `disk`) are
/// taken offline only when something has to be written; on Linux it must not be mounted.
pub fn quick_fix(dev: &str, disk: Option<u32>, total: u64, targets: &Targets, st: &Mutex<Value>, stop: &AtomicBool) {
    let started = Instant::now();
    let out = quick_fix_run(dev, disk, total - total % UNIT, targets, st, stop).unwrap_or_else(|e| json!({"error": e}));
    update(st, json!({"phase": Value::Null, "progress": 100.0, "seconds": started.elapsed().as_secs()}));
    let mut short = out.clone(); // the log is no place for file names
    short["files"] = out["files"]["count"].clone();
    log(&format!("quick fix {dev}: {short}"));
    finish(st, out);
}

fn quick_fix_run(dev: &str, disk: Option<u32>, total: u64, targets: &Targets, st: &Mutex<Value>, stop: &AtomicBool) -> Result<Value, String> {
    let mut buf = Buf::new(CHUNK).ok_or("out of memory")?;
    let buf = buf.get();
    // ---- read only: what is still bad?
    let mut f = open_read(dev).map_err(|e| e.to_string())?;
    let control = find_control(&mut f, total, buf).ok_or("no_answer")?;
    update(st, json!({"phase": "search"}));
    let (blocks, checked) = search(&mut f, total, targets, control, buf, st, stop)?;
    drop(f);
    if stop.load(Ordering::SeqCst) {
        return Ok(json!({"aborted": true}));
    }
    if blocks.is_empty() {
        return Ok(json!({"verdict": "clean", "checked": checked, "blocks": 0, "remaining": [], "remaining_count": 0, "remaining_bytes": 0}));
    }
    // ---- whose data is there? (asked while the volumes are still mounted)
    update(st, json!({"phase": "files"}));
    let owners = crate::files::at(dev, disk, &blocks);
    if stop.load(Ordering::SeqCst) {
        return Ok(json!({"aborted": true}));
    }
    // ---- repair, with the drive for ourselves
    #[cfg(windows)]
    let _lock = match disk {
        Some(n) => Some(crate::flashtest::lock_with_retry(n)?),
        None => None,
    };
    #[cfg(not(windows))]
    let _ = disk;
    let mut f = crate::flashtest::open_raw_rw(dev, true).map_err(|e| {
        // Linux O_EXCL: a partition of the drive is mounted
        if cfg!(target_os = "linux") && e.raw_os_error() == Some(16) { "busy".to_string() } else { e.to_string() }
    })?;
    update(st, json!({"phase": "repair", "blocks": blocks.len(), "done": 0}));
    let (mut v, damaged) = repair(&mut f, &blocks, control, buf, st, stop);
    v["files"] = files_json(&owners, &damaged);
    v["checked"] = json!(checked);
    Ok(v)
}

/// Bring a read test result up to date after a quick fix: the areas that were repaired
/// (or read again by themselves) are no longer bad.
pub fn apply_fix(read_test: &mut Value, fix: &Value) {
    if !fix["remaining"].is_array() || read_test["total"] != fix["total"] || read_test["running"] == true || !read_test["bad"].is_array() {
        return;
    }
    let from = read_test["from"].as_u64().unwrap_or(0);
    let to = read_test["to"].as_u64().or(read_test["total"].as_u64()).unwrap_or(0);
    let known = ranges_of(&read_test["bad"]);
    let left = ranges_of(&fix["remaining"]);
    // areas past the kept list were not repaired
    let more = read_test["errors"].as_u64().unwrap_or(0).saturating_sub(known.len() as u64);
    let more_bytes = read_test["bad_bytes"].as_u64().unwrap_or(0).saturating_sub(known.iter().map(|r| r.1).sum());
    let n = |k: &str| fix[k].as_u64().unwrap_or(0);
    read_test["errors"] = json!(more + n("remaining_count"));
    read_test["bad_bytes"] = json!(more_bytes + n("remaining_bytes"));
    read_test["repaired"] = json!(read_test["repaired"].as_u64().unwrap_or(0) + n("recovered") + n("zeroed"));
    read_test["bad"] = fix["remaining"].clone();
    if more > 0 {
        return; // the cells of the other areas are not known
    }
    for key in ["map", "blocks"] {
        let Some(cells) = read_test[key].as_array_mut() else { continue };
        let n = cells.len();
        let bad: std::collections::HashSet<usize> = left.iter().map(|r| cell_of(r.0, from, to, n)).collect();
        for (i, c) in cells.iter_mut().enumerate() {
            if *c == json!(CELL_BAD) && !bad.contains(&i) {
                *c = json!(CELL_REPAIRED);
            }
        }
    }
}

/// Places the drive's own logs name as unreadable (byte offsets): pending defects, and
/// self-tests that stopped at a bad sector after `since` power-on hours (older ones were
/// handled by an earlier quick fix).
pub fn smart_places(raw: &Value, total: u64, since: Option<u64>) -> Vec<u64> {
    let block = raw["logical_block_size"].as_u64().filter(|b| *b >= 512).unwrap_or(512);
    let table = |p: &str| raw.pointer(p).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out: Vec<u64> = table("/ata_pending_defects_log/table").iter().filter_map(|e| e["lba"].as_u64()).collect();
    for (p, hours) in [
        ("/ata_smart_self_test_log/extended/table", "lifetime_hours"),
        ("/ata_smart_self_test_log/standard/table", "lifetime_hours"),
        ("/nvme_self_test_log/table", "power_on_hours"),
    ] {
        out.extend(table(p).iter()
            .filter(|e| since.map_or(true, |s| e[hours].as_u64().map_or(true, |h| h > s)))
            .filter_map(|e| e["lba"].as_u64()));
    }
    let mut out: Vec<u64> = out.into_iter().filter_map(|l| l.checked_mul(block)).filter(|&p| p < total).collect();
    out.sort_unstable();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};
    use std::sync::Arc;

    const SECTOR: u64 = 512;

    #[derive(Default)]
    struct State {
        data: HashMap<u64, Vec<u8>>, // written sectors
        bad: HashSet<u64>,           // unreadable until written
        dead: HashSet<u64>,          // unreadable for ever
        weak: HashMap<u64, usize>,   // fails this many more times
        liar: HashSet<u64>,          // reads, but not what was written
        timeout: HashSet<u64>,       // fails, but not with a media error
        gone_after: Option<usize>,   // reads until the drive is unplugged
        writes: Vec<(u64, usize)>,
    }

    /// A drive of 512-byte sectors in memory; sector n holds the byte n % 251.
    #[derive(Clone)]
    struct Mem {
        total: u64,
        s: Arc<Mutex<State>>,
    }

    fn err(windows: i32, linux: i32) -> io::Error {
        io::Error::from_raw_os_error(if cfg!(windows) { windows } else { linux })
    }

    fn media() -> io::Error {
        err(23, 61)
    }

    fn content(sector: u64) -> Vec<u8> {
        vec![(sector % 251) as u8; SECTOR as usize]
    }

    impl Mem {
        fn new(total: u64) -> Mem {
            Mem { total, s: Arc::new(Mutex::new(State::default())) }
        }

        fn sector(&self, n: u64) -> Vec<u8> {
            self.s.lock().unwrap().data.get(&n).cloned().unwrap_or_else(|| content(n))
        }
    }

    impl RawDev for Mem {
        fn read_at(&mut self, at: u64, buf: &mut [u8]) -> io::Result<()> {
            assert!(at % SECTOR == 0 && buf.len() as u64 % SECTOR == 0 && at + buf.len() as u64 <= self.total);
            let mut s = self.s.lock().unwrap();
            if let Some(n) = s.gone_after.as_mut() {
                if *n == 0 {
                    return Err(err(1167, 19));
                }
                *n -= 1;
            }
            for (i, b) in buf.chunks_mut(SECTOR as usize).enumerate() {
                let n = at / SECTOR + i as u64;
                if s.timeout.contains(&n) {
                    return Err(err(121, 110));
                }
                if s.bad.contains(&n) || s.dead.contains(&n) {
                    return Err(media());
                }
                if let Some(w) = s.weak.get_mut(&n).filter(|w| **w > 0) {
                    *w -= 1;
                    return Err(media());
                }
                match s.data.get(&n) {
                    Some(d) => b.copy_from_slice(d),
                    None => b.fill((n % 251) as u8),
                }
                if s.liar.contains(&n) {
                    b[7] ^= 1;
                }
            }
            Ok(())
        }

        fn write_at(&mut self, at: u64, buf: &[u8]) -> io::Result<()> {
            let mut s = self.s.lock().unwrap();
            if s.gone_after == Some(0) {
                return Err(err(1167, 19));
            }
            s.writes.push((at, buf.len()));
            for (i, b) in buf.chunks(SECTOR as usize).enumerate() {
                let n = at / SECTOR + i as u64;
                s.bad.remove(&n);
                s.weak.remove(&n);
                s.data.insert(n, b.to_vec());
            }
            Ok(())
        }
    }

    fn run_scan(m: &Mem, workers: usize) -> Value {
        run_mode(m, workers, Mode::Read, &Options::whole(m.total))
    }

    fn run_mode(m: &Mem, workers: usize, mode: Mode, o: &Options) -> Value {
        let st = Mutex::new(json!({"running": true, "total": m.total, "from": o.from, "to": o.to}));
        let mut devs = vec![m.clone(); workers];
        run_passes(&mut devs, m.total, mode, o, &st, &AtomicBool::new(false));
        st.into_inner().unwrap()
    }

    fn run_fix(m: &Mem, t: &Targets) -> Value {
        let mut dev = m.clone();
        let mut buf = vec![0u8; CHUNK];
        let (st, stop) = (Mutex::new(json!({})), AtomicBool::new(false));
        let control = find_control(&mut dev, m.total, &mut buf).unwrap();
        let (blocks, _) = search(&mut dev, m.total, t, control, &mut buf, &st, &stop).unwrap();
        let mut v = repair(&mut dev, &blocks, control, &mut buf, &st, &stop).0;
        v["total"] = json!(m.total);
        v
    }

    const MB: u64 = 1 << 20;

    #[test]
    fn scan_finds_the_exact_places_with_any_number_of_readers() {
        // not a whole number of blocks: the end is read too
        let m = Mem::new(90 * MB + 8192);
        {
            let mut s = m.s.lock().unwrap();
            s.bad.insert(10 * MB / SECTOR + 3); // one sector of the block at 10 MiB
            s.bad.extend(50 * MB / SECTOR..50 * MB / SECTOR + 16); // 8 KiB
            s.bad.insert((90 * MB + 8192) / SECTOR - 1); // the last sector
        }
        for workers in [1, 2, 4] {
            let v = run_scan(&m, workers);
            assert_eq!(v["bad"], json!([[10 * MB, 4096], [50 * MB, 8192], [90 * MB + 4096, 4096]]), "{workers} readers");
            assert_eq!(v["errors"], 3);
            assert_eq!(v["bad_bytes"], 16384);
            assert_eq!(v["done"], m.total);
            assert_eq!(v["progress"], 100.0);
            assert_eq!(v["map"].as_array().unwrap().len(), MAP_CELLS);
            assert_eq!(v["map"].as_array().unwrap().iter().filter(|c| **c == json!(CELL_BAD)).count(), 3);
            assert!(v["error"].is_null() && v["running"] == false && v["aborted"] == false);
        }
        assert!(m.s.lock().unwrap().writes.is_empty(), "a read test never writes");
    }

    #[test]
    fn a_one_time_error_is_not_a_bad_sector() {
        let m = Mem::new(16 * MB);
        m.s.lock().unwrap().weak.insert(5 * MB / SECTOR, 1);
        assert_eq!(run_scan(&m, 2)["errors"], 0);
    }

    #[test]
    fn an_unplugged_drive_is_not_full_of_bad_sectors() {
        let m = Mem::new(400 * MB);
        m.s.lock().unwrap().gone_after = Some(20);
        let v = run_scan(&m, 4);
        assert_eq!(v["error"], "disconnected");
        assert_eq!(v["errors"], 0);
    }

    #[test]
    fn a_dead_zone_is_counted_whole() {
        let m = Mem::new(16 * MB);
        m.s.lock().unwrap().dead.extend(4 * MB / SECTOR..6 * MB / SECTOR);
        assert_eq!(run_scan(&m, 1)["bad"], json!([[4 * MB, 2 * MB]]));
    }

    #[test]
    fn fix_saves_what_can_be_read_and_zeroes_only_the_rest() {
        let m = Mem::new(64 * MB);
        let one = 10 * MB / SECTOR + 3;
        let weak = 20 * MB / SECTOR;
        {
            let mut s = m.s.lock().unwrap();
            s.bad.insert(one);
            s.weak.insert(weak, 6); // fails in the scan and the search, reads during the retries
        }
        let t = Targets { bad: vec![(10 * MB, 4096), (20 * MB, 4096), (30 * MB, 65536)], near: vec![] };
        let v = run_fix(&m, &t);
        assert_eq!(v["verdict"], "fixed", "{v}");
        assert_eq!((&v["recovered"], &v["zeroed"], &v["lost_bytes"]), (&json!(1), &json!(1), &json!(512)));
        assert_eq!(m.sector(one), vec![0u8; 512], "the unreadable sector");
        for n in (10 * MB / SECTOR..10 * MB / SECTOR + 8).filter(|&n| n != one) {
            assert_eq!(m.sector(n), content(n), "its readable neighbours keep their data");
        }
        assert_eq!(m.sector(weak), content(weak));
        // the readable area at 30 MiB was not written
        assert_eq!(m.s.lock().unwrap().writes, vec![(10 * MB, 4096), (20 * MB, 4096)]);
        assert_eq!(run_scan(&m, 2)["errors"], 0);
    }

    #[test]
    fn fix_never_zeroes_after_a_timeout_or_an_unplugged_drive() {
        let m = Mem::new(16 * MB);
        m.s.lock().unwrap().timeout.insert(8 * MB / SECTOR);
        let t = Targets { bad: vec![(8 * MB, 4096)], near: vec![] };
        let v = run_fix(&m, &t);
        assert_eq!(v["verdict"], "failed", "{v}");
        assert_eq!(v["remaining"], json!([[8 * MB, 4096]]));
        assert!(m.s.lock().unwrap().writes.is_empty());
        // unplugged at any moment before the write: nothing is written. Reads until then:
        // 1 + the retries with a check each + the 8 pieces (the bad one 3 times) + a check
        for reads in 0..1 + 2 * RETRIES + 7 + PIECE_TRIES + 1 {
            let m = Mem::new(16 * MB);
            {
                let mut s = m.s.lock().unwrap();
                s.bad.insert(8 * MB / SECTOR);
                s.gone_after = Some(reads);
            }
            let r = fix_block(&mut m.clone(), 8 * MB, 0, &mut vec![0u8; 4096], &AtomicBool::new(false));
            assert_eq!(r, Err("disconnected"), "after {reads} reads");
            assert!(m.s.lock().unwrap().writes.is_empty(), "after {reads} reads");
        }
    }

    #[test]
    fn a_sector_that_stays_bad_is_reported() {
        let m = Mem::new(64 * MB);
        {
            let mut s = m.s.lock().unwrap();
            s.dead.insert(8 * MB / SECTOR);
            s.bad.insert(40 * MB / SECTOR);
        }
        let v = run_fix(&m, &Targets { bad: vec![(8 * MB, 4096), (40 * MB, 4096)], near: vec![] });
        assert_eq!(v["verdict"], "partial", "{v}");
        assert_eq!((&v["zeroed"], &v["failed"]), (&json!(1), &json!(1)));
        assert_eq!(v["remaining"], json!([[8 * MB, 4096]]));
    }

    #[test]
    fn a_dying_drive_is_given_up() {
        let m = Mem::new(64 * MB);
        m.s.lock().unwrap().dead.extend(8 * MB / SECTOR..10 * MB / SECTOR);
        let v = run_fix(&m, &Targets { bad: vec![(8 * MB, 2 * MB)], near: vec![] });
        assert_eq!((&v["verdict"], &v["gave_up"], &v["failed"]), (&json!("failed"), &json!(true), &json!(GIVE_UP)));
        assert_eq!(v["remaining"], json!([[8 * MB, 2 * MB]]), "the blocks not tried are still bad");
    }

    #[test]
    fn a_smart_place_brings_in_its_surroundings() {
        let m = Mem::new(64 * MB);
        m.s.lock().unwrap().bad.extend([30 * MB / SECTOR, 32 * MB / SECTOR]);
        let raw = json!({"logical_block_size": 512, "ata_smart_self_test_log": {"extended": {"table": [
            {"lifetime_hours": 900, "lba": 30 * MB / SECTOR}, {"lifetime_hours": 100, "lba": 5}, {"lifetime_hours": 950}]}},
            "ata_pending_defects_log": {"table": [{"lba": 30 * MB / SECTOR, "power_on_hours": 5}, {"lba": 1u64 << 40}]}});
        assert_eq!(smart_places(&raw, m.total, Some(500)), vec![30 * MB]);
        assert_eq!(smart_places(&raw, m.total, None), vec![5 * 512, 30 * MB]);
        let v = run_fix(&m, &Targets { bad: vec![], near: smart_places(&raw, m.total, Some(500)) });
        assert_eq!((&v["verdict"], &v["zeroed"]), (&json!("fixed"), &json!(2)));
        assert!(smart_places(&Value::Null, 1, None).is_empty());
    }

    #[test]
    fn the_read_test_result_follows_the_fix() {
        let m = Mem::new(100 * MB);
        {
            let mut s = m.s.lock().unwrap();
            s.dead.insert(8 * MB / SECTOR);
            s.bad.insert(40 * MB / SECTOR);
        }
        let mut rt = run_scan(&m, 1);
        let fix = run_fix(&m, &Targets { bad: ranges_of(&rt["bad"]), near: vec![] });
        apply_fix(&mut rt, &fix);
        assert_eq!((&rt["errors"], &rt["bad_bytes"], &rt["repaired"]), (&json!(1), &json!(4096), &json!(1)));
        assert_eq!((&rt["map"][8], &rt["map"][40]), (&json!(CELL_BAD), &json!(CELL_REPAIRED)));
        // another drive with the same key, or a fix that never got to the drive
        let before = rt.clone();
        apply_fix(&mut rt, &json!({"total": 5, "remaining": [], "remaining_count": 0}));
        apply_fix(&mut rt, &json!({"total": 100 * MB, "error": "busy"}));
        assert_eq!(rt, before);
    }

    #[test]
    fn every_order_visits_every_block_once() {
        for order in [Order::Forward, Order::Backward, Order::Random, Order::Butterfly] {
            for n in [1u64, 2, 3, 7, 100, 1024, 9973] {
                let mut v: Vec<u64> = (0..n).map(|i| order.block(i, n)).collect();
                v.sort_unstable();
                assert_eq!(v, (0..n).collect::<Vec<_>>(), "{order:?} {n}");
            }
        }
    }

    #[test]
    fn write_and_read_finds_what_does_not_hold_and_heals_the_rest() {
        for pattern in [Pattern::Zero, Pattern::One, Pattern::Alternate, Pattern::Random(7)] {
            let m = Mem::new(24 * MB + 4096);
            {
                let mut s = m.s.lock().unwrap();
                s.bad.insert(5 * MB / SECTOR); // a write heals it
                s.dead.insert(9 * MB / SECTOR);
                s.liar.insert(17 * MB / SECTOR); // reads fine, with other data
            }
            let v = run_mode(&m, 2, Mode::WriteRead, &Options { pattern, order: Order::Random, ..Options::whole(m.total) });
            assert_eq!(v["bad"], json!([[9 * MB, 4096], [17 * MB, 4096]]), "{pattern:?}");
            assert_eq!((&v["progress"], &v["passes"], &v["aborted"]), (&json!(100.0), &json!(2), &json!(false)));
            assert!(v["write_mbps"].as_f64().unwrap() > 0.0 && v["read_mbps"].as_f64().unwrap() > 0.0);
            let mut want = vec![0u8; 512];
            pattern.fill(&mut want, 5 * MB);
            assert_eq!(m.sector(5 * MB / SECTOR), want);
        }
    }

    #[test]
    fn reinitialize_leaves_zeros_everywhere() {
        let m = Mem::new(9 * MB);
        m.s.lock().unwrap().bad.insert(5 * MB / SECTOR);
        let v = run_mode(&m, 2, Mode::Reinit, &Options::whole(m.total));
        assert_eq!((&v["errors"], &v["passes"]), (&json!(0), &json!(3)));
        assert!((0..m.total / SECTOR).all(|n| m.sector(n) == vec![0u8; 512]));
    }

    #[test]
    fn a_write_test_stays_inside_its_part_of_the_drive() {
        let m = Mem::new(100 * MB);
        let o = Options::parse(&json!({"from": 40, "to": 60, "pattern": "zero", "order": "backward"}), m.total);
        assert_eq!((o.from, o.to), (40 * MB, 60 * MB));
        run_mode(&m, 2, Mode::Write, &o);
        assert_eq!(m.s.lock().unwrap().writes.iter().map(|w| w.1 as u64).sum::<u64>(), 20 * MB);
        assert_eq!(m.sector(40 * MB / SECTOR - 1), content(40 * MB / SECTOR - 1));
        assert_eq!(m.sector(40 * MB / SECTOR), vec![0u8; 512]);
        assert_eq!(m.sector(60 * MB / SECTOR), content(60 * MB / SECTOR));
        // nonsense: the whole drive, never outside it
        let o = Options::parse(&json!({"from": 90, "to": 10}), 100 * MB + 4096);
        assert_eq!((o.from, o.to), (0, 100 * MB + 4096));
    }

    #[test]
    fn refresh_keeps_all_readable_data() {
        let m = Mem::new(21 * MB);
        let bad = 6 * MB / SECTOR + 2;
        let dead = 13 * MB / SECTOR;
        {
            let mut s = m.s.lock().unwrap();
            s.bad.insert(bad);
            s.dead.insert(dead);
            s.weak.insert(10 * MB / SECTOR, 6);
        }
        let v = run_mode(&m, 2, Mode::Refresh, &Options::whole(m.total));
        assert_eq!(v["bad"], json!([[13 * MB, 4096]]), "{v}");
        assert_eq!((&v["recovered"], &v["zeroed"], &v["lost_bytes"]), (&json!(1), &json!(1), &json!(512)));
        for n in 0..m.total / SECTOR {
            if n == bad {
                assert_eq!(m.sector(n), vec![0u8; 512]);
            } else if n != dead {
                assert_eq!(m.sector(n), content(n), "sector {n}");
            }
        }
        assert!(m.s.lock().unwrap().writes.iter().map(|w| w.1 as u64).sum::<u64>() >= 16 * MB, "the data was written again");
    }

    #[test]
    fn extensive_refresh_puts_every_byte_back() {
        let m = Mem::new(21 * MB);
        let dead = 13 * MB / SECTOR;
        m.s.lock().unwrap().liar.insert(dead); // reads fine at first, never holds a write
        let o = Options { extensive: true, ..Options::whole(m.total) };
        let v = run_mode(&m, 2, Mode::Refresh, &o);
        assert_eq!((&v["errors"], &v["zeroed"]), (&json!(1), &json!(0)), "{v}");
        assert_eq!((&v["bad"], &v["lost_bytes"]), (&json!([[13 * MB, 4096]]), &json!(4096)));
        for n in (0..m.total / SECTOR).filter(|n| n / 8 != dead / 8) {
            assert_eq!(m.sector(n), content(n), "sector {n}");
        }
        let written: u64 = m.s.lock().unwrap().writes.iter().map(|w| w.1 as u64).sum();
        assert!(written >= 2 * m.total, "every block was written twice");
    }

    #[test]
    fn a_stop_never_leaves_a_block_without_its_data() {
        let mut m = Mem::new(8 * MB);
        let (mut buf, mut copy) = (vec![0u8; CHUNK], Vec::new());
        // the stop is already there when the block starts
        refresh_block(&mut m, 0, &mut buf, &mut copy, true, 6 * MB, &AtomicBool::new(true)).unwrap();
        assert!((0..m.total / SECTOR).all(|n| m.sector(n) == content(n)));
        assert_eq!(m.s.lock().unwrap().writes.len(), 2);
    }

    #[test]
    fn reinitialize_overwrites_as_often_as_chosen() {
        for level in [1, 2, 3, 7] {
            let m = Mem::new(9 * MB);
            let o = Options::parse(&json!({"level": level}), m.total);
            let v = run_mode(&m, 1, Mode::Reinit, &o);
            assert_eq!((&v["errors"], &v["passes"]), (&json!(0), &json!(level + 1)));
            assert_eq!(m.s.lock().unwrap().writes.iter().map(|w| w.1 as u64).sum::<u64>(), level * m.total);
            assert!((0..m.total / SECTOR).all(|n| m.sector(n) == vec![0u8; 512]));
        }
        let level = |v: Value| Options::parse(&v, MB).level;
        assert_eq!((level(json!({})), level(json!({"level": 0})), level(json!({"level": 9999}))), (2, 1, MAX_LEVEL));
    }

    #[test]
    fn the_fix_looks_around_and_at_the_partition_table() {
        let m = Mem::new(64 * MB);
        let (first, last, beside, far) = (3, m.total / SECTOR - 1, (30 * MB + 700 * 1024) / SECTOR, 50 * MB / SECTOR);
        m.s.lock().unwrap().bad.extend([first, last, 30 * MB / SECTOR, beside, far]);
        let v = run_fix(&m, &Targets { bad: vec![(30 * MB, 4096)], near: vec![] });
        assert_eq!((&v["verdict"], &v["zeroed"]), (&json!("fixed"), &json!(4)));
        assert!(m.s.lock().unwrap().bad.contains(&far), "not looked at");
    }

    #[test]
    fn files_that_lost_data_come_first() {
        let mut o = crate::files::Owners::default();
        o.files.insert("a".into(), [4096].into());
        o.files.insert("b".into(), [8192, 40960].into());
        assert_eq!(files_json(&o, &[(36864, 8192)]), json!({"count": 2, "unknown": false,
            "list": [{"path": "b", "damaged": true}, {"path": "a", "damaged": false}]}));
    }

    #[test]
    fn stops_after_the_chosen_number_of_errors() {
        let m = Mem::new(80 * MB);
        m.s.lock().unwrap().dead.extend((0..10).map(|i| (i * 8 * MB + MB) / SECTOR));
        let v = run_mode(&m, 1, Mode::Read, &Options { stop_errors: 3, ..Options::whole(m.total) });
        assert_eq!((&v["errors"], &v["limit"], &v["aborted"]), (&json!(3), &json!(true), &json!(true)));
        assert_eq!(v["done"], 20 * MB);
    }

    #[test]
    fn only_a_read_test_never_writes() {
        assert!(!Mode::Read.writes() && !Mode::Read.destroys() && !Mode::Refresh.destroys());
        for m in ["read", "write", "write_read", "refresh", "reinit"] {
            assert_eq!(Mode::parse(m).unwrap().name(), m);
        }
        assert!(Mode::parse("format").is_none());
    }

    /// Speed with 1..8 readers on a real file or device:
    /// DG_BENCH=D:\big.file cargo test --release bench_readers -- --ignored --nocapture
    #[test]
    #[ignore]
    fn bench_readers() {
        let dev = std::env::var("DG_BENCH").expect("DG_BENCH");
        let mut len = std::fs::metadata(&dev).map(|m| m.len()).unwrap_or(0);
        if let Some(n) = std::env::var("DG_BENCH_SIZE").ok().and_then(|s| s.parse().ok()) {
            len = n;
        }
        for workers in [1, 2, 4, 8, 1, 2, 4, 8] {
            let st = Mutex::new(json!({"running": true, "total": len}));
            surface_test(&dev, None, len, Mode::Read, &Options::whole(len), workers, &st, &AtomicBool::new(false));
            let v = st.into_inner().unwrap();
            println!("{workers} readers: {} MB/s, median {}, slowest {}, slow {}, errors {} {}", v["avg_mbps"], v["median_mbps"], v["min_mbps"], v["slow"], v["errors"], v["error"]);
        }
    }

    /// The whole path on a real device with bad sectors (scsi_debug, dm): scan, then fix.
    /// DG_DEVICE=/dev/sdX DG_DEVICE_SIZE=bytes cargo test real_device -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_device() {
        let dev = std::env::var("DG_DEVICE").expect("DG_DEVICE");
        let total: u64 = std::env::var("DG_DEVICE_SIZE").unwrap().parse().unwrap();
        let (st, stop) = (Mutex::new(json!({"running": true, "total": total})), AtomicBool::new(false));
        surface_test(&dev, None, total, Mode::Read, &Options::whole(total), 2, &st, &stop);
        let mut rt = st.into_inner().unwrap();
        println!("scan: errors {} bad {} error {}", rt["errors"], rt["bad"], rt["error"]);
        let st = Mutex::new(json!({"running": true, "total": total}));
        quick_fix(&dev, None, total, &Targets { bad: ranges_of(&rt["bad"]), near: vec![] }, &st, &stop);
        let fix = st.into_inner().unwrap();
        println!("fix: {fix}");
        apply_fix(&mut rt, &fix);
        println!("after: errors {} repaired {}", rt["errors"], rt["repaired"]);
    }
}
