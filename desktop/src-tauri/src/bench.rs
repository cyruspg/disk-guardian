//! Benchmark of a drive through a temporary file on one of its volumes.
//!
//! - `bench`: the four tests people know from CrystalDiskMark (sequential 1 MiB with 8 and
//!   1 requests at a time, random 4 KiB with 32 and 1), read and write, then a real copy of
//!   one large file and of many small ones. As there: one thread, the system cache is
//!   bypassed, the drive's own cache is not, and the best of several runs counts.
//! - `sustain`: one long sequential write. Most SSDs write to a fast cache first; this
//!   finds its size and the speed that is left when it is full.
//!
//! The collector runs this as administrator / root in folders that other users can write
//! to, so an existing file is never opened: the test file has a random name, must be new
//! and deletes itself when it is closed (also after a crash). The files of the copy test
//! are in a new folder that only administrators can change.
//!
//! Linux: the collector's systemd unit sees the file systems read-only and has the lowest
//! I/O priority, so it starts `disk-guardian --bench <json>` outside of it (`spawn`). The
//! capacity and speed tests of flashtest.rs, which also write files, go the same way.

use serde_json::{json, Value};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::collector::now;
use crate::flashtest::{fill, finish, pin, update, Buf, Pinned};

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;
/// the test file; smaller on slow drives (see `prepare`)
const FILE_SIZE: u64 = GIB;
const FILE_MIN: u64 = 64 * MIB;
/// writing the test file stops after this time (but not below FILE_MIN)
const PREPARE_SECS: f64 = 12.0;
/// a write run ends early after this much: enough to measure, and less wear
const RUN_WRITE_CAP: u64 = 8 * GIB;
/// always left free on the volume
pub const KEEP_FREE: u64 = 2 * GIB;
/// free space that a benchmark needs (test file, both copies of the copy test)
pub const NEEDS_FREE: u64 = KEEP_FREE + 3 * GIB;
const SUSTAIN_MAX: u64 = 200 * GIB;
const SUSTAIN_SECS: f64 = 150.0;
const SUSTAIN_BLOCK: usize = 8 << 20;

struct Spec {
    id: &'static str,
    block: usize,
    depth: usize,
    random: bool,
}

const SPECS: [Spec; 4] = [
    Spec { id: "seq_q8", block: 1 << 20, depth: 8, random: false },
    Spec { id: "seq_q1", block: 1 << 20, depth: 1, random: false },
    Spec { id: "rnd_q32", block: 4096, depth: 32, random: true },
    Spec { id: "rnd_q1", block: 4096, depth: 1, random: true },
];

/// How much a sustained write may write with `free` of `size` bytes free.
pub fn sustain_bytes(free: u64, size: u64) -> u64 {
    (free / 2).min(size / 3).min(SUSTAIN_MAX).min(free.saturating_sub(KEEP_FREE)) / GIB * GIB
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn mbps(bytes: u64, secs: f64) -> f64 {
    if secs > 0.0 { round2(bytes as f64 / 1e6 / secs) } else { 0.0 }
}

fn random() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    // seeded by the system for every RandomState
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(now());
    h.finish() | 1
}

// ------------------------------------------------------------------ latency

/// Latencies in buckets 1/64 octave wide (about 1.5 % apart).
struct Latency {
    buckets: Vec<u32>,
    sum: u128,
    n: u64,
}

impl Latency {
    fn new() -> Latency {
        Latency { buckets: vec![0; 64 * 60], sum: 0, n: 0 }
    }

    fn index(ns: u64) -> usize {
        if ns < 64 {
            return ns as usize;
        }
        let e = 63 - ns.leading_zeros() as usize;
        (e - 5) * 64 + ((ns >> (e - 6)) & 63) as usize
    }

    fn value(i: usize) -> u64 {
        if i < 64 { i as u64 } else { (64 + (i % 64) as u64) << (i / 64 - 1) }
    }

    fn add(&mut self, d: Duration) {
        let ns = d.as_nanos().min(u64::MAX as u128) as u64;
        let i = Self::index(ns).min(self.buckets.len() - 1);
        self.buckets[i] += 1;
        self.sum += ns as u128;
        self.n += 1;
    }

    fn mean_us(&self) -> f64 {
        if self.n == 0 { 0.0 } else { round2(self.sum as f64 / self.n as f64 / 1000.0) }
    }

    fn percentile_us(&self, p: f64) -> f64 {
        let want = (self.n as f64 * p).ceil() as u64;
        let mut seen = 0;
        for (i, c) in self.buckets.iter().enumerate() {
            seen += *c as u64;
            if seen >= want && seen > 0 {
                return round2(Self::value(i) as f64 / 1000.0);
            }
        }
        0.0
    }
}

// ------------------------------------------------------------------ queue

/// Several requests at a time from one thread: I/O completion port on Windows, native AIO
/// on Linux. A buffer belongs to the system from `submit` until `wait` returns its slot.
#[cfg(windows)]
mod queue {
    use std::io;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{ReadFile, WriteFile};
    use windows_sys::Win32::System::IO::{CreateIoCompletionPort, GetOverlappedResult, GetQueuedCompletionStatusEx, OVERLAPPED, OVERLAPPED_ENTRY};

    const ERROR_IO_PENDING: u32 = 997;
    const WAIT_TIMEOUT: u32 = 258;

    pub struct Queue {
        file: HANDLE,
        port: HANDLE,
        ovs: Box<[OVERLAPPED]>,
        entries: Vec<OVERLAPPED_ENTRY>,
    }

    /// The completion port of a file: it can only be set once, so it lives as long as the file.
    pub struct Port(HANDLE);

    impl Port {
        pub fn new(f: &std::fs::File) -> io::Result<Port> {
            // SAFETY: a valid file handle; the port is closed in Drop
            let port = unsafe { CreateIoCompletionPort(f.as_raw_handle() as HANDLE, std::ptr::null_mut(), 0, 1) };
            if port.is_null() || port == INVALID_HANDLE_VALUE { Err(io::Error::last_os_error()) } else { Ok(Port(port)) }
        }
    }

    impl Drop for Port {
        fn drop(&mut self) {
            // SAFETY: opened in new()
            unsafe { CloseHandle(self.0) };
        }
    }

    impl Queue {
        pub fn new(f: &std::fs::File, port: &Port, depth: usize) -> io::Result<Queue> {
            // SAFETY: all-zero is a valid value for both C structs
            let (ovs, entries) = unsafe {
                ((0..depth).map(|_| std::mem::zeroed()).collect::<Vec<OVERLAPPED>>().into_boxed_slice(),
                 (0..depth).map(|_| std::mem::zeroed()).collect())
            };
            Ok(Queue { file: f.as_raw_handle() as HANDLE, port: port.0, ovs, entries })
        }

        /// SAFETY: `buf` (`len` bytes) must stay valid until `wait` returns `slot`.
        pub unsafe fn submit(&mut self, slot: usize, buf: *mut u8, len: usize, off: u64, write: bool) -> io::Result<()> {
            let ov = &mut self.ovs[slot];
            *ov = std::mem::zeroed();
            ov.Anonymous.Anonymous.Offset = off as u32;
            ov.Anonymous.Anonymous.OffsetHigh = (off >> 32) as u32;
            let ok = if write {
                WriteFile(self.file, buf, len as u32, std::ptr::null_mut(), ov)
            } else {
                ReadFile(self.file, buf, len as u32, std::ptr::null_mut(), ov)
            };
            // finished at once or pending: either way the port gets the completion
            if ok != 0 || GetLastError() == ERROR_IO_PENDING { Ok(()) } else { Err(io::Error::last_os_error()) }
        }

        /// Waits for at least one request; nothing after a timeout.
        pub fn wait(&mut self, done: &mut Vec<(usize, io::Result<usize>)>) -> io::Result<()> {
            let mut n = 0u32;
            // SAFETY: `entries` has room for the number that is passed
            let ok = unsafe { GetQueuedCompletionStatusEx(self.port, self.entries.as_mut_ptr(), self.entries.len() as u32, &mut n, 1000, 0) };
            if ok == 0 {
                // SAFETY: no preconditions
                return if unsafe { GetLastError() } == WAIT_TIMEOUT { Ok(()) } else { Err(io::Error::last_os_error()) };
            }
            let base = self.ovs.as_ptr() as usize;
            for e in &self.entries[..n as usize] {
                let slot = (e.lpOverlapped as usize - base) / std::mem::size_of::<OVERLAPPED>();
                let mut bytes = 0u32;
                // SAFETY: a completed request of this file
                let ok = unsafe { GetOverlappedResult(self.file, e.lpOverlapped, &mut bytes, 0) };
                done.push((slot, if ok != 0 { Ok(bytes as usize) } else { Err(io::Error::last_os_error()) }));
            }
            Ok(())
        }
    }
}

#[cfg(target_os = "linux")]
mod queue {
    use std::ffi::{c_long, c_ulong};
    use std::io;
    use std::os::fd::AsRawFd;

    extern "C" {
        fn syscall(num: c_long, ...) -> c_long;
    }

    // io_setup, io_destroy, io_submit, io_getevents
    #[cfg(target_arch = "x86_64")]
    const SYS: [c_long; 4] = [206, 207, 209, 208];
    #[cfg(not(target_arch = "x86_64"))]
    const SYS: [c_long; 4] = [0, 1, 2, 4];

    /// struct iocb of linux/aio_abi.h (little endian)
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Iocb {
        data: u64,
        key: u32,
        rw_flags: u32,
        opcode: u16,
        reqprio: i16,
        fd: u32,
        buf: u64,
        nbytes: u64,
        offset: i64,
        reserved: u64,
        flags: u32,
        resfd: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Event {
        data: u64,
        obj: u64,
        res: i64,
        res2: i64,
    }

    #[repr(C)]
    struct Timespec {
        sec: i64,
        nsec: i64,
    }

    pub struct Port;

    impl Port {
        pub fn new(_: &std::fs::File) -> io::Result<Port> {
            Ok(Port)
        }
    }

    pub struct Queue {
        fd: u32,
        ctx: c_ulong,
        cbs: Box<[Iocb]>,
        events: Vec<Event>,
    }

    impl Queue {
        pub fn new(f: &std::fs::File, _: &Port, depth: usize) -> io::Result<Queue> {
            let mut ctx: c_ulong = 0;
            // SAFETY: io_setup writes the context to `ctx`
            if unsafe { syscall(SYS[0], depth as c_long, &mut ctx as *mut c_ulong) } < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Queue { fd: f.as_raw_fd() as u32, ctx, cbs: vec![Iocb::default(); depth].into_boxed_slice(), events: vec![Event::default(); depth] })
        }

        /// SAFETY: `buf` (`len` bytes) must stay valid until `wait` returns `slot`.
        pub unsafe fn submit(&mut self, slot: usize, buf: *mut u8, len: usize, off: u64, write: bool) -> io::Result<()> {
            let cb = &mut self.cbs[slot];
            *cb = Iocb { data: slot as u64, opcode: u16::from(write), fd: self.fd, buf: buf as u64, nbytes: len as u64, offset: off as i64, ..Iocb::default() };
            let mut list = [cb as *mut Iocb];
            if syscall(SYS[2], self.ctx, 1 as c_long, list.as_mut_ptr()) == 1 { Ok(()) } else { Err(io::Error::last_os_error()) }
        }

        /// Waits for at least one request; nothing after a timeout.
        pub fn wait(&mut self, done: &mut Vec<(usize, io::Result<usize>)>) -> io::Result<()> {
            let mut ts = Timespec { sec: 1, nsec: 0 };
            // SAFETY: `events` has room for the number that is passed
            let n = unsafe { syscall(SYS[3], self.ctx, 1 as c_long, self.events.len() as c_long, self.events.as_mut_ptr(), &mut ts as *mut Timespec) };
            if n < 0 {
                let e = io::Error::last_os_error();
                return if e.kind() == io::ErrorKind::Interrupted { Ok(()) } else { Err(e) };
            }
            for e in &self.events[..n as usize] {
                done.push((e.data as usize, if e.res >= 0 { Ok(e.res as usize) } else { Err(io::Error::from_raw_os_error(-e.res as i32)) }));
            }
            Ok(())
        }
    }

    impl Drop for Queue {
        fn drop(&mut self) {
            // SAFETY: created in new(); waits for requests that are still running
            unsafe { syscall(SYS[1], self.ctx) };
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod queue {
    use std::io;

    pub struct Port;
    pub struct Queue;

    impl Port {
        pub fn new(_: &std::fs::File) -> io::Result<Port> {
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    impl Queue {
        pub fn new(_: &std::fs::File, _: &Port, _: usize) -> io::Result<Queue> {
            Err(io::ErrorKind::Unsupported.into())
        }

        pub unsafe fn submit(&mut self, _: usize, _: *mut u8, _: usize, _: u64, _: bool) -> io::Result<()> {
            Err(io::ErrorKind::Unsupported.into())
        }

        pub fn wait(&mut self, _: &mut Vec<(usize, io::Result<usize>)>) -> io::Result<()> {
            Err(io::ErrorKind::Unsupported.into())
        }
    }
}

use queue::{Port, Queue};

// ------------------------------------------------------------------ test file

/// The test file: new, only ours, past the system cache, gone when it is closed.
struct TestFile {
    // fields are dropped in this order: the port before the file
    port: Port,
    f: fs::File,
}

impl TestFile {
    fn create(root: &Path) -> io::Result<TestFile> {
        let path = root.join(format!("DiskGuardian-{:016x}.tmp", random()));
        let mut o = fs::OpenOptions::new();
        o.read(true).write(true).create_new(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use std::os::windows::io::AsRawHandle;
            // GENERIC_READ | GENERIC_WRITE | DELETE
            o.access_mode(0x8000_0000 | 0x4000_0000 | 0x0001_0000).share_mode(0);
            // FILE_FLAG_OVERLAPPED | FILE_FLAG_NO_BUFFERING | FILE_FLAG_DELETE_ON_CLOSE
            o.custom_flags(0x4000_0000 | 0x2000_0000 | 0x0400_0000);
            let f = o.open(&path)?;
            // in a compressed folder every request would go through the cache
            const FSCTL_SET_COMPRESSION: u32 = 0x0009_C040;
            let (none, mut n) = (0u16, 0u32);
            // SAFETY: a valid handle and a 2 byte input; not every file system knows it
            unsafe {
                let mut ov: windows_sys::Win32::System::IO::OVERLAPPED = std::mem::zeroed();
                let h = f.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE;
                if windows_sys::Win32::System::IO::DeviceIoControl(h, FSCTL_SET_COMPRESSION, &none as *const u16 as _, 2, std::ptr::null_mut(), 0, &mut n, &mut ov) == 0
                    && windows_sys::Win32::Foundation::GetLastError() == 997 {
                    windows_sys::Win32::System::IO::GetOverlappedResult(h, &ov, &mut n, 1);
                }
            }
            Ok(TestFile { port: Port::new(&f)?, f })
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::OpenOptionsExt;
            const O_DIRECT: i32 = if cfg!(target_arch = "aarch64") { 0o200000 } else { 0o40000 };
            let f = o.mode(0o600).custom_flags(O_DIRECT).open(&path);
            // without a name from here on (a file that was refused may exist all the same)
            if f.is_ok() || f.as_ref().is_err_and(|e| e.raw_os_error() == Some(22)) {
                let _ = fs::remove_file(&path);
            }
            let f = f?;
            Ok(TestFile { port: Port::new(&f)?, f })
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            let _ = (path, o);
            Err(io::ErrorKind::Unsupported.into())
        }
    }
}

struct Run<'a> {
    block: usize,
    depth: usize,
    random: bool,
    write: bool,
    /// bytes of the file that are used
    size: u64,
    /// ends after this time or number of bytes; also at the end of the file with `once`
    secs: f64,
    cap: u64,
    once: bool,
    stop: &'a AtomicBool,
}

struct Measured {
    bytes: u64,
    secs: f64,
    lat: Latency,
}

impl Measured {
    fn mbps(&self) -> f64 {
        mbps(self.bytes, self.secs)
    }
}

/// One run: keeps `depth` requests going and counts what completes in the time. `each` is
/// told about every completion (bytes so far, seconds so far).
fn measure(t: &TestFile, r: &Run, mut each: impl FnMut(u64, f64)) -> io::Result<Measured> {
    let blocks = r.size / r.block as u64;
    if blocks == 0 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut bufs: Vec<Buf> = Vec::new();
    let seed = random();
    for i in 0..r.depth {
        let mut b = Buf::new(r.block).ok_or(io::ErrorKind::OutOfMemory)?;
        if r.write {
            fill(b.get(), seed, (i * r.block) as u64);
        }
        bufs.push(b);
    }
    let mut q = Queue::new(&t.f, &t.port, r.depth)?;
    let (mut rng, mut next, mut inflight) = (seed, 0u64, 0usize);
    let mut started = vec![Instant::now(); r.depth];
    let mut idle: Vec<usize> = (0..r.depth).collect();
    let mut done = Vec::with_capacity(r.depth);
    let mut lat = Latency::new();
    let (mut bytes, mut issued, mut ended, mut failed) = (0u64, 0u64, None, None);
    let t0 = Instant::now();
    loop {
        while ended.is_none() && failed.is_none() {
            if r.once && next >= blocks {
                break;
            }
            let Some(slot) = idle.pop() else { break };
            let at = if r.random {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                rng % blocks
            } else {
                next % blocks
            };
            next += 1;
            started[slot] = Instant::now();
            // SAFETY: `bufs` outlives the requests: the loop only ends when none is left
            match unsafe { q.submit(slot, bufs[slot].get().as_mut_ptr(), r.block, at * r.block as u64, r.write) } {
                Ok(()) => {
                    inflight += 1;
                    issued += r.block as u64;
                }
                Err(e) => failed = Some(e),
            }
        }
        if inflight == 0 {
            break;
        }
        done.clear();
        if let Err(e) = q.wait(&mut done) {
            // the system may still write to the buffers: never free them
            std::mem::forget((q, bufs));
            return Err(e);
        }
        let t = Instant::now();
        let secs = (t - t0).as_secs_f64();
        for (slot, res) in done.drain(..) {
            inflight -= 1;
            idle.push(slot);
            match res {
                Ok(n) if n == r.block => {
                    // what completes after the end only counts if nothing did before
                    if ended.is_none() || bytes == 0 {
                        bytes += n as u64;
                        lat.add(t - started[slot]);
                        if ended.is_some() {
                            ended = Some(secs);
                        }
                    }
                }
                Ok(_) => failed = failed.or(Some(io::ErrorKind::UnexpectedEof.into())),
                Err(e) => failed = failed.or(Some(e)),
            }
        }
        if ended.is_none() {
            each(bytes, secs);
            if secs >= r.secs || issued >= r.cap || r.stop.load(Ordering::Relaxed) {
                ended = Some(secs);
            }
        }
    }
    let secs = ended.unwrap_or_else(|| t0.elapsed().as_secs_f64());
    match failed {
        Some(e) => Err(e),
        None => Ok(Measured { bytes, secs, lat }),
    }
}

// ------------------------------------------------------------------ copy test

const COPY_SECS: f64 = 5.0;
const SMALL_FILES: usize = 1500;
const SMALL_SIZES: [usize; 6] = [4 << 10, 8 << 10, 16 << 10, 32 << 10, 64 << 10, 128 << 10];

/// A new folder that other users cannot change (Windows: administrators, the system and
/// whoever created it; Linux: 0700, and pinned for file systems without owners). Deletes
/// itself with everything in it.
struct PrivateDir {
    name: PathBuf,
    dir: Pinned,
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        for e in fs::read_dir(&self.dir.path).into_iter().flatten().flatten() {
            let p = e.path();
            let _ = if e.file_type().is_ok_and(|t| t.is_dir()) { fs::remove_dir_all(p) } else { fs::remove_file(p) };
        }
        let _ = fs::remove_dir(&self.name);
    }
}

fn private_dir(root: &Path) -> io::Result<PrivateDir> {
    let dir = root.join(format!("DiskGuardian-{:016x}", random()));
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
        use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
        use windows_sys::Win32::Storage::FileSystem::CreateDirectoryW;
        let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
        let sddl = wide(std::ffi::OsStr::new("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)"));
        let path = wide(dir.as_os_str());
        // SAFETY: zero-terminated strings; the descriptor is freed after use
        unsafe {
            let mut sd = std::ptr::null_mut();
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), 1, &mut sd, std::ptr::null_mut()) == 0 {
                return Err(io::Error::last_os_error());
            }
            let sa = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd, bInheritHandle: 0 };
            let ok = CreateDirectoryW(path.as_ptr(), &sa);
            let e = io::Error::last_os_error();
            windows_sys::Win32::Foundation::LocalFree(sd);
            if ok == 0 {
                return Err(e);
            }
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
    }
    Ok(PrivateDir { dir: pin(&dir)?, name: dir })
}

/// A short text for the elevated program (a drive password). Deleted on drop.
pub struct SecretFile(PrivateDir);

impl SecretFile {
    pub fn path(&self) -> PathBuf {
        self.0.name.join("secret")
    }
}

pub fn secret_file(text: &str) -> io::Result<SecretFile> {
    let f = SecretFile(private_dir(&std::env::temp_dir())?);
    fs::write(f.path(), text)?;
    Ok(f)
}

/// Opens a file of the copy test; a link in its place is refused.
fn open_own(path: &Path, write: bool) -> io::Result<fs::File> {
    let mut o = fs::OpenOptions::new();
    o.read(true).write(write);
    #[cfg(target_os = "linux")]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut o, crate::flashtest::O_NOFOLLOW);
    o.open(path)
}

/// Writes the files out and forgets them, so that the copy reads from the drive.
fn evict(path: &Path) -> io::Result<()> {
    let f = open_own(path, true)?;
    f.sync_data()?;
    drop(f);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // opening a file with FILE_FLAG_NO_BUFFERING drops its pages from the cache
        fs::OpenOptions::new().read(true).custom_flags(0x2000_0000).open(path)?;
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        extern "C" {
            fn posix_fadvise(fd: i32, offset: i64, len: i64, advice: i32) -> i32;
        }
        let f = open_own(path, false)?;
        // SAFETY: a valid descriptor; 4 = POSIX_FADV_DONTNEED
        unsafe { posix_fadvise(f.as_raw_fd(), 0, 0, 4) };
    }
    Ok(())
}

/// Read and write, not fs::copy: some file systems only make a reference to the old data.
fn copy_file(from: &Path, to: &Path, buf: &mut [u8], stop: &AtomicBool) -> io::Result<u64> {
    use std::io::{Read, Write};
    let (mut a, mut b) = (open_own(from, false)?, fs::OpenOptions::new().write(true).create_new(true).open(to)?);
    let mut n = 0u64;
    while !stop.load(Ordering::Relaxed) {
        let k = a.read(buf)?;
        if k == 0 {
            break;
        }
        b.write_all(&buf[..k])?;
        n += k as u64;
    }
    Ok(n)
}

/// Copies one large file and many small ones as a file manager does, until the copy is on
/// the drive. `expect` = sequential write speed in MB/s, for the size of the large file.
fn copy_test(root: &Path, expect: f64, stop: &AtomicBool, written: &mut u64, mut step: impl FnMut(f64)) -> io::Result<Value> {
    let own = private_dir(root)?;
    let dir = &own.dir.path;
    let mut buf = vec![0u8; MIB as usize];
    let seed = random();
    let mut write_new = |path: &Path, size: u64, buf: &mut [u8]| -> io::Result<()> {
        use std::io::Write;
        let mut f = fs::OpenOptions::new().write(true).create_new(true).open(path)?;
        let mut at = 0u64;
        while at < size && !stop.load(Ordering::Relaxed) {
            let n = (size - at).min(MIB) as usize;
            fill(&mut buf[..n], seed ^ size, at);
            f.write_all(&buf[..n])?;
            at += n as u64;
        }
        *written += at;
        Ok(())
    };
    // ---- one large file
    let size = ((expect * 1e6 * COPY_SECS / 2.0) as u64).clamp(FILE_MIN, GIB) / MIB * MIB;
    let (src, dst) = (dir.join("large"), dir.join("large-copy"));
    write_new(&src, size, &mut buf)?;
    evict(&src)?;
    step(0.35);
    let t0 = Instant::now();
    let n = copy_file(&src, &dst, &mut buf, stop)?;
    open_own(&dst, true)?.sync_all()?;
    let large = mbps(n, t0.elapsed().as_secs_f64());
    let _ = (fs::remove_file(&src), fs::remove_file(&dst));
    step(0.6);
    // ---- many small files
    let new_dir = |name: &str| fs::create_dir(dir.join(name)).and_then(|()| pin(&dir.join(name)));
    let (from, to) = (new_dir("small")?, new_dir("small-copy")?);
    let (from, to) = (&from.path, &to.path);
    let (mut count, t0) = (0, Instant::now());
    while count < SMALL_FILES && !stop.load(Ordering::Relaxed) && (count < 100 || t0.elapsed().as_secs_f64() < COPY_SECS * 2.0) {
        let p = from.join(count.to_string());
        write_new(&p, SMALL_SIZES[count % SMALL_SIZES.len()] as u64, &mut buf)?;
        evict(&p)?;
        count += 1;
    }
    step(0.8);
    let (mut small, mut files) = (0u64, 0u64);
    let t0 = Instant::now();
    for i in 0..count {
        if stop.load(Ordering::Relaxed) || t0.elapsed().as_secs_f64() > COPY_SECS * 2.0 {
            break;
        }
        small += copy_file(&from.join(i.to_string()), &to.join(i.to_string()), &mut buf, stop)?;
        files += 1;
    }
    flush_all(root, to, files)?;
    let secs = t0.elapsed().as_secs_f64();
    *written += n + small;
    step(1.0);
    Ok(json!({"large": large, "large_size": n, "small": mbps(small, secs), "files": files, "files_s": (files as f64 / secs.max(1e-3)).round()}))
}

/// Everything written so far is on the drive when this returns.
fn flush_all(root: &Path, dir: &Path, files: u64) -> io::Result<()> {
    #[cfg(windows)]
    {
        // the whole volume at once (administrators only)
        let vol = root.to_string_lossy().trim_end_matches('\\').to_string();
        if vol.len() == 2 {
            if let Ok(v) = fs::OpenOptions::new().read(true).write(true).open(format!(r"\\.\{vol}")) {
                if v.sync_all().is_ok() {
                    return Ok(());
                }
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        extern "C" {
            fn syncfs(fd: i32) -> i32;
        }
        // SAFETY: a valid descriptor
        if unsafe { syncfs(fs::File::open(root)?.as_raw_fd()) } == 0 {
            return Ok(());
        }
    }
    let _ = root;
    for i in 0..files {
        open_own(&dir.join(i.to_string()), true)?.sync_all()?;
    }
    Ok(())
}

// ------------------------------------------------------------------ tests

/// `{"kind": "bench" | "sustain", "roots": [..], "runs", "secs", "max"}`: the first folder
/// of `roots` that takes a file is used. Progress and result go to `st`. Also the tests of
/// flashtest.rs: `{"kind": "capacity" | "speed", "root", "free", "used"}`.
pub fn run(req: &Value, st: &Mutex<Value>, stop: &AtomicBool) {
    let started = Instant::now();
    if let (Some(kind @ ("capacity" | "speed")), Some(root)) = (req["kind"].as_str(), req["root"].as_str()) {
        let free = req["free"].as_u64().unwrap_or(0);
        return if kind == "capacity" {
            crate::flashtest::capacity_test(Path::new(root), free, req["used"].as_u64().unwrap_or(0), st, stop)
        } else {
            crate::flashtest::speed_test(Path::new(root), free, st, stop)
        };
    }
    let mut last = io::Error::from(io::ErrorKind::NotFound);
    let mut found = None;
    for root in req["roots"].as_array().into_iter().flatten().filter_map(Value::as_str).map(PathBuf::from) {
        match TestFile::create(&root) {
            Ok(f) => {
                found = Some((root, f));
                break;
            }
            Err(e) => last = e,
        }
    }
    let Some((root, file)) = found else {
        return finish(st, json!({"error": last.to_string()}));
    };
    update(st, json!({"volume": root.to_string_lossy()}));
    let mut written = 0;
    let res = if req["kind"] == "sustain" {
        sustain(&file, req["max"].as_u64().unwrap_or(0), st, stop, &mut written)
    } else {
        bench(&root, file, req, st, stop, &mut written)
    };
    match res {
        Ok(mut v) => {
            v["aborted"] = json!(stop.load(Ordering::SeqCst));
            v["written"] = json!(written);
            v["seconds"] = json!(started.elapsed().as_secs());
            v["progress"] = json!(100.0);
            v["phase"] = Value::Null;
            v["live"] = Value::Null;
            finish(st, v);
        }
        Err(e) => finish(st, json!({"error": e.to_string(), "written": written})),
    }
}

/// Fills the test file (reads of a part that was never written would not reach the drive).
/// Returns its size.
fn prepare(t: &TestFile, st: &Mutex<Value>, stop: &AtomicBool) -> io::Result<u64> {
    t.f.set_len(FILE_SIZE)?;
    // a slow drive gets a smaller file
    let enough = AtomicBool::new(false);
    let r = Run { block: MIB as usize, depth: 1, random: false, write: true, size: FILE_SIZE, secs: f64::MAX, cap: u64::MAX, once: true, stop: &enough };
    let m = measure(t, &r, |bytes, secs| {
        if stop.load(Ordering::Relaxed) || (bytes >= FILE_MIN && secs > PREPARE_SECS) {
            enough.store(true, Ordering::Relaxed);
        }
        if bytes % (32 * MIB) == 0 {
            update(st, json!({"progress": round2(bytes as f64 / FILE_SIZE as f64 * 4.0)}));
        }
    })?;
    let size = m.bytes;
    if size < FILE_SIZE {
        t.f.set_len(size)?;
    }
    t.f.sync_all()?;
    Ok(size)
}

fn bench(root: &Path, file: TestFile, req: &Value, st: &Mutex<Value>, stop: &AtomicBool, written: &mut u64) -> io::Result<Value> {
    let runs = req["runs"].as_u64().unwrap_or(3).clamp(1, 5);
    let secs = req["secs"].as_f64().unwrap_or(3.0).clamp(0.2, 5.0);
    update(st, json!({"phase": "prepare", "progress": 0.0}));
    let size = prepare(&file, st, stop)?;
    *written += size;
    let mut results = json!({});
    let total = (SPECS.len() * 2) as f64 * runs as f64;
    let mut step = 0.0;
    for write in [false, true] {
        for s in &SPECS {
            let dir = if write { "write" } else { "read" };
            let mut best: Option<Measured> = None;
            for _ in 0..runs {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                update(st, json!({"phase": format!("{}_{dir}", s.id)}));
                let r = Run { block: s.block, depth: s.depth, random: s.random, write, size, secs, cap: if write { RUN_WRITE_CAP } else { u64::MAX }, once: false, stop };
                let mut shown = 0.0;
                let m = measure(&file, &r, |bytes, t| {
                    if t - shown >= 0.25 {
                        shown = t;
                        update(st, json!({"live": mbps(bytes, t), "progress": round2(4.0 + (step + (t / secs).min(1.0)) / total * 86.0)}));
                    }
                })?;
                step += 1.0;
                if write {
                    *written += m.bytes;
                }
                if best.as_ref().map_or(true, |b| m.mbps() > b.mbps()) {
                    best = Some(m);
                }
            }
            if let Some(b) = best.filter(|b| b.bytes > 0 && !stop.load(Ordering::Relaxed)) {
                if results[s.id].is_null() {
                    results[s.id] = json!({});
                }
                results[s.id][dir] = json!({
                    "mbps": b.mbps(), "iops": (b.lat.n as f64 / b.secs).round(),
                    "us": b.lat.mean_us(), "p99": b.lat.percentile_us(0.99),
                });
                update(st, json!({"results": results}));
            }
        }
    }
    drop(file);
    let mut out = json!({"results": results, "size": size, "runs": runs, "secs": secs});
    if !stop.load(Ordering::Relaxed) && req["copy"] != false {
        update(st, json!({"phase": "copy", "live": Value::Null}));
        let expect = results.pointer("/seq_q1/write/mbps").and_then(Value::as_f64).unwrap_or(0.0);
        // the benchmark itself is done: a copy that fails does not spoil it
        match copy_test(root, expect, stop, written, |f| update(st, json!({"progress": round2(90.0 + f * 10.0)}))) {
            Ok(v) if !stop.load(Ordering::Relaxed) => out["copy"] = v,
            Ok(_) => {}
            Err(e) => out["copy_error"] = json!(e.to_string()),
        }
    }
    Ok(out)
}

/// One long write; the speed is taken for every unit of 16 MiB.
fn sustain(t: &TestFile, max: u64, st: &Mutex<Value>, stop: &AtomicBool, written: &mut u64) -> io::Result<Value> {
    if max < GIB {
        return Err(io::Error::new(io::ErrorKind::Other, "not enough free space"));
    }
    const UNIT: u64 = 2 * SUSTAIN_BLOCK as u64;
    update(st, json!({"phase": "sustain", "progress": 0.0, "total": max}));
    t.f.set_len(max)?;
    let r = Run { block: SUSTAIN_BLOCK, depth: 1, random: false, write: true, size: max, secs: SUSTAIN_SECS, cap: u64::MAX, once: true, stop };
    let mut speeds: Vec<f64> = Vec::new();
    let (mut unit_at, mut shown) = (0.0, 0.0);
    let m = measure(t, &r, |bytes, secs| {
        if bytes % UNIT == 0 {
            speeds.push(mbps(UNIT, secs - unit_at));
            unit_at = secs;
        }
        if secs - shown >= 0.5 {
            shown = secs;
            let recent = &speeds[speeds.len().saturating_sub(16)..];
            update(st, json!({
                "live": median(recent), "written": bytes, "map": cells(&speeds),
                "progress": round2((bytes as f64 / max as f64).max(secs / SUSTAIN_SECS) * 100.0),
            }));
        }
    })?;
    *written = m.bytes;
    let p = profile(&speeds, UNIT);
    Ok(json!({"map": cells(&speeds), "avg": m.mbps(), "fast": p.fast, "steady": p.steady, "cache_bytes": p.cache, "total": max}))
}

fn median(v: &[f64]) -> Option<f64> {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    s.get(s.len() / 2).copied().map(round2)
}

/// At most 100 values for the chart.
fn cells(speeds: &[f64]) -> Vec<f64> {
    let n = speeds.len();
    let c = n.min(100);
    (0..c).filter_map(|i| median(&speeds[i * n / c..(i + 1) * n / c])).collect()
}

struct Profile {
    fast: Option<f64>,
    steady: Option<f64>,
    /// written before the speed dropped for good
    cache: Option<u64>,
}

/// Speed at the start and at the end of the write, and where it drops in between.
fn profile(speeds: &[f64], unit: u64) -> Profile {
    let n = speeds.len();
    if n < 32 {
        return Profile { fast: median(speeds), steady: None, cache: None };
    }
    let (fast, steady) = (median(&speeds[..(n / 20).max(8)]).unwrap_or(0.0), median(&speeds[n - n / 5..]).unwrap_or(0.0));
    let mut p = Profile { fast: Some(fast), steady: Some(steady), cache: None };
    if steady < fast * 0.7 {
        let mid = (fast + steady) / 2.0;
        // one slow moment is not the end of the cache: the median of the next units decides
        let w = (n / 50).clamp(8, 64);
        p.cache = (0..n - w).find(|&i| median(&speeds[i..i + w]).is_some_and(|m| m < mid)).map(|i| (i + w / 2) as u64 * unit);
    }
    p
}

// ------------------------------------------------------------------ own process

/// `disk-guardian --bench <json>`: runs a benchmark as the calling user and prints its state
/// as one JSON object per line. Ends early when its input is closed or gets a line.
pub fn cli(arg: &str) -> bool {
    let Ok(req) = serde_json::from_str::<Value>(arg) else {
        eprintln!("usage: disk-guardian --bench '{{\"kind\": \"bench\", \"roots\": [\"<folder>\"]}}'");
        return false;
    };
    let st = Mutex::new(json!({"running": true}));
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        if req["watch"] == true {
            // blocks until then: the process exits below without waiting for it
            let stop: &'static AtomicBool = Box::leak(Box::new(AtomicBool::new(false)));
            std::thread::spawn(move || {
                let _ = io::stdin().read_line(&mut String::new());
                stop.store(true, Ordering::SeqCst);
            });
            s.spawn(|| run(&req, &st, stop));
        } else {
            s.spawn(|| run(&req, &st, &stop));
        }
        let mut last = String::new();
        loop {
            let v = st.lock().unwrap().clone();
            let line = v.to_string();
            if line != last {
                use std::io::Write;
                let mut out = io::stdout().lock();
                if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
                    std::process::exit(1); // nobody reads: the test file goes with the process
                }
                last = line;
            }
            if v["running"] != true {
                std::process::exit(i32::from(!v["error"].is_null()));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    })
}

/// Runs the benchmark for the collector (blocks): in this process, on Linux in one of its
/// own outside the sandbox of the systemd unit.
pub fn spawn(req: &Value, st: &Mutex<Value>, stop: &AtomicBool) {
    #[cfg(target_os = "linux")]
    if std::env::var_os("INVOCATION_ID").is_some() && Path::new("/run/systemd/system").is_dir() {
        if let Err(e) = outside(req, st, stop) {
            finish(st, json!({"error": e.to_string()}));
        }
        return;
    }
    run(req, st, stop);
}

#[cfg(target_os = "linux")]
fn outside(req: &Value, st: &Mutex<Value>, stop: &AtomicBool) -> io::Result<()> {
    use std::io::BufRead;
    use std::process::{Command, Stdio};
    let mut req = req.clone();
    req["watch"] = json!(true);
    let mut child = Command::new("systemd-run")
        .args(["--quiet", "--collect", "--pipe", "--wait", "--service-type=exec", "--"])
        .arg(std::env::current_exe()?)
        .args(["--bench", &req.to_string()])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let mut input = child.stdin.take();
    let out = child.stdout.take().expect("piped");
    let finished = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            // closing its input stops the child
            while !finished.load(Ordering::SeqCst) {
                if stop.load(Ordering::SeqCst) {
                    input.take();
                    break;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        });
        for line in io::BufReader::new(out).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                update(st, v);
            }
        }
        finished.store(true, Ordering::SeqCst);
    });
    let res = child.wait_with_output()?;
    if st.lock().unwrap()["running"] == true {
        let msg = String::from_utf8_lossy(&res.stderr).trim().chars().take(300).collect::<String>();
        return Err(io::Error::new(io::ErrorKind::Other, if msg.is_empty() { "the benchmark ended unexpectedly".into() } else { msg }));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latency_buckets_are_close() {
        for ns in [0, 5, 63, 64, 65, 127, 128, 1000, 12_345, 999_999, 5_000_000_000] {
            let v = Latency::value(Latency::index(ns));
            assert!(v <= ns && (ns - v) as f64 <= ns as f64 / 64.0, "{ns} -> {v}");
        }
        let mut l = Latency::new();
        for us in 1..=100 {
            l.add(Duration::from_micros(us));
        }
        assert_eq!(l.mean_us(), 50.5);
        assert!((97.0..=99.0).contains(&l.percentile_us(0.99)), "{}", l.percentile_us(0.99));
    }

    #[test]
    fn cache_is_found_where_the_speed_drops() {
        let unit = 16 * MIB;
        // 100 fast units, one of them with a hiccup, then slow
        let mut v = vec![5000.0; 100];
        v[30] = 200.0;
        v.extend(vec![1200.0; 200]);
        let p = profile(&v, unit);
        assert_eq!((p.fast, p.steady), (Some(5000.0), Some(1200.0)));
        let at = p.cache.unwrap() / unit;
        assert!((95..=105).contains(&at), "{at}");
        // the same speed throughout: no cache
        assert!(profile(&vec![500.0; 300], unit).cache.is_none());
        // too short to tell
        assert!(profile(&[5000.0, 100.0], unit).steady.is_none());
        assert_eq!(cells(&v).len(), 100);
    }

    #[test]
    fn sustained_write_leaves_room() {
        assert_eq!(sustain_bytes(24 * GIB, 500 * GIB), 12 * GIB);
        assert_eq!(sustain_bytes(3 * GIB, 500 * GIB), GIB);
        assert_eq!(sustain_bytes(GIB, 500 * GIB), 0);
        assert_eq!(sustain_bytes(4000 * GIB, 4000 * GIB), SUSTAIN_MAX);
    }

    /// Reads and writes with every queue depth, on a small file in the temp folder.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn requests_complete() {
        let dir = std::env::temp_dir().join(format!("dg-bench-{:x}", random()));
        fs::create_dir(&dir).unwrap();
        let t = match TestFile::create(&dir) {
            Ok(t) => t,
            // a temp folder without direct I/O (tmpfs)
            Err(e) if e.raw_os_error() == Some(22) => return fs::remove_dir(&dir).unwrap(),
            Err(e) => panic!("{e}"),
        };
        let stop = AtomicBool::new(false);
        t.f.set_len(8 * MIB).unwrap();
        let once = Run { block: MIB as usize, depth: 1, random: false, write: true, size: 8 * MIB, secs: f64::MAX, cap: u64::MAX, once: true, stop: &stop };
        assert_eq!(measure(&t, &once, |_, _| {}).unwrap().bytes, 8 * MIB);
        for s in &SPECS {
            for write in [false, true] {
                let r = Run { block: s.block, depth: s.depth, random: s.random, write, size: 8 * MIB, secs: 0.05, cap: u64::MAX, once: false, stop: &stop };
                let m = measure(&t, &r, |_, _| {}).unwrap();
                assert!(m.bytes > 0 && m.lat.n == m.bytes / s.block as u64, "{}", s.id);
            }
        }
        // past the end of the file: an error, not a hang
        let r = Run { block: 4096, depth: 4, random: false, write: false, size: 9 * MIB, secs: 9.0, cap: u64::MAX, once: true, stop: &stop };
        assert!(measure(&t, &r, |_, _| {}).is_err());
        drop(t);
        // it deleted itself
        fs::remove_dir(&dir).unwrap();
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn copy_test_cleans_up() {
        let dir = std::env::temp_dir().join(format!("dg-copy-{:x}", random()));
        fs::create_dir(&dir).unwrap();
        let mut written = 0;
        let v = copy_test(&dir, 0.0, &AtomicBool::new(false), &mut written, |_| {}).unwrap();
        assert!(v["large"].as_f64().unwrap() > 0.0 && v["small"].as_f64().unwrap() > 0.0, "{v}");
        assert!(written > 2 * FILE_MIN);
        fs::remove_dir(&dir).unwrap();
    }
}
