//! Which files lie on given places of a disk: after a repair, the files that may have
//! lost data. Read only. Knows NTFS on Windows (asks the file system) and ext2/3/4 on
//! Linux (debugfs); places in other file systems are reported as unknown.

use std::collections::{BTreeMap, HashSet};

/// Size of the places asked for (bytes), as in surface.rs.
const PLACE: u64 = 4096;
/// Places looked up at most: every look-up goes through the whole file table.
const MAX_PLACES: usize = 4096;

#[derive(Default)]
pub struct Owners {
    /// path → the places of it that were asked for
    pub files: BTreeMap<String, HashSet<u64>>,
    /// some places are in a file system that cannot be asked
    pub unknown: bool,
}

/// (allocation unit of the volume, place) for each place inside a volume that starts at
/// `start` and is `len` bytes long. A place can touch several units, or a part of one.
fn units(places: &[u64], start: u64, len: u64, unit: u64) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    for &p in places {
        let (from, to) = (p.max(start), (p + PLACE).min(start.saturating_add(len)));
        if from < to && unit > 0 {
            out.extend(((from - start) / unit..=(to - 1 - start) / unit).map(|u| (u, p)));
        }
    }
    out
}

/// The files at `places` (byte offsets) of the disk `dev` (Windows disk number `disk`).
pub fn at(dev: &str, disk: Option<u32>, places: &[u64]) -> Owners {
    let mut out = Owners { unknown: places.len() > MAX_PLACES, ..Owners::default() };
    let places = &places[..places.len().min(MAX_PLACES)];
    #[cfg(windows)]
    {
        let _ = dev;
        match disk {
            Some(n) => windows_files(n, places, &mut out),
            None => out.unknown = true,
        }
    }
    #[cfg(target_os = "linux")]
    {
        let _ = disk;
        linux_files(dev, places, &mut out);
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (dev, disk, places);
        out.unknown = true;
    }
    out
}

fn add(out: &mut Owners, path: String, unit: u64, of: &[(u64, u64)]) {
    out.files.entry(path).or_default().extend(of.iter().filter(|u| u.0 == unit).map(|u| u.1));
}

// ------------------------------------------------------------------ Windows

#[cfg(windows)]
fn windows_files(disk: u32, places: &[u64], out: &mut Owners) {
    for v in crate::windisk::disk_volumes(disk) {
        let inside = units(places, v.start, v.len, v.cluster.unwrap_or(PLACE));
        if inside.is_empty() {
            continue;
        }
        if v.cluster.is_none() {
            out.unknown = true;
            continue;
        }
        let mut clusters: Vec<u64> = inside.iter().map(|u| u.0).collect();
        clusters.sort_unstable();
        clusters.dedup();
        clusters.retain(|&c| v.in_use(c));
        for part in clusters.chunks(256) {
            match v.streams(part) {
                Some(list) => for (cluster, name) in list {
                    add(out, format!("{}{}", v.name, plain_name(&name)), cluster, &inside);
                },
                None => out.unknown = true,
            }
        }
    }
}

/// "\dir\file.txt::$DATA" → "\dir\file.txt"; a named stream keeps its name.
#[cfg(any(windows, test))]
fn plain_name(s: &str) -> &str {
    let dir = s.rfind('\\').map_or(0, |i| i + 1);
    match s[dir..].rfind(":$") {
        Some(i) => s[..dir + i].trim_end_matches(':'),
        None => s,
    }
}

/// The entries of a LOOKUP_STREAM_FROM_CLUSTER_OUTPUT: (cluster, name).
#[cfg(any(windows, test))]
pub(crate) fn parse_streams(b: &[u8]) -> Vec<(u64, String)> {
    let u32_at = |o: usize| b.get(o..o + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()) as usize);
    let mut out = Vec::new();
    let mut at = u32_at(0).unwrap_or(0);
    // entry: OffsetToNext @0, Flags @4, Reserved @8, Cluster @16, FileName @24
    while at != 0 {
        let (Some(next), Some(c)) = (u32_at(at), b.get(at + 16..at + 24)) else { break };
        let name: Vec<u16> = b[at + 24..].chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]])).take_while(|&w| w != 0).collect();
        out.push((u64::from_le_bytes(c.try_into().unwrap()), String::from_utf16_lossy(&name)));
        at = if next == 0 { 0 } else { at + next };
    }
    out
}

// ------------------------------------------------------------------ Linux

/// Block size of the ext2/3/4 file system whose first 2 KiB are `head`.
#[cfg(any(target_os = "linux", test))]
fn ext_block(head: &[u8]) -> Option<u64> {
    if head.get(1080..1082)? != [0x53, 0xEF] {
        return None;
    }
    let log = u32::from_le_bytes(head.get(1048..1052)?.try_into().ok()?);
    (log <= 6).then(|| 1024 << log)
}

/// The lines "number<tab>text" that debugfs prints.
#[cfg(any(target_os = "linux", test))]
fn pairs(text: &str) -> Vec<(u64, &str)> {
    text.lines().filter_map(|l| l.split_once('\t')).filter_map(|(a, b)| Some((a.trim().parse().ok()?, b))).collect()
}

#[cfg(target_os = "linux")]
fn linux_files(dev: &str, places: &[u64], out: &mut Owners) {
    use std::io::{Read, Seek, SeekFrom};
    let name = dev.trim_start_matches("/dev/");
    let number = |p: std::path::PathBuf| std::fs::read_to_string(p).ok()?.trim().parse::<u64>().ok();
    let sys = std::path::Path::new("/sys/class/block").join(name);
    let mut volumes: Vec<(String, u64, u64)> = std::fs::read_dir(&sys).into_iter().flatten().flatten()
        .filter(|e| e.path().join("partition").exists())
        .filter_map(|e| Some((format!("/dev/{}", e.file_name().to_string_lossy()), number(e.path().join("start"))? * 512, number(e.path().join("size"))? * 512)))
        .collect();
    if volumes.is_empty() {
        volumes.push((dev.to_string(), 0, u64::MAX)); // a file system without partitions
    }
    for (path, start, len) in volumes {
        if units(places, start, len, PLACE).is_empty() {
            continue;
        }
        let mut head = vec![0u8; 2048];
        let read = std::fs::File::open(&path).and_then(|mut f| {
            f.seek(SeekFrom::Start(0))?;
            f.read_exact(&mut head)
        });
        let Some(block) = read.ok().and_then(|()| ext_block(&head)) else {
            out.unknown = true;
            continue;
        };
        let inside = units(places, start, len, block);
        let ask = |what: &str, list: &[u64]| {
            let mut c = std::process::Command::new("debugfs");
            let list: Vec<String> = list.iter().map(u64::to_string).collect();
            c.args(["-R", &format!("{what} {}", list.join(" ")), &path]);
            crate::collector::run_capture(c, std::time::Duration::from_secs(300))
        };
        let mut blocks: Vec<u64> = inside.iter().map(|u| u.0).collect();
        blocks.sort_unstable();
        blocks.dedup();
        let (code, text) = ask("icheck", &blocks);
        if code != 0 || !text.starts_with("Block") {
            out.unknown = true; // no e2fsprogs, or its own tables are unreadable
            continue;
        }
        let owned: Vec<(u64, u64)> = pairs(&text).into_iter().filter_map(|(b, i)| Some((b, i.trim().parse().ok()?))).collect();
        let mut inodes: Vec<u64> = owned.iter().map(|o| o.1).collect();
        inodes.sort_unstable();
        inodes.dedup();
        if inodes.is_empty() {
            continue; // free space
        }
        let (_, names) = ask("ncheck", &inodes);
        let names = pairs(&names);
        for (b, inode) in owned {
            let mut known = false;
            for (_, n) in names.iter().filter(|n| n.0 == inode) {
                known = true;
                add(out, format!("{path}: {n}"), b, &inside);
            }
            if !known {
                add(out, format!("{path}: inode {inode}"), b, &inside); // the journal, a deleted file
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_become_units_of_the_volume() {
        const MB: u64 = 1 << 20;
        // 4 KiB clusters, volume at 1 MiB
        assert_eq!(units(&[0, MB - 4096, MB, MB + 8192, 3 * MB], MB, 2 * MB, 4096), vec![(0, MB), (2, MB + 8192)]);
        // small clusters: all of them; large ones: the one around it
        assert_eq!(units(&[MB + 4096], MB, MB, 1024), vec![(4, MB + 4096), (5, MB + 4096), (6, MB + 4096), (7, MB + 4096)]);
        assert_eq!(units(&[MB + 69632], MB, MB, 65536), vec![(1, MB + 69632)]);
        // a volume that does not start at a multiple of 4 KiB (old partitions at sector 63)
        assert_eq!(units(&[28672], 63 * 512, MB, 4096), vec![(0, 28672)]);
        assert_eq!(units(&[32768], 63 * 512, MB, 4096), vec![(0, 32768), (1, 32768)]);
        // no end known
        assert_eq!(units(&[8192], 0, u64::MAX, 4096), vec![(2, 8192)]);
    }

    #[test]
    fn stream_names() {
        assert_eq!(plain_name(r"\a\b.txt::$DATA"), r"\a\b.txt");
        assert_eq!(plain_name(r"\a\b.txt:Zone.Identifier:$DATA"), r"\a\b.txt:Zone.Identifier");
        assert_eq!(plain_name(r"\$MFT::$DATA"), r"\$MFT");
        assert_eq!(plain_name(r"\dir:$I30:$INDEX_ALLOCATION"), r"\dir:$I30");
        assert_eq!(plain_name(r"\plain"), r"\plain");
    }

    #[test]
    fn stream_entries() {
        let entry = |next: u32, cluster: u64, name: &str| {
            let mut e = [next.to_le_bytes(), 0x0100_0000u32.to_le_bytes()].concat();
            e.extend(0u64.to_le_bytes());
            e.extend(cluster.to_le_bytes());
            e.extend(name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
            e.resize(e.len().next_multiple_of(8), 0);
            e
        };
        let first = entry(0, 5, r"\a::$DATA");
        let len = first.len() as u32;
        let mut b = [16u32, 2, 0, 0].map(u32::to_le_bytes).concat();
        b.extend(entry(len, 5, r"\a::$DATA"));
        b.extend(entry(0, 9, r"\b::$DATA"));
        assert_eq!(parse_streams(&b), vec![(5, r"\a::$DATA".to_string()), (9, r"\b::$DATA".to_string())]);
        assert!(parse_streams(&[0; 16]).is_empty() && parse_streams(&[]).is_empty());
        assert!(parse_streams(&[200, 0, 0, 0, 1, 0, 0, 0]).is_empty(), "an offset outside the buffer");
    }

    #[test]
    fn ext_superblock_and_debugfs_lines() {
        let mut head = vec![0u8; 2048];
        assert_eq!(ext_block(&head), None);
        head[1080..1082].copy_from_slice(&[0x53, 0xEF]);
        head[1048] = 2;
        assert_eq!(ext_block(&head), Some(4096));
        assert_eq!(ext_block(&head[..1000]), None);
        assert_eq!(pairs("Block\tInode number\n582\t12\n583\t<block not found>\n"), vec![(582, "12"), (583, "<block not found>")]);
        assert_eq!(pairs("Inode\tPathname\n12\t/a b/c\n"), vec![(12, "/a b/c")]);
    }
}
