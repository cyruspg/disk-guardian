<div align="center">

<img src="docs/images/logo.png" width="112" alt="Disk Guardian logo">

# Disk Guardian

**Know your disks before they fail.**<br>
SMART health, live temperature, real-time performance and early warnings for every drive, on Windows, macOS and Linux.

[![Release](https://img.shields.io/github/v/release/cyruspg/disk-guardian?style=flat-square&label=release&color=2f6feb)](https://github.com/cyruspg/disk-guardian/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/cyruspg/disk-guardian/total?style=flat-square&label=downloads&color=2f6feb)](https://github.com/cyruspg/disk-guardian/releases)
[![Build](https://img.shields.io/github/actions/workflow/status/cyruspg/disk-guardian/desktop.yml?style=flat-square&label=build)](https://github.com/cyruspg/disk-guardian/actions/workflows/desktop.yml)
[![License](https://img.shields.io/github/license/cyruspg/disk-guardian?style=flat-square&color=0cf)](LICENSE)
[![Platforms](https://img.shields.io/badge/platforms-Windows%20·%20macOS%20·%20Linux-555?style=flat-square)](#download)

[Download](#download) · [Features](#features) · [How it works](#how-it-works) · [FAQ](#faq) · [Changelog](#changelog) · [Support the project](#support) · [Development](docs/DEVELOPMENT.md)

**[Website](https://cyruspg.github.io/disk-guardian/)** · **[Illustrated manual](https://cyruspg.github.io/disk-guardian/manual/)** · **[Live demo in the browser](https://cyruspg.github.io/disk-guardian/demo/?lang=en)**

<sub>English · [简体中文](docs/readme/README_zh.md) · [Русский](docs/readme/README_ru.md) · [فارسی](docs/readme/README_fa.md)</sub>

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/img/dash-dark.webp"><img src="docs/assets/img/dash-light.webp" width="100%" alt="The dashboard: five drives with their health scores, temperatures, hours of use and data written per day."></picture>

</div>

---

## Overview

Disks rarely fail without a hint. Reallocated sectors, rising error counters, worn-out flash or a drive that
keeps running hot usually show up in the drive's own SMART data weeks before something breaks.
**Disk Guardian** reads that data for every disk in your computer and turns it into a single health score
with a plain-language explanation. It watches the temperature and the disk activity live and tells you, by
notification, sound or e-mail, when something changes.

It is free and open source (GPL-3.0), and runs on Windows 10/11 (x64, ARM64, x86), macOS 10.15+ and practically every Linux distribution.

## Highlights

<table>
<tr>
<td width="33%" valign="top">

**Health at a glance**<br>
A 0–100 score and a good / warning / critical status for each disk, with every issue explained in plain words.

</td>
<td width="33%" valign="top">

**Live temperature**<br>
Updated every few seconds, with a 24-hour chart. Sleeping hard disks are never woken up just to be measured.

</td>
<td width="33%" valign="top">

**Early warnings, your way**<br>
Pick a notification, a sound or an e-mail for each event: a failing disk, low health, high temperature, new errors, low free space and more.

</td>
</tr>
<tr>
<td valign="top">

**The full picture**<br>
Complete SMART attribute table, NVMe health log, SAS counters, power-on hours and live read / write speed with charts.

</td>
<td valign="top">

**Where you already look**<br>
Temperature of one or every disk in the tray or menu bar, a floating widget for one or several disks, the Windows taskbar and a GNOME panel extension.

</td>
<td valign="top">

**Private and lightweight**<br>
Only reads your disks unless you start a test that writes, no accounts, no ads and no telemetry. The app itself needs no admin rights.

</td>
</tr>
</table>

## Screenshots

<table>
<tr>
<td width="50%" valign="top">

**Benchmark**<br>
<picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/img/bench-dark.webp"><img src="docs/assets/img/bench-light.webp" width="100%" alt="Benchmark of an NVMe SSD: 7,403 MB/s sequential read and 6,851 MB/s sequential write, with a dial and result bars."></picture>

</td>
<td width="50%" valign="top">

**Surface test**<br>
<picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/img/surface-dark.webp"><img src="docs/assets/img/surface-light.webp" width="100%" alt="A surface test at 68 percent: a grid of blocks, most of them fast, some slow and three unreadable."></picture>

</td>
</tr>
<tr>
<td width="50%" valign="top">

**SMART history**<br>
<picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/img/smart-dark.webp"><img src="docs/assets/img/smart-light.webp" width="100%" alt="A chart of one year: the health score of a failing hard disk falls from 100 to 30 in steps."></picture>

</td>
<td width="50%" valign="top">

**Alerts**<br>
<picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/img/alerts-dark.webp"><img src="docs/assets/img/alerts-light.webp" width="100%" alt="Alert settings: a table of events with check boxes for notification, sound and e-mail."></picture>

</td>
</tr>
</table>

Every screen and test is explained with pictures in the [manual](https://cyruspg.github.io/disk-guardian/manual/).

## Download

<table>
<thead>
<tr><th>System</th><th>Download</th><th></th></tr>
</thead>
<tbody>
<tr><td rowspan="2">Windows<br><sub>10 / 11</sub></td><td><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Windows-Setup-x64.exe"><img src="https://img.shields.io/badge/Setup-x64-0550ae" alt="Setup x64"></a><br><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Windows-Setup-arm64.exe"><img src="https://img.shields.io/badge/Setup-ARM64-0969da" alt="Setup ARM64"></a><br><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Windows-Setup-x86.exe"><img src="https://img.shields.io/badge/Setup-x86-218bff" alt="Setup x86"></a></td><td>Installer</td></tr>
<tr><td><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Windows-Portable-x64.zip"><img src="https://img.shields.io/badge/Portable-x64-0e7490" alt="Portable x64"></a><br><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Windows-Portable-arm64.zip"><img src="https://img.shields.io/badge/Portable-ARM64-0891b2" alt="Portable ARM64"></a><br><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Windows-Portable-x86.zip"><img src="https://img.shields.io/badge/Portable-x86-06b6d4" alt="Portable x86"></a></td><td>No install, runs from any folder</td></tr>
<tr><td>macOS<br><sub>10.15+</sub></td><td><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-macOS-aarch64.dmg"><img src="https://img.shields.io/badge/DMG-Apple%20silicon-24292f?logo=apple&logoColor=white" alt="DMG Apple silicon"></a><br><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-macOS-x64.dmg"><img src="https://img.shields.io/badge/DMG-Intel-57606a?logo=apple&logoColor=white" alt="DMG Intel"></a></td><td>Apple silicon (M1 and newer) or Intel</td></tr>
<tr><td rowspan="3">Linux</td><td><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Linux-amd64.deb"><img src="https://img.shields.io/badge/DEB-amd64-a80030?logo=debian&logoColor=white" alt="DEB amd64"></a><br><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Linux-arm64.deb"><img src="https://img.shields.io/badge/DEB-ARM64-c4234d?logo=debian&logoColor=white" alt="DEB ARM64"></a></td><td>Debian · Ubuntu · Mint</td></tr>
<tr><td><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Linux-x86_64.rpm"><img src="https://img.shields.io/badge/RPM-x86__64-294172?logo=fedora&logoColor=white" alt="RPM x86_64"></a><br><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Linux-aarch64.rpm"><img src="https://img.shields.io/badge/RPM-ARM64-3c6eb4?logo=fedora&logoColor=white" alt="RPM ARM64"></a></td><td>Fedora · openSUSE</td></tr>
<tr><td><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Linux-x86_64.AppImage"><img src="https://img.shields.io/badge/AppImage-x86__64-e36209?logo=linux&logoColor=white" alt="AppImage x86_64"></a><br><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Linux-aarch64.AppImage"><img src="https://img.shields.io/badge/AppImage-ARM64-f0883e?logo=linux&logoColor=white" alt="AppImage ARM64"></a></td><td>Any distribution (Arch, Manjaro, …), portable</td></tr>
</tbody>
</table>

**Which one should I pick?**

- **Installer** for everyday use: it sets up the background service and keeps itself up to date.
- **Portable** runs from any folder or USB stick without installing. It does not update itself.
- **ARM64** is for Windows on ARM (Snapdragon laptops, Surface Pro X) and ARM Linux; **x86** only for old 32-bit Windows.
- The **.deb** and **.rpm** packages include the background service and the GNOME panel extension. The **AppImage** runs on any distribution; install `smartmontools` with your package manager first.

All files, checksums and release notes are on the [releases page](https://github.com/cyruspg/disk-guardian/releases).

**Linux and macOS: install or update with one command**

```bash
curl -fsSL https://raw.githubusercontent.com/cyruspg/disk-guardian/main/install.sh | bash
```

The script downloads the latest release for your system, verifies it against the release's `SHA256SUMS.txt`
and installs it. Run it again any time to update.

> [!NOTE]
> The builds are not code-signed yet, so Windows SmartScreen or macOS Gatekeeper may ask for confirmation
> on first start. On macOS, right-click the app and choose **Open**.

> [!TIP]
> On GNOME, log out and back in once after installing to see disk temperatures in the top panel.

## Features

| Area | What you get |
|---|---|
| **Monitoring** | Health score · SMART attributes · NVMe health log · SAS counters · bad and pending sectors · CRC errors · SSD wear · data written / read |
| **Temperature** | Live readings · 24-hour chart with min / max · warning and critical limits reported by each disk, or set per drive type · °C or °F |
| **Performance** | Real-time read and write speed · disk activity % · activity and transfer-rate charts · total and average data read / written · current, average and maximum transfer rate |
| **Alerts** | Notification, sound and / or e-mail per event: failure expected · health below a limit · warning or critical temperature · new disk errors · low free space · self-test finished · disk connected or disconnected · repeat while it lasts |
| **E-mail** | Any SMTP server (STARTTLS, SSL or none) · several recipients, CC and BCC · test e-mail · daily status e-mail · the password stays encrypted on your computer |
| **Usage** | Total power-on time · today's usage · 14-day daily history |
| **SMART history** | Charts of health, SSD life, temperature, data written, hours of use and errors over months and years · list of what changed |
| **SSD life** | How much can still be written and about how long the SSD lasts at your pace |
| **Health report** | Save the health of a disk as a PDF or picture, for example for a sale or a warranty claim |
| **Surface tests** | Read, write, write + read, refresh, reinitialize, disk repair and Quick Fix of bad sectors · live block view with speed · list of the files on bad sectors · several drives at once (Windows and Linux) |
| **Benchmark** | Live dial and chart · sequential and random read / write · real copy of large and small files · what the numbers mean · sustained write (size of the SSD cache) · comparison with earlier results · save as picture (Windows and Linux) |
| **RAID** | Every disk behind a hardware controller: HP / HPE, LSI / Broadcom, Dell PERC and others (on Windows some need the maker’s tool) · Linux md arrays and ZFS pools with their state |
| **Secure erase** | NVMe SSDs erase themselves: sanitize or format, checked afterwards (Windows 10 1903 or later, Windows 11, Linux; experimental) |
| **Locked drives** | Remove a write protection set by the system · reset a self-encrypting drive (Opal) with the PSID on its label · delete and format a drive locked with BitLocker (Windows and Linux; experimental) · a clear message when a drive is locked with a password |
| **Self-tests** | Short and extended SMART tests with progress and result history |
| **Desktop** | Tray / menu-bar temperature of the hottest, the default or every disk · always-on-top floating widget with one or several disks · start at login · custom disk names |
| **Windows** | Temperatures inside the taskbar · health badges and disk-type pictures on drives in File Explorer |
| **Linux** | GNOME Shell panel extension · partition map (filesystem, LUKS, mount point, usage) · btrfs device errors and scrub status · `dg-top` live I/O per process |
| **Everywhere** | 19 languages with right-to-left support · light and dark themes · signed automatic updates |

### Supported drives

| Drive | Health | Temperature |
|---|:---:|:---:|
| SATA hard disk (HDD) | ✓ | ✓ |
| SATA SSD | ✓ | ✓ |
| NVMe SSD | ✓ | ✓ |
| SAS / SCSI | ✓ | ✓ |
| USB disk (via USB–SATA / NVMe bridge) | ✓¹ | ✓¹ |
| USB flash drive / SD card | tests² | — |

<sub>¹ When the USB adapter passes SMART data through; most do. ² Flash drives and memory cards have no SMART data. Disk Guardian checks them with its own tests: fake capacity, write and read-back, speed and SD speed class, read errors and slow areas (Windows and Linux).</sub>

## How it works

```mermaid
flowchart LR
    D[("Disks")] -->|smartctl · hwmon| S["Background service<br/><code>disk-guardian --service</code><br/>runs as admin / root"]
    S -->|state.json| A["Disk Guardian app<br/>tray · widget · window"]
    S -->|state.json| G["GNOME panel extension"]
    A -.->|refresh · self-test requests| S
```

Reading SMART data requires administrator rights, but a desktop app shouldn't run with them. So the work is split:

- **A small background service** (Windows service, launchd daemon or systemd unit) reads the disks on a
  schedule and writes the raw data to a local file. It never wakes a sleeping hard disk.
- **The app** runs as your normal user, analyses that data and shows it. The same analysis code is shared
  with the GNOME extension, so both always agree.
- **Requests** such as "refresh now" or "start a self-test" go back to the service through a small queue
  that only local users can write to (on Linux, only members of the `sudo` group).

## Privacy and safety

- **Read-only until you decide otherwise.** Monitoring only reads information from your disks. Something is written only
  when you start a test, repair or erase that says so: the benchmark (a temporary file), the flash drive tests, the surface tests that write, secure
  erase and removing a lock. The last three need administrator approval every time.
- **No telemetry.** There are no accounts, analytics or ads. The only network request is the update check,
  which downloads [`updates.json`](updates.json) from this repository. You can turn it off in **Settings → Updates**.
- **Verified updates.** Every release ships a `SHA256SUMS.txt` signed with the project's Ed25519 key. The app
  installs an update only if the signature and the file's hash both match.

## Command line (Linux)

```bash
sudo dg-top                           # live I/O per disk and per process, htop-style
journalctl -u disk-guardian -f        # follow the service log
sudo disk-guardian --once             # read every disk once and print the raw JSON
sudo systemctl restart disk-guardian  # apply changes to /etc/diskguardian/collector.conf
```

All service settings are described in [Development → Collector settings](docs/DEVELOPMENT.md#collector-settings-linux).

## FAQ

<details>
<summary><b>How reliable is the health score?</b></summary>

It reflects what the drive reports about itself: reallocated and pending sectors, media and CRC errors,
failed self-tests and, for SSDs, remaining life. That catches most slow failures early. Sudden failures,
such as a dead controller, can still happen without warning, so keep backups of important data.
</details>

<details>
<summary><b>Will it keep my hard disks from sleeping?</b></summary>

No. Sleeping hard disks are skipped and read again once they wake up on their own. The one exception is a disk
that has never been read at all: it is woken once so it doesn't stay empty (`wake_for_first_scan`, can be turned off).
SSD and NVMe temperatures come from cheap kernel sensors and cause no disk activity.
</details>

<details>
<summary><b>Why does a disk show "unknown"?</b></summary>

The drive doesn't provide SMART data. This is typical for virtual machine disks and some USB adapters.
Disks behind a hardware RAID controller are shown on their own (see *RAID* in [Features](#features)); on Windows that needs
the controller's tool: HPE ssacli, or Broadcom StorCLI / Dell PERCCLI.
</details>

<details>
<summary><b>How do updates work?</b></summary>

The app checks for a new version at start and every few hours. When one is available, it shows a banner, and
**Download and install** updates it in place after a single administrator prompt. You can turn automatic checks off in
**Settings → Updates**. On Linux and macOS you can also run the install command above again.
</details>

<details>
<summary><b>The update check fails ("Connection was reset")</b></summary>

The app downloads [`updates.json`](updates.json) from GitHub. If that fails, it tries mirrors: jsDelivr
(`cdn`, `fastly` and `gcore`) and the GitHub API. From version 1.5.4 it also goes through the proxy set in the
system (Windows Internet settings, macOS network settings, GNOME proxy settings), the same one the browser uses.
That is how a VPN that works as a system proxy reaches the update server.

If every source fails, the network blocks all of them, or the VPN works only inside the browser. Turn on the system
proxy or the TUN mode of the VPN, or download the new version from the
[releases page](https://github.com/cyruspg/disk-guardian/releases/latest) and install it over the old one.
Settings and history are kept.

Versions 1.5.3 and older do not use the system proxy. If their check fails, install the newer version by hand once.
</details>

<details>
<summary><b>How do I uninstall it?</b></summary>

- **Windows:** Settings → Apps → Disk Guardian → Uninstall.
- **macOS:** `sudo "/Applications/Disk Guardian.app/Contents/MacOS/disk-guardian" --uninstall-service`, then move the app to the Trash.
- **Linux:** `sudo apt remove disk-guardian`, or `sudo apt purge disk-guardian` to also remove history and settings.
</details>

<details>
<summary><b>What isn't supported yet?</b></summary>

Windows Storage Spaces and Linux LVM RAID (their disks are shown, the array is not), and 32-bit ARM Linux.
The GNOME panel extension needs GNOME 45 or newer; other desktops use the tray icon and the floating widget.
</details>

## Changelog

### 1.10.0

- **SMART history charts** in the *SMART* tab: health score, SSD life, temperature, data written, hours of use and errors, for
  30 days, a year or all the time recorded. *What changed* lists every new error with its date. Recording began with version 1.9,
  and the charts appear when there are two days to compare.
- **SSD life estimate:** how much can still be written and about how long the SSD lasts at your pace. It is about wear only: a
  drive can also fail for other reasons, so keep a backup.
- **Health report:** the button *Health report* saves the health of a disk as a PDF or a picture in the Downloads folder. The serial
  number is only in it when you ask for it.
- **Drives locked with a password** are recognised. The app says what the lock means and what helps, and no longer starts tests
  that can only fail. It cannot remove the password.
- **Fixed:** the number of the SSD life could stand outside its ring.

<details>
<summary><b>Earlier versions</b></summary>

### 1.9.0

- **Simpler drive pages:** the tools have one illustrated toolbar at the top (*Health test*, *Surface test*, *Benchmark*, *Erase*,
  *Remove lock*). A drive only shows the tools that work with it. The pages also fit small windows better.
- **Benchmark** for every drive with a volume (Windows and Linux).
  - A dial and a chart show the speed live while the test runs.
  - Four sequential and random tests, read and write: speed, requests per second and waiting time.
  - A real copy of one large file and of many small ones.
  - What the numbers mean in plain words, and what holds the drive back: a slow port, heat or a full drive.
  - *Sustained write* finds the size of the SSD's fast cache and the speed that is left when it is full.
  - Earlier results are kept and compared. A result can be saved as a picture.
  - It works in a temporary file that is deleted afterwards. Your files are not changed.
- **Remove a lock and format** (Windows and Linux, experimental), under *Remove lock*.
  - Write protection set by the system is removed and the data stays, or the drive is formatted.
  - A self-encrypting drive (Opal) goes back to its factory state with the PSID printed on its label. All data is lost.
  - A drive locked with BitLocker can be deleted and formatted when its password and recovery key are gone.
  - It never gets at the data of a locked drive. It needs administrator approval, and typing DELETE when data is lost.
- **SMART history** is recorded from this version on: once a day, and whenever an error counter changes. Charts follow in a later version.
- **Fixed** on Linux: the capacity and speed tests failed on flash drives that were already mounted when the service started.
- **Fixed** on Windows: a drive that does not answer no longer holds up the list of all other drives.
- **Fixed:** the temperature readings of the other drives no longer wait for a drive that answers slowly.
- **Fixed:** the *Start* button of some tests had the wrong word in many languages.

### 1.8.0

- **Secure erase** for NVMe SSDs, on the *Self-tests* tab of the drive (Windows 11, Windows 10 version 1903 or later, Linux). The SSD
  erases its own memory: usually much faster than overwriting it, and with less wear.
  - Windows 11 and Linux: sanitize (all memory blocks or the encryption key, including the spare areas), if the SSD offers it.
  - Windows 10 (and Linux): the older format command, which may not include the spare areas.
  - Blocks read before the erase are compared afterwards, so a drive that only claims success is noticed.
  - Never offered for the drives that the computer starts from. Needs administrator approval and typing DELETE.
  - A drive password (BIOS, Opal) is not removed.
  - **Experimental:** tested in virtual machines (Windows 10, Windows 11, Linux), not yet on a real SSD.
- **Fixed:** when the system and the boot (EFI) partition are on different drives, the tests that delete all data (write,
  write + read, reinitialize) could be started on the drive with the boot partition. It is now protected.
- **Fixed** on Windows 10: wrong NVMe details in the Information tab on some computers.

### 1.7.0

- **Surface test** for hard disks, SSDs and USB drives (Windows and Linux), in its own window with seven tests:
  - *Read test*: checks that every sector can be read and measures the speed of every block.
  - *Write* and *Write + read*: overwrite the drive with a pattern, the second one also reads it back and compares.
  - *Read + write + read*: refreshes weak areas and old data and keeps your files. The optional extensive refresh writes
    every block twice; a power failure during it destroys data.
  - *Reinitialize the disk surface*: overwrites everything 1 to 10 times and leaves an empty drive.
  - *Disk repair* and *Quick Fix*: read bad sectors again to save their data, then rewrite them so the drive replaces
    them. Sectors that stay unreadable are overwritten with zeros. Quick Fix repairs only the known bad sectors, their
    surroundings and the partition table area, in seconds to minutes instead of hours.
- After a repair, the files on the bad sectors are listed as damaged or saved (NTFS on Windows, ext2/3/4 on Linux). Every
  user of the computer can see this list.
- Live view of the surface, block by block: fast, slow, unreadable, repaired. With position and first sector of each bad area.
- Options: part of the drive, order of the blocks (forward, backward, random, from both ends), test pattern, overwrite
  cycles, stop after a number of bad areas. Several drives can be tested at once.
- Faster reading of SSDs: two requests at a time instead of one.
- Safety: tests that write need administrator approval, tests that delete all data also ask to type DELETE. The system
  drive, RAID members and write-protected drives can only be read. Back up important files before any test that writes.
- Repaired sectors lower the health score a little until the next clean read test.

### 1.6.2

- No more false "disconnected" notification for a disk when the app restarts after an update.

### 1.6.1

- **RAID**: arrays and the disks in them are recognized, and every disk gets its own health like any other disk.
  - *Linux*, full SMART through the controller: HP / HPE Smart Array (e.g. P440ar), LSI / Broadcom MegaRAID and
    Dell PERC, 3ware, Areca, Adaptec, and disks other controllers keep hidden (smartpqi, mpt3sas).
  - *Windows*, through the controller's own tool when it is installed: HPE ssacli, Broadcom StorCLI / Dell PERCCLI
    (status, the controller's SMART alert, temperature, media errors, SSD wear). Areca and Adaptec through smartctl.
    Without the tool, the array's page says which one to install.
  - *Software RAID* on Linux: md (mdadm) arrays and ZFS pools, with their level, state and the state of each disk.
  - The array's page lists its disks with their health. A failing disk makes a RAID 0 critical (no copy is kept);
    a redundant array (RAID 1, 5, 6, 10, mirror, raidz) is degraded.
- Redesigned flash drive test cards and confirmation dialog.

### 1.6.0

- **Flash drives and memory cards**: new tests for drives that have no SMART.
  - *Quick check* (seconds): writes test blocks across the drive and reads them back, which finds fake capacity
    even on an empty drive. What was there is saved first and put back.
  - *Repair*: a fake drive is limited to its real size (one new volume), so it stops losing data.
  - *Capacity test*: fills the free space, reads it back and finds fake capacity and flash that loses data.
    Your files are not changed. It also shows the drive's fast cache and its write speed after the cache.
  - *Speed test*: sequential and random 4 KB read and write, and the SD speed classes a card meets
    (Class 10, U1/U3, V30, A1/A2), judged by the speed after the cache.
- The read test draws a speed map of the whole drive and counts slow areas.
- Warnings for a write-protected drive, a USB id that does not match the brand or is unregistered, and a drive that is
  getting slower than in earlier tests.
- Each drive keeps its test history, how much was written to it on this computer and how often it was plugged in.
- SD cards in built-in card readers are recognized as memory cards. Drives without SMART no longer show a SMART tab.
- Fixed: the disk errors of one flash drive could be shown on another that later got the same disk number.

### 1.5.4

- **Updates on more networks**: the app checks for and downloads updates through the system proxy (the one the
  browser and a VPN use) and falls back to more mirrors (jsDelivr, the GitHub API).
- When an update still cannot be reached, the app explains what to do and links to the download page.

### 1.5.3

- **Health from SMART only**: the health score now comes only from the disk's own SMART data, like dedicated disk tools.
- **Other problems, listed apart**: CRC errors from the cable, the Windows error log, a file system that needs repair and
  high temperature are shown under "Other problems" and no longer lower the score.
- CRC errors on USB disks now point at the USB cable and port instead of a SATA cable.

### 1.5.2

- **Performance page**: real-time read / write speed and disk activity with two live charts, plus total and average
  data read and written, and the current, average and maximum transfer rate.
- **Advanced alerts**: a table of events and actions. For each event (failure expected, health below a limit, warning
  or critical temperature, new disk errors, low free space, self-test finished, disk connected or disconnected) choose
  a notification, a sound and / or an e-mail, and whether to repeat it while it lasts.
- **E-mail alerts**: any SMTP server, several recipients with CC and BCC, a test button and an optional daily status
  e-mail. The password is stored encrypted on this computer only.
- **Temperature limits from the disk**: by default each disk is judged by the warning and critical temperatures
  it reports itself; the per-type limits are used for disks that report none.
- **Tray**: a new "All disks" mode shows every disk's temperature at once, and the tray icon was redrawn to be readable
  at every size.
- **Floating widget**: pick one or several disks to show, each with its health, temperature and live read / write speed.
- **File Explorer**: drives get their own picture: system disk, internal disk, external USB disk, USB stick or SAS drive.
- New app icon.
- **Fixed**: an update started from the app sometimes did not install.

### 1.5.1

- **Windows**: disks are found within seconds instead of 30–40 s.
- **Windows**: NVMe drives behind Intel RST / VMD controllers are read through the Windows storage driver instead of
  showing as "Standby".
- Redesigned main window with a dashboard view and a light / dark / automatic theme.

### 1.5.0

- First public release: SMART health score, live temperature, alerts and self-tests for every disk on Windows
  (x64, x86, ARM64), macOS (Apple silicon, Intel) and Linux (deb, rpm, AppImage; x64 and ARM64), in 19 languages,
  with signed automatic updates.

</details>

Full notes for every version are on the [releases page](https://github.com/cyruspg/disk-guardian/releases).

<a id="support"></a>
## Support the project

Disk Guardian has no paid version and no ads. If it warned you in time, you can give something back.

**[Reymit](https://reymit.ir/rezaardi)** (in Iranian toman)

**USDT / BTCB** on BNB Smart Chain (BEP20)

```text
0xcf485454054Eb506A9e6Bbd67b6118A57582f85A
```

**USDC** on the Solana network

```text
8497qjeyyJgbu1ahXetVCR6FAcEuaDzufDRvhXmYjvEw
```

Send only the coin named, on the network named. Coins sent on another network can be lost.

Free ways to help: [star the project](https://github.com/cyruspg/disk-guardian), [report a bug or suggest an idea](https://github.com/cyruspg/disk-guardian/issues), or [improve a translation](#contributing).

## Contributing

Bug reports and ideas are welcome in [Issues](https://github.com/cyruspg/disk-guardian/issues).
Pull requests too: see [Development](docs/DEVELOPMENT.md) for building, testing and the project layout.

**Translations** live in [`extension/lib/locales/`](extension/lib/locales), one file per language. Improvements
from native speakers are especially welcome. `node desktop/scripts/check-locales.mjs` confirms that nothing is missing.

## Credits

- [smartmontools](https://github.com/smartmontools/smartmontools) (GPL-2.0): `smartctl` is shipped unchanged as a separate program.
- [Tauri](https://tauri.app) (MIT / Apache-2.0): the cross-platform app framework.
- [Material Symbols](https://fonts.google.com/icons) (Apache-2.0): icons.
- [Vazirmatn](https://github.com/rastikerdar/vazirmatn) (SIL Open Font License 1.1): the Persian / Arabic font.

> [!IMPORTANT]
> Disk Guardian is provided as is, without warranty of any kind. A health score is an estimate, not a guarantee:
> always keep backups of data you care about.

---

<div align="center">
<sub>Created by <b>Reza Ardi</b> · created November 15, 2026 · last updated December 31, 2026<br>Released under the <a href="LICENSE">GNU General Public License v3.0</a></sub>
</div>
