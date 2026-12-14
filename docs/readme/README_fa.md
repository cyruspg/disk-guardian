<div align="center">

<img src="../images/logo.png" width="112" alt="Disk Guardian logo">

# Disk Guardian

<div dir="rtl">

**دیسک‌هایتان را پیش از خراب شدن بشناسید.**<br>
سلامت SMART، دمای زنده، کارایی لحظه‌ای و هشدار زودهنگام برای همه‌ی دیسک‌ها، روی ویندوز، مک و لینوکس.

</div>

[![Release](https://img.shields.io/github/v/release/astatinestudio/disk-guardian?style=flat-square&label=release&color=2f6feb)](https://github.com/astatinestudio/disk-guardian/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/astatinestudio/disk-guardian/total?style=flat-square&label=downloads&color=2f6feb)](https://github.com/astatinestudio/disk-guardian/releases)
[![Build](https://img.shields.io/github/actions/workflow/status/astatinestudio/disk-guardian/desktop.yml?style=flat-square&label=build)](https://github.com/astatinestudio/disk-guardian/actions/workflows/desktop.yml)
[![License](https://img.shields.io/github/license/astatinestudio/disk-guardian?style=flat-square&color=0cf)](../../LICENSE)
[![Platforms](https://img.shields.io/badge/platforms-Windows%20·%20macOS%20·%20Linux-555?style=flat-square)](#download)

<div dir="rtl">

[دانلود](#download) · [امکانات](#features) · [نحوه‌ی کار](#how-it-works) · [پرسش‌های رایج](#faq) · [تغییرات](#changelog) · [توسعه](../DEVELOPMENT.md)

</div>

<sub>[English](../../README.md) · [简体中文](README_zh.md) · [Русский](README_ru.md) · فارسی</sub>

</div>

---

<div dir="rtl">

## معرفی

دیسک‌ها به‌ندرت بی‌خبر خراب می‌شوند. سکتورهای جایگزین‌شده، بالا رفتن شمارنده‌ی خطاها، فرسوده شدن حافظه‌ی فلش یا
دیسکی که مدام داغ کار می‌کند، معمولاً هفته‌ها پیش از خرابی در اطلاعات SMART خود دیسک دیده می‌شوند.
**Disk Guardian** این اطلاعات را برای همه‌ی دیسک‌های کامپیوتر شما می‌خواند و آن را به یک امتیاز سلامت با توضیحی ساده
تبدیل می‌کند. دما و فعالیت دیسک را لحظه‌به‌لحظه زیر نظر دارد و هر تغییری را با اعلان، صدا یا ایمیل به شما خبر می‌دهد.

رایگان و متن‌باز (مجوز GPL-3.0) است و روی ویندوز ۱۰ و ۱۱ (x64، ARM64، x86)، مک ۱۰.۱۵ به بالا و تقریباً همه‌ی توزیع‌های لینوکس اجرا می‌شود.

## ویژگی‌های برجسته

</div>

<table dir="rtl">
<tr>
<td width="33%" valign="top">

**سلامت در یک نگاه**<br>
امتیاز ۰ تا ۱۰۰ و وضعیت سالم / هشدار / بحرانی برای هر دیسک، با توضیح ساده‌ی هر مشکل.

</td>
<td width="33%" valign="top">

**دمای زنده**<br>
هر چند ثانیه به‌روز می‌شود، با نمودار ۲۴ ساعت. هاردهای در حال خواب فقط برای اندازه‌گیری بیدار نمی‌شوند.

</td>
<td width="33%" valign="top">

**هشدار زودهنگام، همان‌طور که می‌خواهید**<br>
برای هر رویداد اعلان، صدا یا ایمیل انتخاب کنید: احتمال خرابی، سلامت پایین، دمای بالا، خطاهای جدید، کمبود فضای خالی و موارد دیگر.

</td>
</tr>
<tr>
<td valign="top">

**تصویر کامل**<br>
جدول کامل ویژگی‌های SMART، گزارش سلامت NVMe، شمارنده‌های SAS، ساعت کارکرد و سرعت زنده‌ی خواندن / نوشتن با نمودار.

</td>
<td valign="top">

**همان جایی که نگاه می‌کنید**<br>
دمای یک یا همه‌ی دیسک‌ها کنار ساعت یا در نوار منو، ویجت شناور برای یک یا چند دیسک، تسک‌بار ویندوز و افزونه‌ی پنل GNOME.

</td>
<td valign="top">

**خصوصی و سبک**<br>
فقط خواندن اطلاعات دیسک‌ها، بدون حساب کاربری، تبلیغات و ارسال اطلاعات. خود برنامه دسترسی مدیر نمی‌خواهد.

</td>
</tr>
</table>

<div dir="rtl">

<a id="features"></a>
## امکانات

| بخش | امکانات |
|---|---|
| **پایش** | امتیاز سلامت · ویژگی‌های SMART · گزارش سلامت NVMe · شمارنده‌های SAS · سکتورهای خراب و در انتظار · خطاهای CRC · فرسودگی SSD · حجم داده‌ی نوشته / خوانده‌شده |
| **دما** | دمای زنده · نمودار ۲۴ ساعت با کمینه / بیشینه · محدوده‌ی هشدار و بحرانی که خود هر دیسک اعلام می‌کند، یا تنظیم برای هر نوع دیسک · سلسیوس یا فارنهایت |
| **کارایی** | سرعت لحظه‌ای خواندن و نوشتن · درصد فعالیت دیسک · نمودار فعالیت و سرعت انتقال · مجموع و میانگین داده‌ی خوانده / نوشته‌شده · سرعت انتقال فعلی، میانگین و بیشینه |
| **هشدارها** | اعلان، صدا و / یا ایمیل برای هر رویداد: احتمال خرابی · سلامت کمتر از حد · دمای هشدار یا بحرانی · خطاهای جدید دیسک · کمبود فضای خالی · پایان خودآزمایی · وصل یا جدا شدن دیسک · تکرار هشدار تا وقتی مشکل ادامه دارد |
| **ایمیل** | هر سرور SMTP (STARTTLS، SSL یا بدون رمزنگاری) · چند گیرنده با CC و BCC · ایمیل آزمایشی · ایمیل وضعیت روزانه · رمز عبور به‌صورت رمزشده روی همین کامپیوتر می‌ماند |
| **کارکرد** | کل زمان روشن بودن · کارکرد امروز · تاریخچه‌ی روزانه‌ی ۱۴ روز |
| **خودآزمایی** | تست کوتاه و کامل SMART با نمایش پیشرفت و تاریخچه‌ی نتایج |
| **دسکتاپ** | دمای داغ‌ترین، پیش‌فرض یا همه‌ی دیسک‌ها کنار ساعت / در نوار منو · ویجت شناور همیشه‌رو با یک یا چند دیسک · اجرا هنگام ورود · نام دلخواه برای دیسک‌ها |
| **ویندوز** | دما داخل تسک‌بار · نشان سلامت و تصویر نوع دیسک روی درایوها در File Explorer |
| **لینوکس** | افزونه‌ی پنل GNOME Shell · نقشه‌ی پارتیشن‌ها (فایل‌سیستم، LUKS، محل اتصال، درصد پر بودن) · خطاهای btrfs و وضعیت scrub · `dg-top` برای فعالیت زنده‌ی هر پردازه |
| **همه‌جا** | ۱۹ زبان با پشتیبانی راست‌چین (فارسی با اعداد فارسی و تقویم شمسی) · پوسته‌ی روشن و تیره · به‌روزرسانی خودکار امضاشده |

### دیسک‌های پشتیبانی‌شده

| دیسک | سلامت | دما |
|---|:---:|:---:|
| هارد ساتا (HDD) | ✓ | ✓ |
| SSD ساتا | ✓ | ✓ |
| SSD نوع NVMe | ✓ | ✓ |
| SAS / SCSI | ✓ | ✓ |
| دیسک USB (از طریق مبدل USB به SATA / NVMe) | ✓¹ | ✓¹ |
| فلش USB / کارت SD | آزمایش² | — |

<sub>¹ به شرطی که مبدل USB اطلاعات SMART را عبور دهد؛ بیشترشان می‌دهند. ² فلش‌ها و کارت‌های حافظه اطلاعات SMART ندارند. Disk Guardian آن‌ها را با آزمایش‌های خودش بررسی می‌کند: ظرفیت جعلی، نوشتن و بازخوانی، سرعت و کلاس SD، خطای خواندن و بخش‌های کند (ویندوز و لینوکس).</sub>

<a id="download"></a>
## دانلود

<table>
<thead>
<tr><th>سیستم‌عامل</th><th>دانلود</th><th></th></tr>
</thead>
<tbody>
<tr><td rowspan="2">ویندوز<br><sub>۱۰ و ۱۱</sub></td><td><a href="https://github.com/astatinestudio/disk-guardian/releases/latest/download/Disk-Guardian-Windows-Setup-x64.exe"><img src="https://img.shields.io/badge/Setup-x64-0550ae" alt="Setup x64"></a><br><a href="https://github.com/astatinestudio/disk-guardian/releases/latest/download/Disk-Guardian-Windows-Setup-arm64.exe"><img src="https://img.shields.io/badge/Setup-ARM64-0969da" alt="Setup ARM64"></a><br><a href="https://github.com/astatinestudio/disk-guardian/releases/latest/download/Disk-Guardian-Windows-Setup-x86.exe"><img src="https://img.shields.io/badge/Setup-x86-218bff" alt="Setup x86"></a></td><td>نصب‌کننده</td></tr>
<tr><td><a href="https://github.com/astatinestudio/disk-guardian/releases/latest/download/Disk-Guardian-Windows-Portable-x64.zip"><img src="https://img.shields.io/badge/Portable-x64-0e7490" alt="Portable x64"></a><br><a href="https://github.com/astatinestudio/disk-guardian/releases/latest/download/Disk-Guardian-Windows-Portable-arm64.zip"><img src="https://img.shields.io/badge/Portable-ARM64-0891b2" alt="Portable ARM64"></a><br><a href="https://github.com/astatinestudio/disk-guardian/releases/latest/download/Disk-Guardian-Windows-Portable-x86.zip"><img src="https://img.shields.io/badge/Portable-x86-06b6d4" alt="Portable x86"></a></td><td>بدون نصب، از هر پوشه‌ای اجرا می‌شود</td></tr>
<tr><td>مک<br><sub>۱۰.۱۵ به بالا</sub></td><td><a href="https://github.com/astatinestudio/disk-guardian/releases/latest/download/Disk-Guardian-macOS-aarch64.dmg"><img src="https://img.shields.io/badge/DMG-Apple%20silicon-24292f?logo=apple&logoColor=white" alt="DMG Apple silicon"></a><br><a href="https://github.com/astatinestudio/disk-guardian/releases/latest/download/Disk-Guardian-macOS-x64.dmg"><img src="https://img.shields.io/badge/DMG-Intel-57606a?logo=apple&logoColor=white" alt="DMG Intel"></a></td><td>Apple silicon (M1 و جدیدتر) یا اینتل</td></tr>
<tr><td rowspan="3">لینوکس</td><td><a href="https://github.com/astatinestudio/disk-guardian/releases/latest/download/Disk-Guardian-Linux-amd64.deb"><img src="https://img.shields.io/badge/DEB-amd64-a80030?logo=debian&logoColor=white" alt="DEB amd64"></a><br><a href="https://github.com/astatinestudio/disk-guardian/releases/latest/download/Disk-Guardian-Linux-arm64.deb"><img src="https://img.shields.io/badge/DEB-ARM64-c4234d?logo=debian&logoColor=white" alt="DEB ARM64"></a></td><td>دبیان · اوبونتو · مینت</td></tr>
<tr><td><a href="https://github.com/astatinestudio/disk-guardian/releases/latest/download/Disk-Guardian-Linux-x86_64.rpm"><img src="https://img.shields.io/badge/RPM-x86__64-294172?logo=fedora&logoColor=white" alt="RPM x86_64"></a><br><a href="https://github.com/astatinestudio/disk-guardian/releases/latest/download/Disk-Guardian-Linux-aarch64.rpm"><img src="https://img.shields.io/badge/RPM-ARM64-3c6eb4?logo=fedora&logoColor=white" alt="RPM ARM64"></a></td><td>فدورا · اوپن‌سوزه</td></tr>
<tr><td><a href="https://github.com/astatinestudio/disk-guardian/releases/latest/download/Disk-Guardian-Linux-x86_64.AppImage"><img src="https://img.shields.io/badge/AppImage-x86__64-e36209?logo=linux&logoColor=white" alt="AppImage x86_64"></a><br><a href="https://github.com/astatinestudio/disk-guardian/releases/latest/download/Disk-Guardian-Linux-aarch64.AppImage"><img src="https://img.shields.io/badge/AppImage-ARM64-f0883e?logo=linux&logoColor=white" alt="AppImage ARM64"></a></td><td>همه‌ی توزیع‌ها (آرچ، مانجارو و …)، پرتابل</td></tr>
</tbody>
</table>

**کدام را انتخاب کنم؟**

- **نصب‌کننده** برای استفاده‌ی روزمره: سرویس پس‌زمینه را راه می‌اندازد و خودش را به‌روز نگه می‌دارد.
- **پرتابل** بدون نصب از هر پوشه یا فلشی اجرا می‌شود و خودش را به‌روز نمی‌کند.
- **ARM64** برای ویندوز روی ARM (لپ‌تاپ‌های Snapdragon، Surface Pro X) و لینوکس ARM است؛ **x86** فقط برای ویندوزهای قدیمی ۳۲ بیتی.
- بسته‌های **deb** و **rpm** سرویس پس‌زمینه و افزونه‌ی پنل GNOME را دارند. **AppImage** روی هر توزیعی اجرا می‌شود؛ قبلش `smartmontools` را با مدیر بسته‌ی سیستم نصب کنید.

همه‌ی فایل‌ها، هش‌ها و توضیحات هر نسخه در [صفحه‌ی انتشارها](https://github.com/astatinestudio/disk-guardian/releases) است.

**لینوکس و مک: نصب یا به‌روزرسانی با یک دستور**

</div>

```bash
curl -fsSL https://raw.githubusercontent.com/astatinestudio/disk-guardian/main/install.sh | bash
```

<div dir="rtl">

این اسکریپت آخرین نسخه را برای سیستم شما دانلود می‌کند، آن را با `SHA256SUMS.txt` همان نسخه بررسی می‌کند و نصب می‌کند.
برای به‌روزرسانی هر وقت خواستید دوباره اجرایش کنید.

> [!NOTE]
> برنامه هنوز امضای دیجیتال ندارد، پس ممکن است SmartScreen ویندوز یا Gatekeeper مک در اولین اجرا تأیید بخواهند.
> در مک روی برنامه کلیک راست کنید و **Open** را بزنید.

> [!TIP]
> در GNOME بعد از نصب یک بار خارج و دوباره وارد شوید تا دمای دیسک‌ها در پنل بالا دیده شود.

<a id="how-it-works"></a>
## نحوه‌ی کار

</div>

```mermaid
flowchart LR
    D[("Disks")] -->|smartctl · hwmon| S["Background service<br/><code>disk-guardian --service</code><br/>runs as admin / root"]
    S -->|state.json| A["Disk Guardian app<br/>tray · widget · window"]
    S -->|state.json| G["GNOME panel extension"]
    A -.->|refresh · self-test requests| S
```

<div dir="rtl">

خواندن اطلاعات SMART دسترسی مدیر می‌خواهد، ولی برنامه‌ی دسکتاپ نباید با این دسترسی اجرا شود. برای همین کار تقسیم شده است:

- **یک سرویس کوچک پس‌زمینه** (سرویس ویندوز، launchd یا systemd) دیسک‌ها را در فاصله‌های منظم می‌خواند و داده‌ی خام را
  در یک فایل محلی می‌نویسد. هارد خواب را بیدار نمی‌کند.
- **برنامه** با کاربر عادی اجرا می‌شود، این داده را تحلیل می‌کند و نمایش می‌دهد. کد تحلیل با افزونه‌ی GNOME مشترک است،
  پس هر دو همیشه یک نتیجه نشان می‌دهند.
- **درخواست‌ها** مثل «به‌روزرسانی فوری» یا «شروع خودآزمایی» از طریق یک صف کوچک به سرویس می‌رسند که فقط کاربران همان
  کامپیوتر می‌توانند در آن بنویسند (در لینوکس فقط اعضای گروه `sudo`).

## حریم خصوصی و امنیت

- **فقط خواندن.** Disk Guardian فقط اطلاعات دیسک‌ها را می‌خواند. تنها کاری که از دیسک می‌خواهد خودآزمایی SMART است، آن هم
  فقط وقتی شما شروعش کنید؛ تست داخل خود دیسک اجرا می‌شود.
- **بدون ارسال اطلاعات.** حساب کاربری، آمارگیری و تبلیغات ندارد. تنها ارتباط اینترنتی، بررسی به‌روزرسانی است که فایل
  [`updates.json`](../../updates.json) را از همین مخزن می‌خواند و در **تنظیمات ← به‌روزرسانی‌ها** خاموش‌شدنی است.
- **به‌روزرسانی تأییدشده.** هر نسخه یک `SHA256SUMS.txt` امضاشده با کلید Ed25519 پروژه دارد و برنامه فقط وقتی به‌روزرسانی را
  نصب می‌کند که هم امضا و هم هش فایل درست باشد.

## خط فرمان (لینوکس)

</div>

```bash
sudo dg-top                           # فعالیت زنده‌ی هر دیسک و هر پردازه، به سبک htop
journalctl -u disk-guardian -f        # دنبال کردن لاگ سرویس
sudo disk-guardian --once             # خواندن یک‌باره‌ی همه‌ی دیسک‌ها و نمایش JSON خام
sudo systemctl restart disk-guardian  # اعمال تغییرات /etc/diskguardian/collector.conf
```

<div dir="rtl">

همه‌ی تنظیمات سرویس در [راهنمای توسعه ← Collector settings](../DEVELOPMENT.md#collector-settings-linux) آمده است.

<a id="faq"></a>
## پرسش‌های رایج

<details>
<summary><b>امتیاز سلامت چقدر قابل اعتماد است؟</b></summary>

بازتاب چیزی است که خود دیسک گزارش می‌دهد: سکتورهای جایگزین‌شده و در انتظار، خطاهای رسانه و CRC، شکست خودآزمایی و برای SSD
عمر باقی‌مانده. این‌ها بیشتر خرابی‌های تدریجی را زود نشان می‌دهند. خرابی ناگهانی (مثلاً از کار افتادن کنترلر) همچنان ممکن است
بدون هشدار رخ دهد، پس از داده‌های مهم نسخه‌ی پشتیبان داشته باشید.
</details>

<details>
<summary><b>جلوی خواب رفتن هارد را می‌گیرد؟</b></summary>

نه. هاردهای در حال خواب نادیده گرفته می‌شوند و وقتی خودشان بیدار شدند دوباره خوانده می‌شوند. تنها استثنا دیسکی است که تا
حالا اصلاً خوانده نشده: یک بار بیدار می‌شود تا خالی نماند (`wake_for_first_scan`، قابل خاموش کردن). دمای SSD و NVMe از
سنسورهای کرنل خوانده می‌شود و هیچ فعالیتی روی دیسک ایجاد نمی‌کند.
</details>

<details>
<summary><b>چرا یک دیسک وضعیت «نامشخص» دارد؟</b></summary>

آن دیسک اطلاعات SMART نمی‌دهد. این برای دیسک‌های ماشین مجازی و بعضی مبدل‌های USB معمول است.
دیسک‌های پشت کارت RAID سخت‌افزاری جداگانه نمایش داده می‌شوند؛ در ویندوز این کار به ابزار خود کارت نیاز دارد:
HPE ssacli یا Broadcom StorCLI / Dell PERCCLI.
</details>

<details>
<summary><b>به‌روزرسانی چطور کار می‌کند؟</b></summary>

برنامه هنگام اجرا و هر چند ساعت یک بار نسخه‌ی جدید را بررسی می‌کند. اگر نسخه‌ی جدید باشد بنری نشان می‌دهد و دکمه‌ی
**دانلود و نصب** با یک بار تأیید مدیر سیستم آن را نصب می‌کند. بررسی خودکار را می‌توانید در **تنظیمات ← به‌روزرسانی‌ها**
خاموش کنید. در لینوکس و مک دستور نصب بالا هم دوباره کار می‌کند.
</details>

<details>
<summary><b>بررسی به‌روزرسانی خطا می‌دهد («Connection was reset»)</b></summary>

برنامه فایل [`updates.json`](../../updates.json) را از GitHub می‌گیرد. اگر نشد، سراغ آینه‌ها می‌رود: jsDelivr
(نشانی‌های `cdn`، `fastly` و `gcore`) و API گیت‌هاب. از نسخه‌ی ۱.۵.۴ به بعد، برنامه از پراکسی تنظیم‌شده در سیستم هم
استفاده می‌کند (تنظیمات اینترنت ویندوز، تنظیمات شبکه‌ی مک، تنظیمات پراکسی GNOME)؛ همان پراکسی‌ای که مرورگر از آن
استفاده می‌کند. به این ترتیب VPNهایی که به‌صورت پراکسی سیستم کار می‌کنند، برای به‌روزرسانی هم کار می‌کنند.

اگر هیچ‌کدام از این راه‌ها جواب ندهد، یعنی شبکه همه را مسدود کرده یا VPN فقط داخل مرورگر کار می‌کند. پراکسی سیستم
یا حالت TUN را در VPN روشن کنید، یا نسخه‌ی جدید را از [صفحه‌ی انتشارها](https://github.com/astatinestudio/disk-guardian/releases/latest)
دانلود کنید و روی نسخه‌ی قبلی نصب کنید. تنظیمات و تاریخچه حفظ می‌شوند.

نسخه‌های ۱.۵.۳ و قدیمی‌تر از پراکسی سیستم استفاده نمی‌کنند. اگر بررسی در آن‌ها خطا می‌دهد، نسخه‌ی جدید را یک بار
دستی نصب کنید.
</details>

<details>
<summary><b>چطور حذفش کنم؟</b></summary>

- **ویندوز:** Settings ← Apps ← Disk Guardian ← Uninstall.
- **مک:** دستور `sudo "/Applications/Disk Guardian.app/Contents/MacOS/disk-guardian" --uninstall-service` و بعد انتقال برنامه به سطل زباله.
- **لینوکس:** `sudo apt remove disk-guardian`، یا `sudo apt purge disk-guardian` برای حذف تاریخچه و تنظیمات.
</details>

<details>
<summary><b>چه چیزهایی هنوز پشتیبانی نمی‌شود؟</b></summary>

Storage Spaces ویندوز و LVM RAID لینوکس (دیسک‌هایشان نمایش داده می‌شود، خود آرایه نه) و لینوکس ARM ۳۲ بیتی. افزونه‌ی پنل به GNOME 45 یا جدیدتر
نیاز دارد؛ در محیط‌های دیگر آیکون کنار ساعت و ویجت شناور در دسترس است.
</details>

<a id="changelog"></a>
## تغییرات

### ۱.۶.۱

- **RAID**: آرایه‌ها و دیسک‌های داخل آن‌ها شناسایی می‌شوند و هر دیسک مثل یک دیسک معمولی سلامت خودش را دارد.
  - *لینوکس*، SMART کامل از پشت کارت: HP / HPE Smart Array (مثل P440ar)، LSI / Broadcom MegaRAID و
    Dell PERC، 3ware، Areca، Adaptec و دیسک‌هایی که کارت‌های دیگر پنهان می‌کنند (smartpqi، mpt3sas).
  - *ویندوز*، با ابزار خود کارت در صورت نصب بودن: HPE ssacli، Broadcom StorCLI / Dell PERCCLI
    (وضعیت، هشدار SMART کارت، دما، خطاهای رسانه، عمر SSD). Areca و Adaptec از طریق smartctl.
    اگر ابزار نصب نباشد، صفحه‌ی آرایه می‌گوید کدام را نصب کنید.
  - *RAID نرم‌افزاری* در لینوکس: آرایه‌های md (mdadm) و استخرهای ZFS، با سطح، وضعیت و وضعیت هر دیسک.
  - صفحه‌ی آرایه دیسک‌هایش را با سلامت هرکدام نشان می‌دهد. خرابی یک دیسک در RAID 0 کل آرایه را بحرانی می‌کند
    (نسخه‌ی پشتیبانی نگه نمی‌دارد)؛ آرایه‌های دارای افزونگی (RAID 1، 5، 6، 10، mirror، raidz) تخریب‌شده می‌شوند.
- طراحی تازه‌ی کارت‌های آزمایش فلش و پنجره‌ی تأیید.

### ۱.۶.۰

- **فلش و کارت حافظه**: آزمایش‌های جدید برای درایوهایی که SMART ندارند.
  - *بررسی سریع* (چند ثانیه): در سراسر درایو بلوک‌های آزمایشی می‌نویسد و دوباره می‌خواند، پس ظرفیت جعلی را حتی روی
    درایو خالی پیدا می‌کند. محتوای قبلی اول ذخیره و بعد برگردانده می‌شود.
  - *تعمیر*: فلش جعلی به ظرفیت واقعی‌اش محدود می‌شود (یک پارتیشن جدید) تا دیگر داده از دست ندهد.
  - *آزمایش ظرفیت*: فضای خالی را پر می‌کند، دوباره می‌خواند و ظرفیت جعلی و حافظه‌ای را که داده از دست می‌دهد پیدا
    می‌کند. فایل‌های شما تغییر نمی‌کنند. کش سریع درایو و سرعت نوشتن بعد از کش را هم نشان می‌دهد.
  - *آزمایش سرعت*: خواندن و نوشتن پیوسته و تصادفی ۴ کیلوبایتی و کلاس‌های سرعت SD کارت بر اساس سرعت بعد از کش
    (Class 10، U1/U3، V30، A1/A2).
- تست خواندن نقشه‌ی سرعت کل درایو را می‌کشد و بخش‌های کند را می‌شمارد.
- هشدار برای درایو قفل‌شده در برابر نوشتن، شناسه‌ی USB که با برند نمی‌خواند یا ثبت‌نشده است و درایوی که از
  آزمایش‌های قبلی کندتر شده.
- هر درایو تاریخچه‌ی آزمایش‌ها، حجم نوشته‌شده روی این کامپیوتر و دفعات اتصالش را نگه می‌دارد.
- کارت SD در کارت‌خوان داخلی به‌عنوان کارت حافظه شناخته می‌شود. درایوهای بدون SMART دیگر تب SMART ندارند.
- رفع اشکال: خطاهای دیسک یک فلش ممکن بود روی فلش دیگری که بعداً همان شماره‌ی دیسک را گرفته بود نشان داده شود.

### ۱.۵.۴

- **به‌روزرسانی روی شبکه‌های بیشتر**: برنامه برای بررسی و دانلود به‌روزرسانی از پراکسی سیستم (همان که مرورگر و VPN
  استفاده می‌کنند) و آینه‌های بیشتر (jsDelivr و API گیت‌هاب) استفاده می‌کند.
- اگر باز هم به‌روزرسانی در دسترس نباشد، برنامه راه‌حل را می‌گوید و لینک صفحه‌ی دانلود را نشان می‌دهد.

### ۱.۵.۳

- **سلامت فقط از SMART**: امتیاز سلامت حالا فقط از اطلاعات SMART خود دیسک گرفته می‌شود، مثل نرم‌افزارهای تخصصی دیسک.
- **مشکلات دیگر، جداگانه**: خطای CRC کابل، گزارش خطای ویندوز، فایل‌سیستمی که نیاز به تعمیر دارد و دمای بالا در بخش
  «مشکلات دیگر» نمایش داده می‌شوند و دیگر امتیاز را کم نمی‌کنند.
- خطای CRC در دیسک‌های USB حالا به کابل و پورت USB اشاره می‌کند، نه کابل SATA.

### ۱.۵.۲

- **صفحه‌ی کارایی**: سرعت لحظه‌ای خواندن / نوشتن و فعالیت دیسک با دو نمودار زنده، به‌همراه مجموع و میانگین داده‌ی
  خوانده و نوشته‌شده و سرعت انتقال فعلی، میانگین و بیشینه.
- **هشدارهای پیشرفته**: جدولی از رویدادها و واکنش‌ها. برای هر رویداد (احتمال خرابی، سلامت کمتر از حد، دمای هشدار
  یا بحرانی، خطاهای جدید دیسک، کمبود فضای خالی، پایان خودآزمایی، وصل یا جدا شدن دیسک) اعلان، صدا و / یا ایمیل را
  انتخاب کنید و تعیین کنید تا وقتی مشکل ادامه دارد، هشدار تکرار شود یا نه.
- **هشدار با ایمیل**: هر سرور SMTP، چند گیرنده با CC و BCC، دکمه‌ی ارسال آزمایشی و ایمیل وضعیت روزانه‌ی اختیاری.
  رمز عبور فقط روی همین کامپیوتر و به‌صورت رمزشده نگه داشته می‌شود.
- **محدوده‌ی دما از خود دیسک**: به‌طور پیش‌فرض هر دیسک با دمای هشدار و بحرانی‌ای که خودش اعلام می‌کند سنجیده می‌شود؛
  برای دیسک‌هایی که محدوده‌ای اعلام نمی‌کنند، محدوده‌ی نوع دیسک به کار می‌رود.
- **آیکن کنار ساعت**: حالت تازه‌ی «همه‌ی دیسک‌ها» دمای همه را با هم نشان می‌دهد و آیکن طوری بازطراحی شده که در هر
  اندازه‌ای خوانا باشد.
- **ویجت شناور**: یک یا چند دیسک را انتخاب کنید؛ هر کدام با سلامت، دما و سرعت زنده‌ی خواندن / نوشتن.
- **File Explorer**: هر درایو تصویر خودش را دارد: دیسک سیستم، دیسک داخلی، دیسک USB خارجی، فلش یا دیسک SAS.
- آیکن جدید برنامه.
- **رفع مشکل**: به‌روزرسانی از داخل برنامه گاهی نصب نمی‌شد.

### ۱.۵.۱

- **ویندوز**: دیسک‌ها در چند ثانیه شناسایی می‌شوند، نه ۳۰ تا ۴۰ ثانیه.
- **ویندوز**: دیسک‌های NVMe پشت کنترلر Intel RST / VMD از طریق درایور ذخیره‌سازی ویندوز خوانده می‌شوند و دیگر
  «در حالت خواب» نشان داده نمی‌شوند.
- طراحی تازه‌ی پنجره‌ی اصلی با نمای داشبورد و پوسته‌ی روشن / تیره / خودکار.

### ۱.۵.۰

- نخستین نسخه‌ی عمومی: امتیاز سلامت SMART، دمای زنده، هشدارها و خودآزمایی برای همه‌ی دیسک‌ها روی ویندوز
  (x64، x86، ARM64)، مک (Apple silicon، اینتل) و لینوکس (deb، rpm، AppImage؛ x64 و ARM64)، به ۱۹ زبان و با
  به‌روزرسانی خودکار امضاشده.

یادداشت کامل هر نسخه در [صفحه‌ی انتشارها](https://github.com/astatinestudio/disk-guardian/releases) است.

## مشارکت

گزارش اشکال و پیشنهادها را در [Issues](https://github.com/astatinestudio/disk-guardian/issues) ثبت کنید. Pull request هم
خوش‌آمد است؛ برای ساخت، آزمون و ساختار پروژه [راهنمای توسعه](../DEVELOPMENT.md) را ببینید.

**ترجمه‌ها** در [`extension/lib/locales/`](../../extension/lib/locales) هستند، برای هر زبان یک فایل. بهبود ترجمه‌ها توسط
اهل زبان به‌خصوص ارزشمند است. دستور `node desktop/scripts/check-locales.mjs` بررسی می‌کند که چیزی جا نیفتاده باشد.

## سپاسگزاری

- [smartmontools](https://github.com/smartmontools/smartmontools) با مجوز GPL-2.0: فایل `smartctl` بدون تغییر و به‌صورت برنامه‌ی جداگانه همراه می‌شود.
- [Tauri](https://tauri.app) با مجوز MIT / Apache-2.0: چارچوب ساخت برنامه برای همه‌ی سیستم‌عامل‌ها.
- [Material Symbols](https://fonts.google.com/icons) با مجوز Apache-2.0: آیکون‌ها.
- [وزیرمتن](https://github.com/rastikerdar/vazirmatn) با مجوز SIL Open Font License 1.1: فونت فارسی و عربی.

> [!IMPORTANT]
> Disk Guardian همان‌طور که هست و بدون هیچ ضمانتی ارائه می‌شود. امتیاز سلامت یک تخمین است، نه تضمین:
> همیشه از داده‌های مهم خود نسخه‌ی پشتیبان داشته باشید.

</div>

---

<div align="center">
<sub>ساخته‌ی <b>Reza Ardi</b> · تاریخ ساخت ۲۴ آبان ۱۴۰۵ · آخرین به‌روزرسانی ۱۷ آذر ۱۴۰۵<br>منتشرشده با <a href="../../LICENSE">مجوز GNU GPL نسخه‌ی ۳</a></sub>
</div>
