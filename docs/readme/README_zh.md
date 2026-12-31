<div align="center">

<img src="../images/logo.png" width="112" alt="Disk Guardian logo">

# Disk Guardian

**在磁盘出故障之前，先了解它。**<br>
为每块磁盘提供 SMART 健康检测、实时温度、实时性能和早期预警，支持 Windows、macOS 和 Linux。

[![Release](https://img.shields.io/github/v/release/cyruspg/disk-guardian?style=flat-square&label=release&color=2f6feb)](https://github.com/cyruspg/disk-guardian/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/cyruspg/disk-guardian/total?style=flat-square&label=downloads&color=2f6feb)](https://github.com/cyruspg/disk-guardian/releases)
[![Build](https://img.shields.io/github/actions/workflow/status/cyruspg/disk-guardian/desktop.yml?style=flat-square&label=build)](https://github.com/cyruspg/disk-guardian/actions/workflows/desktop.yml)
[![License](https://img.shields.io/github/license/cyruspg/disk-guardian?style=flat-square&color=0cf)](../../LICENSE)
[![Platforms](https://img.shields.io/badge/platforms-Windows%20·%20macOS%20·%20Linux-555?style=flat-square)](#download)

[下载](#download) · [功能](#features) · [工作原理](#how-it-works) · [常见问题](#faq) · [更新日志](#changelog) · [支持本项目](#support) · [开发](../DEVELOPMENT.md)

**[网站](https://cyruspg.github.io/disk-guardian/zh/)** · **[图文手册](https://cyruspg.github.io/disk-guardian/manual/zh/)** · **[浏览器在线演示](https://cyruspg.github.io/disk-guardian/demo/?lang=zh)**

<sub>[English](../../README.md) · 简体中文 · [Русский](README_ru.md) · [فارسی](README_fa.md)</sub>

<picture><source media="(prefers-color-scheme: dark)" srcset="../assets/img/zh/dash-dark.webp"><img src="../assets/img/zh/dash-light.webp" width="100%" alt="仪表盘：五块硬盘的健康评分、温度、运行时长和每日写入量。"></picture>

</div>

---

## 概述

磁盘很少会毫无征兆地损坏。重新分配的扇区、不断增加的错误计数、磨损的闪存，或是一直高温运行的硬盘，
通常会在故障发生前几周就出现在磁盘自身的 SMART 数据中。**Disk Guardian** 读取电脑中每块磁盘的这些数据，
将其转化为一个健康评分，并用通俗的语言加以解释。它实时监测温度和磁盘活动，并在情况变化时通过通知、声音或电子邮件提醒你。

它免费且开源（GPL-3.0 许可证），可在 Windows 10/11（x64、ARM64、x86）、macOS 10.15+ 以及几乎所有 Linux 发行版上运行。

## 亮点

<table>
<tr>
<td width="33%" valign="top">

**健康状况一目了然**<br>
每块磁盘都有 0–100 的评分和“良好 / 警告 / 危险”状态，每个问题都有通俗的解释。

</td>
<td width="33%" valign="top">

**实时温度**<br>
每隔几秒更新一次，并提供 24 小时图表。不会为了测量温度而唤醒休眠的硬盘。

</td>
<td width="33%" valign="top">

**早期预警，随你设置**<br>
为每个事件选择通知、声音或电子邮件：预计故障、健康度低、温度过高、新的错误、可用空间不足等。

</td>
</tr>
<tr>
<td valign="top">

**完整信息**<br>
完整的 SMART 属性表、NVMe 健康日志、SAS 计数器、通电时间，以及带图表的实时读写速度。

</td>
<td valign="top">

**就在你常看的地方**<br>
托盘或菜单栏中一块或全部磁盘的温度、可显示一块或多块磁盘的浮动小组件、Windows 任务栏以及 GNOME 面板扩展。

</td>
<td valign="top">

**私密且轻量**<br>
除非您启动写入测试，否则只读取磁盘；无需账户，没有广告，也不收集任何数据。应用本身无需管理员权限。

</td>
</tr>
</table>

## 截图

<table>
<tr>
<td width="50%" valign="top">

**基准测试**<br>
<picture><source media="(prefers-color-scheme: dark)" srcset="../assets/img/zh/bench-dark.webp"><img src="../assets/img/zh/bench-light.webp" width="100%" alt="NVMe SSD 的基准测试：顺序读取 7,403 MB/s，顺序写入 6,851 MB/s，带有仪表盘和结果条。"></picture>

</td>
<td width="50%" valign="top">

**表面测试**<br>
<picture><source media="(prefers-color-scheme: dark)" srcset="../assets/img/zh/surface-dark.webp"><img src="../assets/img/zh/surface-light.webp" width="100%" alt="进行到 68% 的表面测试：大多数方块速度快，少数较慢，三个无法读取。"></picture>

</td>
</tr>
<tr>
<td width="50%" valign="top">

**SMART 历史**<br>
<picture><source media="(prefers-color-scheme: dark)" srcset="../assets/img/zh/smart-dark.webp"><img src="../assets/img/zh/smart-light.webp" width="100%" alt="一年的图表：一块逐渐损坏的机械硬盘，健康评分从 100 逐级降到 30。"></picture>

</td>
<td width="50%" valign="top">

**警报**<br>
<picture><source media="(prefers-color-scheme: dark)" srcset="../assets/img/zh/alerts-dark.webp"><img src="../assets/img/zh/alerts-light.webp" width="100%" alt="警报设置：事件表格，带有通知、声音和电子邮件复选框。"></picture>

</td>
</tr>
</table>

[手册](https://cyruspg.github.io/disk-guardian/manual/zh/)以图文形式介绍了每个界面和每项测试。

<a id="download"></a>
## 下载

<table>
<thead>
<tr><th>系统</th><th>下载</th><th></th></tr>
</thead>
<tbody>
<tr><td rowspan="2">Windows<br><sub>10 / 11</sub></td><td><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Windows-Setup-x64.exe"><img src="https://img.shields.io/badge/Setup-x64-0550ae" alt="Setup x64"></a><br><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Windows-Setup-arm64.exe"><img src="https://img.shields.io/badge/Setup-ARM64-0969da" alt="Setup ARM64"></a><br><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Windows-Setup-x86.exe"><img src="https://img.shields.io/badge/Setup-x86-218bff" alt="Setup x86"></a></td><td>安装程序</td></tr>
<tr><td><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Windows-Portable-x64.zip"><img src="https://img.shields.io/badge/Portable-x64-0e7490" alt="Portable x64"></a><br><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Windows-Portable-arm64.zip"><img src="https://img.shields.io/badge/Portable-ARM64-0891b2" alt="Portable ARM64"></a><br><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Windows-Portable-x86.zip"><img src="https://img.shields.io/badge/Portable-x86-06b6d4" alt="Portable x86"></a></td><td>免安装，可从任意文件夹运行</td></tr>
<tr><td>macOS<br><sub>10.15+</sub></td><td><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-macOS-aarch64.dmg"><img src="https://img.shields.io/badge/DMG-Apple%20silicon-24292f?logo=apple&logoColor=white" alt="DMG Apple silicon"></a><br><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-macOS-x64.dmg"><img src="https://img.shields.io/badge/DMG-Intel-57606a?logo=apple&logoColor=white" alt="DMG Intel"></a></td><td>Apple silicon（M1 及更新）或 Intel</td></tr>
<tr><td rowspan="3">Linux</td><td><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Linux-amd64.deb"><img src="https://img.shields.io/badge/DEB-amd64-a80030?logo=debian&logoColor=white" alt="DEB amd64"></a><br><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Linux-arm64.deb"><img src="https://img.shields.io/badge/DEB-ARM64-c4234d?logo=debian&logoColor=white" alt="DEB ARM64"></a></td><td>Debian · Ubuntu · Mint</td></tr>
<tr><td><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Linux-x86_64.rpm"><img src="https://img.shields.io/badge/RPM-x86__64-294172?logo=fedora&logoColor=white" alt="RPM x86_64"></a><br><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Linux-aarch64.rpm"><img src="https://img.shields.io/badge/RPM-ARM64-3c6eb4?logo=fedora&logoColor=white" alt="RPM ARM64"></a></td><td>Fedora · openSUSE</td></tr>
<tr><td><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Linux-x86_64.AppImage"><img src="https://img.shields.io/badge/AppImage-x86__64-e36209?logo=linux&logoColor=white" alt="AppImage x86_64"></a><br><a href="https://github.com/cyruspg/disk-guardian/releases/latest/download/Disk-Guardian-Linux-aarch64.AppImage"><img src="https://img.shields.io/badge/AppImage-ARM64-f0883e?logo=linux&logoColor=white" alt="AppImage ARM64"></a></td><td>任意发行版（Arch、Manjaro 等），便携版</td></tr>
</tbody>
</table>

**我该选哪个？**

- **安装程序**适合日常使用：它会设置后台服务，并自动保持更新。
- **便携版**无需安装，可从任意文件夹或 U 盘运行，但不会自动更新。
- **ARM64** 适用于 ARM 版 Windows（骁龙笔记本、Surface Pro X）和 ARM Linux；**x86** 仅适用于旧的 32 位 Windows。
- **.deb** 和 **.rpm** 软件包包含后台服务和 GNOME 面板扩展。**AppImage** 可在任何发行版上运行；请先用包管理器安装 `smartmontools`。

所有文件、校验和以及发行说明都在[发布页面](https://github.com/cyruspg/disk-guardian/releases)上。

**Linux 和 macOS：一条命令完成安装或更新**

```bash
curl -fsSL https://raw.githubusercontent.com/cyruspg/disk-guardian/main/install.sh | bash
```

该脚本会为你的系统下载最新版本，用该版本的 `SHA256SUMS.txt` 进行校验，然后安装。随时再次运行即可更新。

> [!NOTE]
> 安装包尚未进行代码签名，因此首次启动时 Windows SmartScreen 或 macOS Gatekeeper 可能会要求确认。
> 在 macOS 上，请右键点击应用并选择**打开**。

> [!TIP]
> 在 GNOME 中，安装后请注销并重新登录一次，即可在顶部面板看到磁盘温度。

<a id="features"></a>
## 功能

| 类别 | 内容 |
|---|---|
| **监测** | 健康评分 · SMART 属性 · NVMe 健康日志 · SAS 计数器 · 坏扇区和待处理扇区 · CRC 错误 · SSD 磨损 · 写入 / 读取数据量 |
| **温度** | 实时读数 · 带最低 / 最高值的 24 小时图表 · 使用磁盘自身报告的警告和危险阈值，或按磁盘类型设置 · °C 或 °F |
| **性能** | 实时读写速度 · 磁盘活动百分比 · 活动和传输速率图表 · 累计和平均读取 / 写入数据量 · 当前、平均和最大传输速率 |
| **警报** | 每个事件可选通知、声音和 / 或电子邮件：预计故障 · 健康度低于阈值 · 警告或危险温度 · 新的磁盘错误 · 可用空间不足 · 自检完成 · 磁盘连接或断开 · 问题持续时重复提醒 |
| **电子邮件** | 任意 SMTP 服务器（STARTTLS、SSL 或不加密） · 多个收件人、抄送和密送 · 测试邮件 · 每日状态邮件 · 密码加密保存在本机 |
| **使用情况** | 累计通电时间 · 今日使用 · 14 天每日记录 |
| **SMART 历史** | 数月乃至数年的健康度、SSD 寿命、温度、写入量、使用时间和错误图表 · 变化列表 |
| **SSD 寿命** | 还能写入多少数据，以及按您的使用速度大约还能用多久 |
| **健康报告** | 将硬盘健康状况保存为 PDF 或图片，例如用于出售或保修 |
| **表面测试** | 读取、写入、写入 + 读取、刷新数据、重新初始化、磁盘修复和坏扇区快速修复 · 带速度的实时逐块视图 · 列出坏扇区上的文件 · 可同时测试多个硬盘（Windows 和 Linux） |
| **基准测试** | 实时仪表盘和图表 · 顺序和随机读写 · 实际复制大文件和小文件 · 结果解读 · 持续写入（SSD 缓存大小）· 与以前的结果比较 · 保存为图片（Windows 和 Linux） |
| **RAID** | 硬件控制卡后面的每块磁盘：HP / HPE、LSI / Broadcom、Dell PERC 等（在 Windows 上部分需要厂商工具）· Linux 的 md 阵列和 ZFS 存储池及其状态 |
| **安全擦除** | NVMe SSD 自行擦除：sanitize 或格式化，完成后检查结果（Windows 10 1903 或更高版本、Windows 11、Linux；实验性） |
| **锁定的硬盘** | 解除系统设置的写保护 · 用标签上的 PSID 重置自加密硬盘 (Opal) · 删除并格式化被 BitLocker 锁定的硬盘（Windows 和 Linux；实验性） · 硬盘被密码锁定时给出清楚的提示 |
| **自检** | 短时和扩展 SMART 自检，可查看进度和历史结果 |
| **桌面** | 托盘 / 菜单栏显示最热、默认或全部磁盘的温度 · 始终置顶、可显示一块或多块磁盘的浮动小组件 · 开机启动 · 自定义磁盘名称 |
| **Windows** | 任务栏中的温度 · 文件资源管理器中驱动器上的健康标记和磁盘类型图标 |
| **Linux** | GNOME Shell 面板扩展 · 分区图（文件系统、LUKS、挂载点、使用率） · btrfs 设备错误和 scrub 状态 · `dg-top` 按进程显示实时 I/O |
| **通用** | 19 种语言，支持从右到左的文字 · 浅色和深色主题 · 经过签名的自动更新 |

### 支持的磁盘

| 磁盘 | 健康 | 温度 |
|---|:---:|:---:|
| SATA 机械硬盘（HDD） | ✓ | ✓ |
| SATA SSD | ✓ | ✓ |
| NVMe SSD | ✓ | ✓ |
| SAS / SCSI | ✓ | ✓ |
| USB 磁盘（通过 USB 转 SATA / NVMe 桥接） | ✓¹ | ✓¹ |
| U 盘 / SD 卡 | 测试² | — |

<sub>¹ 前提是 USB 转接器会传递 SMART 数据；大多数都会。² U 盘和存储卡没有 SMART 数据。Disk Guardian 用自己的测试检查它们：容量造假、写入并校验、速度和 SD 速度等级、读取错误和慢速区域（Windows 和 Linux）。</sub>

<a id="how-it-works"></a>
## 工作原理

```mermaid
flowchart LR
    D[("Disks")] -->|smartctl · hwmon| S["Background service<br/><code>disk-guardian --service</code><br/>runs as admin / root"]
    S -->|state.json| A["Disk Guardian app<br/>tray · widget · window"]
    S -->|state.json| G["GNOME panel extension"]
    A -.->|refresh · self-test requests| S
```

读取 SMART 数据需要管理员权限，但桌面应用不应以管理员身份运行。因此工作被分成两部分：

- **一个小型后台服务**（Windows 服务、launchd 守护进程或 systemd 单元）定期读取磁盘，并将原始数据写入本地文件。
  它从不唤醒休眠的硬盘。
- **应用**以普通用户身份运行，分析这些数据并加以显示。分析代码与 GNOME 扩展共用，因此两者的结果始终一致。
- **请求**（例如“立即刷新”或“开始自检”）通过一个小队列发回服务，只有本机用户可以写入该队列
  （在 Linux 上仅限 `sudo` 组成员）。

## 隐私与安全

- **默认只读。** 监控只读取磁盘信息。只有当你主动开始注明会写入的操作时才会写入：基准测试（临时文件）、U 盘测试、会写入的表面测试、安全擦除和解除锁定。
  后三者每次都需要管理员批准。
- **不收集数据。** 没有账户、统计或广告。唯一的网络请求是检查更新：从本仓库下载 [`updates.json`](../../updates.json)，
  可在**设置 → 更新**中关闭。
- **经过验证的更新。** 每个版本都附带用项目 Ed25519 密钥签名的 `SHA256SUMS.txt`。只有签名和文件哈希都匹配时，
  应用才会安装更新。

## 命令行（Linux）

```bash
sudo dg-top                           # 按磁盘和进程显示实时 I/O，类似 htop
journalctl -u disk-guardian -f        # 查看服务日志
sudo disk-guardian --once             # 读取一次所有磁盘并输出原始 JSON
sudo systemctl restart disk-guardian  # 使 /etc/diskguardian/collector.conf 的修改生效
```

所有服务设置都在[开发文档 → Collector settings](../DEVELOPMENT.md#collector-settings-linux)中说明。

<a id="faq"></a>
## 常见问题

<details>
<summary><b>健康评分有多可靠？</b></summary>

它反映的是磁盘对自身的报告：重新分配和待处理的扇区、介质和 CRC 错误、自检失败，以及 SSD 的剩余寿命。
这能及早发现大多数渐进式故障。突发故障（例如控制器损坏）仍可能毫无预警地发生，所以请备份重要数据。
</details>

<details>
<summary><b>它会阻止硬盘休眠吗？</b></summary>

不会。休眠中的硬盘会被跳过，等它们自行唤醒后再读取。唯一的例外是从未被读取过的磁盘：它会被唤醒一次，以免一直没有数据
（`wake_for_first_scan`，可以关闭）。SSD 和 NVMe 的温度来自内核传感器，不会产生任何磁盘活动。
</details>

<details>
<summary><b>为什么某块磁盘显示“未知”？</b></summary>

该磁盘不提供 SMART 数据。这在虚拟机磁盘和部分 USB 转接器上很常见。硬件 RAID 控制卡后面的磁盘会单独显示；在 Windows 上需要安装控制卡自带的工具：HPE ssacli 或 Broadcom StorCLI / Dell PERCCLI。
</details>

<details>
<summary><b>更新是如何进行的？</b></summary>

应用在启动时以及每隔几小时检查一次新版本。有新版本时会显示横幅，点击**下载并安装**，经过一次管理员确认即可就地更新。
可以在**设置 → 更新**中关闭自动检查。在 Linux 和 macOS 上，也可以再次运行上面的安装命令。
</details>

<details>
<summary><b>检查更新失败（“Connection was reset”）</b></summary>

应用从 GitHub 下载 [`updates.json`](../../updates.json)。如果失败，会依次尝试镜像：jsDelivr（`cdn`、`fastly` 和
`gcore`）以及 GitHub API。从 1.5.4 版起，应用还会使用系统中设置的代理（Windows 的 Internet 设置、macOS 的网络设置、
GNOME 的代理设置），也就是浏览器使用的同一个代理。因此以系统代理方式工作的 VPN 也可用于更新。

如果所有来源都失败，说明网络屏蔽了它们，或者 VPN 只在浏览器中生效。请开启 VPN 的系统代理或 TUN 模式，或者从
[发布页面](https://github.com/cyruspg/disk-guardian/releases/latest)下载新版本并覆盖安装。设置和历史记录会保留。

1.5.3 及更早版本不使用系统代理。如果这些版本检查更新失败，请手动安装一次新版本。
</details>

<details>
<summary><b>如何卸载？</b></summary>

- **Windows：** 设置 → 应用 → Disk Guardian → 卸载。
- **macOS：** 运行 `sudo "/Applications/Disk Guardian.app/Contents/MacOS/disk-guardian" --uninstall-service`，然后把应用移到废纸篓。
- **Linux：** `sudo apt remove disk-guardian`，或使用 `sudo apt purge disk-guardian` 同时删除历史记录和设置。
</details>

<details>
<summary><b>哪些还不支持？</b></summary>

Windows 存储空间和 Linux LVM RAID（显示其磁盘，但不显示阵列本身），以及 32 位 ARM Linux。GNOME 面板扩展需要 GNOME 45 或更新版本；其他桌面环境可使用托盘图标和浮动小组件。
</details>

<a id="changelog"></a>
## 更新日志

### 1.10.0

- **SMART 历史图表**，位于“SMART”选项卡：健康评分、SSD 寿命、温度、写入量、使用时间和错误，可查看 30 天、一年或全部记录。“变化内容”会列出每个新错误及其日期。记录从 1.9 版本开始，有两天数据可比较时显示图表。
- **SSD 寿命估算**：还能写入多少数据，以及按您的使用速度大约还能用多久。这只反映损耗：硬盘也可能因其他原因损坏，请保留备份。
- **健康报告**：“健康报告”按钮可将硬盘状况以 PDF 或图片形式保存到下载文件夹。只有在您选择时才会包含序列号。
- **识别用密码锁定的硬盘**。应用会说明锁定的含义和解决办法，并且不再启动必然失败的测试。应用无法移除密码。
- **修复**：SSD 寿命数字有时会显示在圆环之外。

<details>
<summary><b>早期版本</b></summary>

### 1.9.0

- **更简洁的硬盘页面**：工具集中在顶部的一条图示工具栏中（健康测试、表面测试、基准测试、擦除、解除锁定）。每块硬盘只显示适用于它的工具。页面也更适合小窗口。
- **基准测试**：适用于每个带有卷的驱动器（Windows 和 Linux）。
  - 测试过程中，仪表盘和图表会实时显示速度。
  - 四项顺序和随机读写测试：速度、每秒请求数和等待时间。
  - 实际复制一个大文件和许多小文件。
  - 用通俗的语言解释结果，并指出限制速度的原因：接口慢、发热或空间不足。
  - *持续写入*可找出 SSD 高速缓存的大小，以及缓存写满后的速度。
  - 保留并比较以前的结果，还可以将结果保存为图片。
  - 测试使用临时文件，完成后删除。您的文件不会改变。
- **解除锁定并格式化**（Windows 和 Linux，实验性），位于“解除锁定”。
  - 解除系统设置的写保护并保留数据，或格式化硬盘。
  - 自加密硬盘 (Opal) 可用标签上印的 PSID 恢复到出厂状态。所有数据都会丢失。
  - 如果 BitLocker 的密码和恢复密钥都已丢失，可以删除全部内容并格式化硬盘。
  - 应用不会读取锁定硬盘中的数据。需要管理员批准；会丢失数据时还需输入 DELETE。
- **SMART 历史**从此版本开始记录：每天一次，并在错误计数器变化时记录。图表将在后续版本中提供。
- **修复**（Linux）：对服务启动前已挂载的 U 盘进行容量和速度测试时会失败。
- **修复**（Windows）：不响应的硬盘不再拖住其他硬盘的列表。
- **修复**：读取其他硬盘的温度时，不再等待响应缓慢的硬盘。
- **修复**：部分测试的“开始”按钮在许多语言中用词错误。

### 1.8.0

- NVMe SSD 的**安全擦除**，位于该硬盘的“自检”选项卡（Windows 11、Windows 10 版本 1903 或更高版本、Linux）。由 SSD 自行擦除其存储：通常比覆盖写入快得多，磨损也更小。
  - Windows 11 和 Linux：sanitize（擦除所有存储块或加密密钥，包括备用区域），前提是 SSD 支持。
  - Windows 10（以及 Linux）：较旧的格式化命令，可能不包括备用区域。
  - 擦除前读取的块会在擦除后进行比较，因此能发现只是谎报成功的硬盘。
  - 不会对电脑启动所用的硬盘提供此功能。需要管理员批准并输入 DELETE。
  - 不会移除硬盘密码（BIOS、Opal）。
  - **实验性：**已在虚拟机（Windows 10、Windows 11、Linux）中测试，尚未在真实 SSD 上测试。
- **修复：**当系统与启动（EFI）分区位于不同硬盘时，会删除全部数据的测试（写入、写入 + 读取、重新初始化）曾可在启动分区所在的硬盘上启动，现在该硬盘已受保护。
- **修复**（Windows 10）：部分电脑的“信息”选项卡中 NVMe 信息有误。

### 1.7.0

- 适用于机械硬盘、SSD 和 USB 驱动器的**表面测试**（Windows 和 Linux），在独立窗口中提供七种测试：
  - *读取测试*：检查每个扇区能否读取，并测量每个块的速度。
  - *写入*和*写入 + 读取*：用图案覆盖硬盘，后者还会读回并比较。
  - *读取 + 写入 + 读取*：刷新薄弱区域和旧数据，并保留文件。可选的彻底刷新会将每个块写入两次，期间断电会损坏数据。
  - *重新初始化磁盘表面*：覆盖全部内容 1 到 10 次，完成后硬盘为空。
  - *磁盘修复*和*快速修复*：重新读取坏扇区以挽救数据，再重新写入，让硬盘将其替换。始终无法读取的扇区用零覆盖。快速修复只处理已知坏扇区、其周围以及分区表区域，只需几秒到几分钟。
- 修复后会列出坏扇区上的文件，并标明已损坏或已挽救（Windows 上为 NTFS，Linux 上为 ext2/3/4）。此电脑的所有用户都能看到该列表。
- 实时逐块显示表面：快、慢、无法读取、已修复。
- 选项：硬盘范围、块的顺序、测试图案、覆盖次数、达到一定数量的坏区后停止。可同时测试多个硬盘。
- SSD 读取更快：同时发出两个请求，而不是一个。
- 安全性：写入测试需要管理员批准，会删除全部数据的测试还需输入 DELETE。系统盘、RAID 成员盘和写保护的硬盘只能读取。进行任何写入测试前，请备份重要文件。
- 修复过的扇区会略微降低健康评分，直到下一次读取测试没有问题为止。

### 1.6.2

- 应用更新后重新启动时，不再错误地提示磁盘“已断开”。

### 1.6.1

- **RAID**：识别阵列及其中的磁盘，每块磁盘都像普通磁盘一样显示自己的健康状况。
  - *Linux*，通过控制卡读取完整 SMART：HP / HPE Smart Array（如 P440ar）、LSI / Broadcom MegaRAID 和 Dell PERC、3ware、Areca、Adaptec，以及其他控制卡隐藏的磁盘（smartpqi、mpt3sas）。
  - *Windows*，在安装了控制卡工具时使用该工具：HPE ssacli、Broadcom StorCLI / Dell PERCCLI（状态、控制卡的 SMART 警报、温度、介质错误、SSD 寿命）。Areca 和 Adaptec 通过 smartctl。没有该工具时，阵列页面会提示需要安装哪一个。
  - Linux *软件 RAID*：md (mdadm) 阵列和 ZFS 存储池，显示级别、状态以及每块磁盘的状态。
  - 阵列页面列出其磁盘及各自的健康状况。RAID 0 中一块磁盘故障即为严重（没有副本）；有冗余的阵列（RAID 1、5、6、10、mirror、raidz）则为降级。
- 重新设计了 U 盘测试卡片和确认对话框。

### 1.6.0

- **U 盘和存储卡**：为没有 SMART 的驱动器新增测试。
  - *快速检查*（几秒钟）：在整个驱动器上写入测试块并读回，即使驱动器是空的也能发现容量造假。原有数据会先保存，之后再放回。
  - *修复*：把假容量驱动器限制在真实容量内（一个新卷），使其不再丢失数据。
  - *容量测试*：填满可用空间并读回，发现容量造假和会丢失数据的闪存。不会改动您的文件。还会显示驱动器的高速缓存以及缓存之后的写入速度。
  - *速度测试*：顺序和随机 4 KB 读写，以及按缓存之后的速度判定的 SD 速度等级（Class 10、U1/U3、V30、A1/A2）。
- 读取测试会绘制整个驱动器的速度图并统计慢速区域。
- 提醒写保护的驱动器、与品牌不符或未注册的 USB ID，以及比之前测试变慢的驱动器。
- 每个驱动器都会保存测试历史、在此电脑上写入的数据量和插入次数。
- 内置读卡器中的 SD 卡会被识别为存储卡。没有 SMART 的驱动器不再显示 SMART 标签页。
- 修复：一个 U 盘的磁盘错误可能显示在之后获得相同磁盘编号的另一个驱动器上。

### 1.5.4

- **更多网络下可更新**：应用通过系统代理（浏览器和 VPN 使用的代理）检查和下载更新，并可回退到更多镜像（jsDelivr、GitHub API）。
- 如果仍然无法连接，应用会说明处理方法并提供下载页面链接。

### 1.5.3

- **健康度仅依据 SMART**：健康评分现在只依据磁盘自身的 SMART 数据，与专业磁盘工具一致。
- **其他问题单独列出**：线缆导致的 CRC 错误、Windows 错误日志、需要修复的文件系统和温度过高会列在“其他问题”中，不再降低评分。
- USB 磁盘的 CRC 错误现在提示检查 USB 线缆和接口，而不是 SATA 线缆。

### 1.5.2

- **性能页面**：通过两张实时图表显示读写速度和磁盘活动，并提供累计和平均读取 / 写入数据量，以及当前、平均和最大传输速率。
- **高级警报**：事件与操作的对照表。可为每个事件（预计故障、健康度低于阈值、警告或危险温度、新的磁盘错误、可用空间不足、
  自检完成、磁盘连接或断开）选择通知、声音和 / 或电子邮件，并设置问题持续时是否重复提醒。
- **邮件警报**：支持任意 SMTP 服务器、多个收件人以及抄送和密送，提供测试按钮和可选的每日状态邮件。密码仅加密保存在本机。
- **温度阈值来自磁盘本身**：默认按每块磁盘自身报告的警告和危险温度判断；未报告阈值的磁盘使用按类型设置的阈值。
- **托盘**：新增“全部磁盘”模式，同时显示所有磁盘的温度；托盘图标经过重新绘制，在任何尺寸下都清晰可读。
- **浮动小组件**：可选择一块或多块磁盘，每块都显示健康度、温度和实时读写速度。
- **文件资源管理器**：每个驱动器都有自己的图标：系统盘、内置磁盘、USB 外置磁盘、U 盘或 SAS 磁盘。
- 全新应用图标。
- **修复**：从应用内开始的更新有时无法安装。

### 1.5.1

- **Windows**：几秒内即可识别磁盘，不再需要 30–40 秒。
- **Windows**：Intel RST / VMD 控制器后的 NVMe 磁盘改为通过 Windows 存储驱动读取，不再显示为“休眠”。
- 主窗口重新设计，新增仪表板视图和浅色 / 深色 / 自动主题。

### 1.5.0

- 首个公开版本：为 Windows（x64、x86、ARM64）、macOS（Apple silicon、Intel）和 Linux（deb、rpm、AppImage；x64 和 ARM64）
  上的每块磁盘提供 SMART 健康评分、实时温度、警报和自检，支持 19 种语言和经过签名的自动更新。

</details>

每个版本的完整说明请见[发布页面](https://github.com/cyruspg/disk-guardian/releases)。

<a id="support"></a>
## 支持本项目

Disk Guardian 没有付费版本，也没有广告。如果它及时提醒了你，你也可以回馈一点。

**[Reymit](https://reymit.ir/rezaardi)**（以伊朗土曼支付）

**USDT / BTCB**（BNB Smart Chain 网络，BEP20）

```text
0xcf485454054Eb506A9e6Bbd67b6118A57582f85A
```

**USDC**（Solana 网络）

```text
8497qjeyyJgbu1ahXetVCR6FAcEuaDzufDRvhXmYjvEw
```

请只在标明的网络上发送标明的币种。通过其他网络发送的资产可能会丢失。

也可以免费提供帮助：[为项目加星](https://github.com/cyruspg/disk-guardian)、[报告错误或提出建议](https://github.com/cyruspg/disk-guardian/issues)，或[改进翻译](#contributing)。

<a id="contributing"></a>
## 参与贡献

欢迎在 [Issues](https://github.com/cyruspg/disk-guardian/issues) 中报告问题和提出建议，也欢迎提交 Pull Request：
构建、测试和项目结构请参阅[开发文档](../DEVELOPMENT.md)。

**翻译**位于 [`extension/lib/locales/`](../../extension/lib/locales)，每种语言一个文件。特别欢迎母语使用者改进翻译。
`node desktop/scripts/check-locales.mjs` 可以检查是否有遗漏。

## 致谢

- [smartmontools](https://github.com/smartmontools/smartmontools)（GPL-2.0）：`smartctl` 以独立程序的形式随附，未作任何修改。
- [Tauri](https://tauri.app)（MIT / Apache-2.0）：跨平台应用框架。
- [Material Symbols](https://fonts.google.com/icons)（Apache-2.0）：图标。
- [Vazirmatn](https://github.com/rastikerdar/vazirmatn)（SIL Open Font License 1.1）：波斯语 / 阿拉伯语字体。

> [!IMPORTANT]
> Disk Guardian 按“原样”提供，不附带任何担保。健康评分只是估计，并非保证：请务必备份你在意的数据。

---

<div align="center">
<sub>由 <b>Reza Ardi</b> 开发 · 创建于 2026 年 11 月 15 日 · 最后更新于 2026 年 12 月 31 日<br>以 <a href="../../LICENSE">GNU GPL v3 许可证</a>发布</sub>
</div>
