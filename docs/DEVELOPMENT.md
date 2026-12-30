# Development

## How it works

```
┌────────────────────────────┐   state.json (raw smartctl JSON)   ┌────────────────────────────┐
│ disk-guardian --service    │ ─────────────────────────────────▶ │ desktop app (Tauri)        │
│ Windows service / launchd /│                                    │ GNOME Shell extension      │
│ systemd, as admin / root   │ ◀───────────────────────────────── │ normalize.js: SMART        │
│ smartctl, hwmon, lsblk     │   requests/ (refresh, self-test)   │ analysis and health score  │
└────────────────────────────┘                                    └────────────────────────────┘
```

Reading SMART data needs administrator rights, but the app itself should not run with them.
A small collector service (the same `disk-guardian` binary started with `--service`) gathers the raw data:
- `smartctl -j -x` and temperatures on every system.
- `lsblk`, hwmon and btrfs on Linux.

It writes everything to one JSON file:

| System | State file |
|---|---|
| Windows | `%ProgramData%\DiskGuardian\state.json` |
| macOS | `/Library/Application Support/DiskGuardian/state.json` |
| Linux | `/run/diskguardian/state.json` (history in `/var/lib/diskguardian/`) |

All SMART parsing and health scoring live in `extension/lib/normalize.js`. The desktop app and the
GNOME extension both use it. On Linux, refresh and self-test requests are accepted only from members
of the `sudo` group.

## Build from source

Requirements: [Node.js](https://nodejs.org) 20+, [Rust](https://rustup.rs) and the
[Tauri prerequisites](https://tauri.app/start/prerequisites/) for your system.

```bash
cd desktop
npm install
npm run dev      # run the app in development mode
npm test         # SMART analysis tests (normalize.js against real smartctl samples)
npm run build    # installer for the current system
node scripts/check-locales.mjs   # every translation has every string
```

On Debian / Ubuntu, `desktop/scripts/build-deb.sh` installs the build dependencies, builds the `.deb`
and installs it. Other Linux formats: `npx tauri build --bundles deb,rpm,appimage`.

Command-line options of the binary:

```text
disk-guardian                      the app (tray icon, window, floating widget)
disk-guardian --minimized          start in the tray
disk-guardian --service            collector service (as admin / root)
disk-guardian --install-service    register + start the collector service (admin / root)
disk-guardian --uninstall-service  remove it
disk-guardian --once               read every disk once and print the raw JSON (admin / root)
disk-guardian --check-update       print what updates.json offers this installation
disk-guardian --download-update    download + verify that update (no install)
```

## Collector settings (Linux)

`/etc/diskguardian/collector.conf`, applied with `sudo systemctl restart disk-guardian`:

| Key | Default | Meaning |
|---|---|---|
| `smart_interval` | 300 | Seconds between full SMART scans |
| `temp_interval` | 3 | Seconds between SSD / NVMe temperature reads |
| `hdd_temp_interval` | 60 | Seconds between HDD temperature reads (sleeping disks are not woken) |
| `hdd_use_hwmon` | false | Read HDD temperature through `drivetemp` every `temp_interval` (some drives then never spin down) |
| `wake_for_first_scan` | true | Wake a sleeping disk once if it has never been read |
| `request_group` | sudo | Group allowed to request a refresh or a self-test |
| `ignore_devices` | | Block devices to hide, e.g. `sdc sdd` |

## Builds

GitHub Actions (`.github/workflows/desktop.yml`) builds every target on each push to `main`:

| Target | Runner | Output |
|---|---|---|
| Windows x64 / x86 / ARM64 | `windows-latest` (ARM64 cross-compiled) | NSIS installer, portable zip |
| macOS Apple silicon | `macos-latest` | `.dmg`, `.app.tar.gz` |
| macOS Intel | `macos-15-intel` | `.dmg`, `.app.tar.gz` |
| Linux x64 | `ubuntu-22.04` | `.deb`, `.rpm`, `.AppImage` |
| Linux ARM64 | `ubuntu-22.04-arm` | `.deb`, `.rpm`, `.AppImage` |

Linux builds use Ubuntu 22.04 so the binaries run on every distribution with glibc 2.35 or newer.
`smartctl` is bundled on Windows (the 32-bit build for x86 and ARM64, which Windows on ARM emulates) and
macOS. The Linux packages depend on `smartmontools`; the AppImage uses the system's `smartctl`.

## Releasing an update

The app reads [`updates.json`](../updates.json) from this repository. Its layout:
- `releases`: the download location and checksum files of each version.
- `platforms`: the current version per system, with a `mandatory` flag.
- `announcements`: optional in-app messages.

**Where the app looks** (`desktop/src-tauri/src/updater.rs`, `MANIFEST_URLS`), in order:
`raw.githubusercontent.com`, then jsDelivr (`cdn.`, `fastly.`, `gcore.jsdelivr.net`), then the GitHub API
(`api.github.com/repos/…/contents/updates.json`, asked for the raw file). Every request is made with the system `curl`,
first through the system proxy (Windows Internet settings, macOS `scutil --proxy`, GNOME `org.gnome.system.proxy`;
curl reads the `*_proxy` variables itself), then directly. The route that worked is used first for the next request,
including the download of the update. jsDelivr caches `updates.json`: after pushing it, purge
`https://purge.jsdelivr.net/gh/cyruspg/disk-guardian@main/updates.json`.
`DISKGUARDIAN_UPDATE_URL` replaces the list with one URL (also `file://`), for tests;
`disk-guardian --check-update` prints the result of a check.

Each GitHub release contains `SHA256SUMS.txt` and `SHA256SUMS.txt.sig`, an Ed25519 signature of that
file. The app installs only files whose hash appears in a correctly signed list.

**One-time setup:**
1. `node desktop/scripts/release.mjs keygen` creates the signing key in `~/.disk-guardian/update-signing-key.pem` and writes the public key into `src-tauri/src/updater.rs`. Keep a backup of the key: without it, installed copies cannot be updated.
2. Store the whole PEM file as the repository secret `UPDATE_SIGNING_KEY` (Settings → Secrets and variables → Actions, or `gh secret set UPDATE_SIGNING_KEY < ~/.disk-guardian/update-signing-key.pem`).

**Every release:**
1. Raise the version in `desktop/src-tauri/tauri.conf.json` **and** `desktop/src-tauri/Cargo.toml`, and the date in `extension/lib/about.js`.
2. Add `release-notes/v<version>.json` with one note per app language (`en`, `fa`, `ar`, … all 19 codes of `extension/lib/i18n.js`; the app falls back to English) and `"mandatory": false`.
3. Commit, then tag and push: `git tag v<version> && git push origin main --tags`.

The workflow builds every target. Its `release` job then:
- checks that the tag matches both version numbers,
- signs `SHA256SUMS.txt`,
- publishes the GitHub release with stable file names,
- commits the new `updates.json` to `main`.

Installed apps see the update only after that last step, so they never learn about files that aren't online yet.

To pack a release by hand instead (for example from downloaded artifacts):
`node desktop/scripts/release.mjs pack <folder> --notes-file release-notes/v<version>.json`.

## Project layout

```
desktop/                        the app and collector for Windows, macOS and Linux (Tauri 2, Rust)
  src-tauri/src/collector.rs    collector service: smartctl, temperatures, history, requests
  src-tauri/src/surface.rs      surface tests (read, write, refresh, reinitialize) and bad sector repair
  src-tauri/src/unlock.rs       locked drives: write protection, Opal (PSID), BitLocker (Windows, Linux)
  src-tauri/src/bench.rs        benchmark and sustained write test (Windows, Linux)
  src-tauri/src/smartlog.rs     long-term SMART history
  src-tauri/src/files.rs        which files lie on given sectors (NTFS on Windows, ext2/3/4 on Linux)
  src-tauri/src/linux.rs        Linux details: lsblk and partitions, hwmon, btrfs, collector.conf
  src-tauri/src/service.rs      installing / running the service (Windows service, launchd, systemd)
  src-tauri/src/updater.rs      automatic updates (updates.json, signature check, installers)
  src-tauri/src/app.rs          windows, tray, settings
  src-tauri/linux/              systemd unit, collector.conf, .deb scripts, dg-top
  ui/                           user interface (HTML / CSS / JS)
  scripts/                      build helpers, release.mjs, check-locales.mjs, build-deb.sh
  tests/                        SMART analysis tests
extension/                      GNOME Shell extension
  lib/normalize.js              SMART analysis and health score (shared with the desktop app)
  lib/i18n.js, lib/locales/     translations (19 languages, shared with the desktop app)
  lib/about.js                  name, author and dates shown in About
docs/                           README translations, images, this file
install.sh                      one-line installer / updater (Linux: deb, rpm, AppImage; macOS)
release-notes/                  optional notes per release (read by the release workflow)
updates.json                    update manifest read by the app
```

### Tests that write to a drive

Every local user can write to the collector's `requests/` folder, so it only takes surface tests that read. The tests
that write (write, write + read, refresh, reinitialize, repair, Quick Fix) must come from an administrator: the app runs
`disk-guardian --authorize <request>` through UAC / polkit, which puts the request in the admin-only `authorized/`
folder. The collector checks the owner of that file, matches the drive by its key and size, and refuses the system
drive, RAID members and read-only drives. Tests that delete all data are also refused on the drive with the boot (EFI)
partition, which is often not the one with the system.

The list of damaged files on Windows needs an administrator's console to test (it only reads):
`cargo test clusters_lead_to_the_file -- --ignored --nocapture`

### Benchmark

`bench.rs` measures through a temporary file: 1 MiB sequential (queue depth 8 and 1) and 4 KiB random (32 and 1), then
a copy of one large file and of many small ones. The system cache is bypassed, the cache of the drive is not. It uses
one thread with overlapped I/O on Windows and the kernel's AIO on Linux; macOS has no equivalent, so the tab is hidden.

- The collector works as root in folders that other users can write to. The test file therefore has a random name, must
  be new, and is deleted when it is closed, also after a crash.
- On Linux the systemd unit mounts the file systems read-only, so the collector starts the benchmark with `systemd-run`.
  The capacity and speed tests for flash drives (`flashtest.rs`) go the same way.
- Outside that sandbox nothing else stops a link that a user planted on the volume. The folders with test files are
  therefore only used through an open handle (`pin`), and files in them are opened with `O_NOFOLLOW`.
- Without the collector: `disk-guardian --bench '{"kind":"bench","roots":["D:\\"],"runs":1,"secs":1}'` prints the
  progress and the result as JSON lines. With `"watch":true`, closing its input stops it.

### SMART history

`smartlog.rs` keeps one file per disk, `smart/<serial number>.jsonl`, next to `history.json`. It gets one line a day, and
another one when an error counter changes. Lines are only added.

The app reads it with the command `smart_history`. On Linux the service also keeps a copy in `/run/diskguardian/smart`, because
the original is only readable by root. `smartHistory()` and `lifeEstimate()` in `normalize.js` turn the lines into charts and the
SSD life estimate, `ui/js/history.js` draws them, and `ui/js/report.js` draws the health report and writes the PDF.

### Secure erase (NVMe)

`erase.rs` lets an NVMe SSD erase itself. What it can ask for depends on the system:

| System | Command for the drive | How |
| --- | --- | --- |
| Linux | sanitize (block, crypto) or format | NVMe admin ioctl |
| Windows 11, Server 2022 (build 20348) and later | sanitize (block, crypto) | `IOCTL_STORAGE_REINITIALIZE_MEDIA` |
| Windows 10 1903 (build 18362) and later | format (data or crypto erase) | `IOCTL_SCSI_PASS_THROUGH` with SCSI SANITIZE, which the Windows 10 NVMe driver turns into Format NVM. The `_EX` request is blocked. |
| Windows 10 before 1903 | nothing | the same request only works in WinPE |

These commands ignore mounted volumes, so the collector only offers them for directly connected drives that the computer
does not start from. Just before the command, the drive is identified again (serial number, size, a single namespace)
through the handle that gets it. Afterwards, blocks read before the erase must not hold their old data any more.

Never try this on a drive with data you need. What works without a spare SSD:

- `cargo test nvme_drives_answer -- --ignored --nocapture` asks the real drives everything but the erase (Windows, only reads).
- Windows and Linux in QEMU with `-device nvme`. It runs a real Format NVM; sanitize must be patched into
  `hw/nvme/ctrl.c` (opcode 84h, log page 81h, and the "sanitize completed" event, which Windows 11 waits for).

Two things that only showed up there: Windows 10 answers every identify request through the *device* property with the
namespace data, so questions about the controller must use the *adapter* property. And Windows 11 does not come back when
a sanitize fails, so the status page of the drive decides after a minute.

Tried in such virtual machines (Windows 10 21H2, Windows 11 24H2, Linux), not yet on a real SSD.

### Locked drives

`unlock.rs` removes write protection set by the system, resets a self-encrypting drive with its PSID (TCG Opal and
relatives) and formats a drive with a locked BitLocker volume. ATA passwords are not supported.

- It starts like the surface tests that write: an administrator's approval, the drive that the computer starts from is
  refused, and the drive is identified again before the command and before formatting.
- The PSID goes through a private file, never the command line. It is sent once.
- NVMe drives get Security Send / Receive. SATA drives get TRUSTED SEND / RECEIVE through ATA pass-through, or SCSI
  SECURITY PROTOCOL IN / OUT when a USB adapter translates it.
- `disk-guardian --lock-check <disk number or /dev/sdX>` (as administrator) prints what the drive says. It only asks.

Write protection, BitLocker detection and formatting were tried on Linux with `scsi_debug`. The PSID reset only ran against
the simulated drive in the unit tests.

## Website

GitHub Pages serves `docs/` from `main` at <https://cyruspg.github.io/disk-guardian/>. It is plain HTML, CSS and JavaScript in English, Persian, Russian and Chinese. The translated pages are written by a script and committed, so Pages has nothing to build.

| Path | What it is |
|---|---|
| `docs/index.html`, `docs/assets/` | The home page in English, edited by hand. Version, file sizes and stars are refreshed from the GitHub API |
| `docs/assets/js/motion.js` | The animations. With "reduce motion" set, or without this file, the page is complete and still |
| `docs/assets/js/vendor/` | [GSAP](https://gsap.com) 3.15.0, unmodified apart from the source map lines, under its [standard "no charge" license](https://gsap.com/standard-license) |
| `docs/assets/js/support.js` | Donation links and wallet addresses. Empty ones are not shown |
| `docs/fa/`, `docs/ru/`, `docs/zh/` | The home page in the other languages. Written by `build-site.mjs`, do not edit |
| `docs/manual/`, `docs/manual/{fa,ru,zh}/` | The illustrated manual: one page per language, with the same section ids. Written by `build-site.mjs`, do not edit. Styles and script: `assets/css/manual.css`, `assets/js/manual.js` |
| `desktop/scripts/site/` | The texts: `home.txt` (home page), `words.txt` (scripts of the home page), `manual/*.txt` |
| `docs/demo/` | Live demo: the real interface of the app, with sample drives from `mock.js` |

After changing `docs/index.html` or a file in `desktop/scripts/site/`, run `node desktop/scripts/build-site.mjs`. It stops when a text of `home.txt` is no longer in the page or when the manuals have different sections, and lists what is left in English. The format of the files is described at the top of the script.

With a new release, also update the version and file sizes written in `docs/index.html` (shown when the GitHub API does not answer).
The history chart and the surface test on the page are drawn over `smart-*.webp` and `surface-*.webp`. After replacing one of these pictures, update the positions in `motion.js` (Persian has its own) (`history()`, `surface()`) and the `.plot` rule in `site.css`.
After changing the interface, run `node desktop/scripts/build-demo.mjs` to update `docs/demo/ui/`, then `node desktop/scripts/site-shots.mjs` to take the pictures of the home page and the manual again (about four minutes; add names or `--lang=fa,ru` to take only some), then `build-site.mjs`, which reads their sizes. Names of buttons in the manual are the ones in `desktop/ui/lib/locales/`. For the English home page, `width` and `height` are in `docs/index.html`. `windows-*.webp` is an illustration, made from the icons that `explorer.rs` and `tray_icon.rs` draw; the script does not make it.
