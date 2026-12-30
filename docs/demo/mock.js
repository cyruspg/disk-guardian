/* Live demo: stands in for the Tauri backend of Disk Guardian.
 * The interface next to it (demo/ui, built by desktop/scripts/build-demo.mjs) is the app's own; the
 * drives, their values and the activity below are made up. Nothing is read from this computer. */
(() => {
'use strict';
const GB = 1e9, TB = 1e12, DAY = 86400;
const now = () => Math.floor(Date.now() / 1000);
const params = new URLSearchParams(location.search);
const T0 = now();

/** The same numbers on every visit. */
function rng(seed) {
    let a = seed;
    return () => {
        a = (a + 0x6D2B79F5) | 0;
        let t = Math.imul(a ^ (a >>> 15), 1 | a);
        t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
}
const iso = t => {
    const d = new Date(t * 1000);
    return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
};

// ------------------------------------------------------------------ building blocks

function temps(seed, base, swing) {
    const r = rng(seed), out = [];
    let drift = 0;
    for (let i = 288; i >= 0; i--) {
        drift = drift * 0.94 + (r() - 0.5) * 1.5;
        const load = Math.max(0, Math.sin((288 - i) / 288 * Math.PI * 3.2 - 0.9));
        out.push([T0 - i * 300, Math.round(base + load * swing + drift)]);
    }
    return out;
}

function usage(seed, perDay, hours) {
    const r = rng(seed), days = [];
    for (let i = 13; i >= 0; i--)
        days.push({date: iso(T0 - i * DAY), hours: Math.max(1, Math.round(hours * (0.55 + r() * 0.7))), written: Math.round(perDay * (0.35 + r() * 1.3))});
    const today = days[days.length - 1];
    return {days, today_hours: today.hours, today_written: today.written};
}

function drive(o) {
    const t = o.temps ?? [], v = t.map(p => p[1]);
    const vols = (o.volumes ?? []).map(([letter, label, fs, size, free]) => ({letter, label, fs, size, free, health: 'Healthy', locked: false, end: size}));
    const first = vols[0];
    return {
        key: o.key, name: `/dev/sd${'abcdef'[o.number]}`, path: `/dev/sd${'abcdef'[o.number]}`, dev_type: o.type, kind: o.kind, media: o.media,
        raw: o.raw, identify: null, last_request: null,
        smart: {error: null, error_detail: null, scanning: false, standby: false},
        smart_checked: T0 - 40, smart_updated: T0 - 40, smart_since: o.kind === 'flash' ? null : T0 - 420 * DAY,
        temperature: v.length ? {current: v[v.length - 1], history: t, min_24h: Math.min(...v), max_24h: Math.max(...v), source: 'smart', standby: false, updated: T0}
            : {current: null, history: [], min_24h: null, max_24h: null, source: null, standby: false, updated: null},
        usage: o.usage ?? {days: [], today_hours: null, today_written: null},
        flash_usage: o.flash_usage ?? null, flash_tests: o.tests ?? {}, test_log: o.log ?? [],
        read_test: o.read_test ?? null, read_test_supported: true,
        repair: {areas: o.bad ?? 0, smart: 0, size: o.size, blocked: o.system ? 'system' : null, wipe_blocked: o.system ? 'system' : null},
        erase: o.erase ? {blocked: o.system ? 'system' : null, methods: o.erase, size: o.size} : null,
        lock: {blocked: null, fs: ['ntfs', 'exfat'], locks: [], size: o.size, tcg: null},
        bench_volume: first ? {enough: first.free > 6 * GB, free: first.free, root: `${first.letter}\\`, size: first.size, sustain: Math.round(first.free / 2)} : null,
        test_volume: first ? {free: first.free, root: `${first.letter}\\`, size: first.size} : null,
        windows: {
            number: o.number, model: o.model, serial: o.key, size: o.size, media: o.media, bus_type: o.bus, removable: o.kind === 'flash', status: 'Online',
            health: 'Healthy', writable: true, volumes: vols, events: {bad_blocks: o.events ?? 0, controller: 0, paging: 0, retried: 0},
            hw: {number: o.number, interface: o.bus, link_speed: o.pcie ?? null, link_width: o.pcie ? 4 : null, max_link_speed: o.pcie ?? null, max_link_width: o.pcie ? 4 : null, media: 'Fixed hard disk media'},
        },
    };
}

const attr = (id, name, value, worst, thresh, raw, prefailure = false, when_failed = '') =>
    ({id, name, value, worst, thresh, when_failed, flags: {value: prefailure ? 51 : 50, prefailure}, raw: {value: raw, string: String(raw)}});
const bytesCap = b => ({blocks: Math.round(b / 512), bytes: b});

function nvmeRaw(model, serial, fw, size, o) {
    return {
        smartctl: {version: [7, 5], exit_status: 0}, device: {name: '/dev/sda', info_name: '/dev/sda', type: 'nvme', protocol: 'NVMe'},
        model_name: model, serial_number: serial, firmware_version: fw, nvme_total_capacity: size, user_capacity: bytesCap(size), logical_block_size: 512,
        nvme_version: {string: '2.0', value: 131072}, smart_support: {available: true, enabled: true}, smart_status: {passed: true, nvme: {value: 0}},
        nvme_smart_health_information_log: {
            critical_warning: 0, temperature: o.temp, available_spare: 100, available_spare_threshold: 10, percentage_used: o.used,
            data_units_read: Math.round(o.read / 512000), data_units_written: Math.round(o.written / 512000), host_reads: 912345678, host_writes: 734512345,
            controller_busy_time: 3120, power_cycles: o.cycles, power_on_hours: o.poh, unsafe_shutdowns: 21, media_errors: 0, num_err_log_entries: 0,
            warning_temp_time: 0, critical_comp_time: 0, temperature_sensors: [o.temp, o.temp + 6],
        },
        nvme_warning_composite_temperature: 82, nvme_critical_composite_temperature: 85,
        temperature: {current: o.temp}, power_cycle_count: o.cycles, power_on_time: {hours: o.poh},
        nvme_self_test_log: {current_self_test_operation: {value: 0, string: 'No self-test in progress'}, table: [
            {self_test_code: {value: 2, string: 'Extended'}, self_test_result: {value: 0, string: 'Completed without error'}, power_on_hours: o.poh - 90},
            {self_test_code: {value: 1, string: 'Short'}, self_test_result: {value: 0, string: 'Completed without error'}, power_on_hours: o.poh - 410}]},
    };
}

function ataRaw(model, family, serial, fw, size, rpm, attrs, o) {
    return {
        smartctl: {version: [7, 5], exit_status: 0, messages: []}, device: {name: '/dev/sdb', info_name: '/dev/sdb [SAT]', type: 'sat', protocol: 'ATA'},
        model_family: family, model_name: model, serial_number: serial, firmware_version: fw, user_capacity: bytesCap(size), logical_block_size: 512,
        rotation_rate: rpm, form_factor: {name: rpm ? '3.5 inches' : '2.5 inches'}, sata_version: {string: 'SATA 3.3', value: 511},
        interface_speed: {max: {string: '6.0 Gb/s'}, current: {string: '6.0 Gb/s'}},
        smart_support: {available: true, enabled: true}, smart_status: {passed: true},
        ata_smart_data: {self_test: {status: {value: 0, string: 'completed without error', passed: true}}},
        ata_smart_attributes: {revision: 1, table: attrs},
        power_on_time: {hours: o.poh}, power_cycle_count: o.cycles, temperature: {current: o.temp},
        ata_smart_error_log: {summary: {revision: 1, count: o.log ?? 0}},
        ata_smart_self_test_log: {standard: {revision: 1, count: o.tests.length, table: o.tests.map(([type, passed, hours]) => (
            {type: {value: type === 'Short offline' ? 1 : 2, string: type}, status: {value: passed ? 0 : 121, string: passed ? 'Completed without error' : 'Completed: read failure', passed}, lifetime_hours: hours}))}},
        ata_device_statistics: {pages: [
            {number: 1, name: 'General Statistics', table: [
                {offset: 24, name: 'Logical Sectors Written', size: 6, value: Math.round(o.written / 512), flags: {value: 192, valid: true}},
                {offset: 40, name: 'Logical Sectors Read', size: 6, value: Math.round(o.read / 512), flags: {value: 192, valid: true}}]},
            ...(o.used === undefined ? [] : [{number: 7, name: 'Solid State Device Statistics', table: [
                {offset: 8, name: 'Percentage Used Endurance Indicator', size: 1, value: o.used, flags: {value: 192, valid: true}}]}])]},
    };
}

/** Surface map: speed of every cell, slower towards the inner tracks; -1 = unreadable. */
function surfaceMap(n, fast, slow, seed, weak, bad) {
    const r = rng(seed);
    return Array.from({length: n}, (_, i) => {
        const x = i / n;
        if (bad.some(b => Math.abs(b - x) < 0.5 / n))
            return -1;
        const near = weak.some(b => Math.abs(b - x) < 0.012);
        return Math.round((fast + (slow - fast) * x ** 1.4) * (near && r() > 0.35 ? 0.2 + r() * 0.4 : 0.94 + r() * 0.1) * 10) / 10;
    });
}

const bench = (at, volume, temp, s8, s1, r32, r1, copy) => {
    const v = ([r, w], us, block) => ({read: {mbps: r, iops: Math.round(r * 1e6 / block), us, p99: us * 1.9}, write: {mbps: w, iops: Math.round(w * 1e6 / block), us: us * 0.8, p99: us * 2.2}});
    return {
        test: {type: 'bench', running: false, aborted: false, progress: 100, phase: null, live: null, runs: 3, secs: 3, seconds: 82, size: 2 ** 30, started: at - 82, finished: at,
            volume, temp_start: temp - 11, temp_max: temp, written: 6e10,
            results: {seq_q8: v(s8, 1150, 2 ** 20), seq_q1: v(s1, 260, 2 ** 20), rnd_q32: v(r32, 110, 4096), rnd_q1: v(r1, 52, 4096)},
            copy: {files: 1500, files_s: copy[2], large: copy[0], large_size: 2 ** 30, small: copy[1]}},
        log: {type: 'bench', at, runs: 3, seq_q8: s8, seq_q1: s1, rnd_q32: r32, rnd_q1: r1, temp},
    };
};

// ------------------------------------------------------------------ the sample drives

const b1 = bench(T0 - 2 * DAY, 'C:\\', 63, [7402.6, 6851.2], [4120.4, 5630.9], [912.7, 688.1], [84.6, 241.3], [2310.5, 141.7, 3240]);
const b0 = bench(T0 - 31 * DAY, 'C:\\', 61, [7388.1, 6870.4], [4098.8, 5588.2], [920.3, 691.4], [83.9, 238.8], [2298.0, 139.2, 3190]);
const map = surfaceMap(800, 212, 104, 7, [0.31, 0.62, 0.63], [0.3125, 0.6225, 0.625]);
const HDD = 2000398934016;
/** A surface test that is under way while the visitor looks at it. */
const scan = {type: 'read', mode: 'read', running: true, aborted: false, phase: 'read', error: null, total: HDD, from: 0, to: HDD, slow: 9, started: T0 - 9000};
const BAD = [[0.3125, 4096], [0.6225, 16384], [0.625, 8192]];
function advance() {
    const p = 0.68 + ((Date.now() / 1000 - T0) / 2400) % 0.3, cells = map.map((v, i) => (i / map.length < p ? v : null));
    // the bars on the disk's page: the slowest of eight blocks each, -1 if one was unreadable
    const bars = Array.from({length: 100}, (_, i) => cells.slice(i * 8, i * 8 + 8)).map(c => (c.includes(-1) ? -1 : c.includes(null) ? null : Math.min(...c)));
    const bad = BAD.filter(([at]) => at < p).map(([at, len]) => [Math.round(HDD * at / 4096) * 4096, len]);
    Object.assign(scan, {progress: p * 100, done: Math.round(HDD * p), avg_mbps: 168.2 - p * 12, left: Math.round((1 - p) * 13260), map: bars, blocks: cells, bad, errors: bad.length});
}
advance();

const DISKS = [
    drive({
        key: 'DEMO-NVME-0001', number: 0, type: 'nvme', kind: 'nvme', media: 'ssd', bus: 'NVMe', model: 'Samsung SSD 990 PRO 2TB', size: 2000398934016, system: true, pcie: 4,
        temps: temps(11, 43, 9), usage: usage(21, 62 * GB, 11), erase: ['block', 'crypto'],
        volumes: [['C:', 'Windows', 'NTFS', 1.2 * TB, 412 * GB], ['D:', 'Projects', 'NTFS', 0.79 * TB, 301 * GB]],
        tests: {bench: b1.test}, log: [b0.log, b1.log],
        raw: nvmeRaw('Samsung SSD 990 PRO 2TB', 'DEMO-NVME-0001', '4B2QJXD7', 2000398934016, {temp: 46, used: 3, read: 61 * TB, written: 38 * TB, cycles: 612, poh: 5480}),
    }),
    drive({
        key: 'DEMO-HDD-0002', number: 1, type: 'sat', kind: 'hdd', media: 'hdd', bus: 'SATA', model: 'WDC WD20EZRZ-00Z5HB0', size: HDD,
        temps: temps(12, 41, 6), usage: usage(22, 9 * GB, 9), events: 6, bad: 3,
        volumes: [['E:', 'Archive', 'NTFS', HDD - 1e8, 236 * GB]],
        read_test: scan,
        raw: ataRaw('WDC WD20EZRZ-00Z5HB0', 'Western Digital Blue', 'DEMO-HDD-0002', '80.00A80', HDD, 5400, [
            attr(1, 'Raw_Read_Error_Rate', 200, 199, 51, 46, true), attr(3, 'Spin_Up_Time', 176, 171, 21, 4166, true), attr(4, 'Start_Stop_Count', 97, 97, 0, 3180),
            attr(5, 'Reallocated_Sector_Ct', 188, 188, 140, 96, true), attr(7, 'Seek_Error_Rate', 200, 200, 0, 0), attr(9, 'Power_On_Hours', 48, 48, 0, 38420),
            attr(10, 'Spin_Retry_Count', 100, 100, 0, 0), attr(12, 'Power_Cycle_Count', 98, 98, 0, 2790), attr(192, 'Power-Off_Retract_Count', 200, 200, 0, 88),
            attr(193, 'Load_Cycle_Count', 141, 141, 0, 178211), attr(194, 'Temperature_Celsius', 104, 92, 0, 43), attr(196, 'Reallocated_Event_Count', 178, 178, 0, 22),
            attr(197, 'Current_Pending_Sector', 200, 199, 0, 11), attr(198, 'Offline_Uncorrectable', 200, 200, 0, 0), attr(199, 'UDMA_CRC_Error_Count', 200, 200, 0, 0),
        ], {poh: 38420, cycles: 2790, temp: 43, written: 21 * TB, read: 74 * TB, log: 4, tests: [['Short offline', true, 38290], ['Extended offline', true, 36120]]}),
    }),
    drive({
        key: 'DEMO-SSD-0003', number: 2, type: 'sat', kind: 'ssd', media: 'ssd', bus: 'SATA', model: 'Samsung SSD 870 EVO 1TB', size: 1000204886016,
        temps: temps(13, 32, 5), usage: usage(23, 24 * GB, 10),
        volumes: [['F:', 'Games', 'NTFS', 1000 * GB, 187 * GB]],
        raw: ataRaw('Samsung SSD 870 EVO 1TB', 'Samsung based SSDs', 'DEMO-SSD-0003', 'SVT03B6Q', 1000204886016, 0, [
            attr(5, 'Reallocated_Sector_Ct', 99, 99, 10, 4, true), attr(9, 'Power_On_Hours', 96, 96, 0, 17204), attr(12, 'Power_Cycle_Count', 98, 98, 0, 1840),
            attr(177, 'Wear_Leveling_Count', 86, 86, 0, 214, true), attr(179, 'Used_Rsvd_Blk_Cnt_Tot', 99, 99, 10, 4, true), attr(187, 'Reported_Uncorrect', 100, 100, 0, 0),
            attr(190, 'Airflow_Temperature_Cel', 66, 49, 0, 34), attr(199, 'CRC_Error_Count', 100, 100, 0, 0), attr(241, 'Total_LBAs_Written', 99, 99, 0, Math.round(212 * TB / 512)),
        ], {poh: 17204, cycles: 1840, temp: 34, written: 212 * TB, read: 164 * TB, used: 14, tests: [['Short offline', true, 17150]]}),
    }),
    drive({
        key: 'DEMO-HDD-0004', number: 3, type: 'sat', kind: 'hdd', media: 'hdd', bus: 'SATA', model: 'ST8000VN004-3CP101', size: 8001563222016,
        temps: temps(14, 36, 4), usage: usage(24, 41 * GB, 20),
        volumes: [['G:', 'Backup', 'NTFS', 8.0 * TB, 3.1 * TB]],
        raw: ataRaw('ST8000VN004-3CP101', 'Seagate IronWolf', 'DEMO-HDD-0004', 'SC60', 8001563222016, 7200, [
            attr(3, 'Spin_Up_Time', 87, 85, 0, 0, true), attr(4, 'Start_Stop_Count', 100, 100, 20, 214), attr(5, 'Reallocated_Sector_Ct', 100, 100, 10, 0, true),
            attr(9, 'Power_On_Hours', 88, 88, 0, 10966), attr(10, 'Spin_Retry_Count', 100, 100, 97, 0, true), attr(12, 'Power_Cycle_Count', 100, 100, 20, 210),
            attr(187, 'Reported_Uncorrect', 100, 100, 0, 0), attr(194, 'Temperature_Celsius', 37, 46, 0, 37), attr(197, 'Current_Pending_Sector', 100, 100, 0, 0),
            attr(198, 'Offline_Uncorrectable', 100, 100, 0, 0), attr(199, 'UDMA_CRC_Error_Count', 200, 200, 0, 0),
        ], {poh: 10966, cycles: 210, temp: 37, written: 96 * TB, read: 143 * TB, tests: [['Extended offline', true, 10800]]}),
    }),
    drive({
        key: 'DEMO-USB-0005', number: 4, type: 'scsi', kind: 'flash', media: null, bus: 'USB', model: 'SanDisk Ultra USB 3.0', size: 61530439680,
        volumes: [['H:', 'USB STICK', 'exFAT', 61526114304, 44 * GB]],
        flash_usage: {connections: 14, counted_since: T0 - 90 * DAY, first_seen: T0 - 90 * DAY, last_seen: T0, read: 82 * GB, written: 31 * GB},
        raw: {smartctl: {version: [7, 5], exit_status: 4}, device: {name: '/dev/sde', info_name: '/dev/sde', type: 'scsi', protocol: 'SCSI'},
            scsi_vendor: 'SanDisk', scsi_product: 'Ultra USB 3.0', scsi_revision: '1.00', user_capacity: bytesCap(61530439680), logical_block_size: 512},
    }),
];

/** One line a day for the last 14 months, the way the service records it. */
function historyOf(key) {
    const d = DISKS.find(x => x.key === key), raw = d?.raw;
    const N = 420, r = rng(key.length * 31 + key.charCodeAt(key.length - 1)), out = [];
    if (!raw || d.kind === 'flash')
        return '';
    const poh = raw.power_on_time.hours, mid = d.temperature.current;
    // growing errors of the failing disk: [days ago, reallocated, pending, uncorrectable]
    const STEPS = [[400, 0, 0, 0], [231, 8, 0, 0], [164, 24, 1, 0], [97, 48, 3, 0], [58, 72, 6, 0], [22, 88, 8, 0], [6, 96, 11, 0]];
    for (let i = N; i >= 1; i--) {
        const f = 1 - i / N, line = {t: T0 - i * DAY, d: iso(T0 - i * DAY), ok: true, poh: Math.round(poh - i * 10.5)};
        const season = Math.sin((T0 / DAY - i) / 365 * 2 * Math.PI) * 3, lo = Math.round(mid - 5 + season + r() * 2);
        line.temp = [lo, lo + 8 + Math.round(r() * 5)];
        if (raw.nvme_smart_health_information_log) {
            const n = raw.nvme_smart_health_information_log;
            const units = Math.round(n.data_units_written * (0.33 + 0.67 * f));
            line.written = units * 512000;
            line.nvme = {critical_warning: 0, available_spare: 100, available_spare_threshold: 10, percentage_used: Math.floor(n.percentage_used * (0.3 + 0.7 * f) + 0.3), data_units_written: units, media_errors: 0};
        } else {
            const w = raw.ata_device_statistics.pages[0].table[0].value * 512;
            line.written = Math.round(w * (0.66 + 0.34 * f));
            line.ata = Object.fromEntries(raw.ata_smart_attributes.table.map(a => [a.id, [a.value, a.raw.value]]));
            if (key === 'DEMO-HDD-0002') {
                const s = STEPS.filter(x => x[0] >= i).pop() ?? STEPS[0];
                line.ata[5] = [200 - Math.round(s[1] / 8), s[1]];
                line.ata[197] = [200, s[2]];
                line.ata[198] = [200, s[3]];
            }
            if (key === 'DEMO-SSD-0003') {
                line.used = Math.round(9 + 5 * f);
                line.ata[5] = [i > 140 ? 100 : 99, i > 140 ? 0 : i > 50 ? 2 : 4];
            }
        }
        out.push(JSON.stringify(line));
    }
    return out.join('\n');
}

// ------------------------------------------------------------------ live activity

const LOAD = {0: [260e6, 120e6, 38], 1: [38e6, 6e6, 46], 2: [90e6, 22e6, 17], 3: [130e6, 64e6, 55], 4: [0, 0, 0]};
const io = {};
let lastIo = Date.now() - 1000;
function step(dt, t) {
    for (const [id, [r, w, busy]] of Object.entries(LOAD)) {
        const k = Number(id) * 1.7, wave = x => Math.max(0.03, 0.5 + 0.38 * Math.sin(t / 7 + k + x) + 0.22 * Math.sin(t / 2.3 + k * 2 + x) + (Math.random() - 0.5) * 0.2);
        const c = io[id] ??= {r: (5 + k) * TB, w: (3 + k) * TB, busy: 1e6};
        c.r += r * wave(0) * dt;
        c.w += w * wave(2) * dt;
        c.busy += Math.min(1, busy / 100 * wave(1) * 1.4) * dt * 1000;
    }
}

const listeners = {};
const emit = (event, payload) => (listeners[event] ?? []).forEach(f => f({event, payload}));

let theme = params.get('theme');
const settings = {
    language: params.get('lang') ?? 'en', 'temp-unit': 'C', 'disk-aliases': {
        'DEMO-HDD-0002': 'WD Blue 2TB', 'DEMO-HDD-0004': 'Seagate IronWolf 8TB',
    }, 'hidden-disks': [], 'default-disk': 'DEMO-NVME-0001',
    'tray-enabled': true, 'tray-mode': 'max', 'float-enabled': false, 'float-x': -1, 'float-y': -1, 'float-compact': false, 'float-expanded': params.has('expanded'),
    'float-opacity': 100, 'float-locked': false, 'float-disks': params.has('widget') ? ['DEMO-NVME-0001', 'DEMO-HDD-0002', 'DEMO-SSD-0003'] : [],
    'taskbar-enabled': true, 'explorer-health': true, autostart: true, theme: theme === 'light' || theme === 'dark' ? theme : 'auto',
    'update-check': false, 'update-dismissed': '', 'announcements-seen': [],
    'temp-warn-hdd': 50, 'temp-crit-hdd': 58, 'temp-warn-ssd': 60, 'temp-crit-ssd': 70, 'temp-warn-nvme': 65, 'temp-crit-nvme': 78, 'temp-from-disk': true,
    alerts: {}, 'alert-health-warn': 50, 'alert-health-crit': 25, 'alert-space': 10, 'alert-repeat': 0,
    'email-enabled': false, 'email-server': '', 'email-port': 587, 'email-security': 'starttls', 'email-name': 'Disk Guardian', 'email-from': '', 'email-to': '',
    'email-cc': '', 'email-bcc': '', 'email-user': '', 'email-daily': false, 'email-daily-time': '12:00',
};

const DEMO = 'This is the live demo with sample drives. Tests run in the installed app.';
const commands = {
    platform_info: () => ({os: 'windows', arch: 'x86_64', version: '1.10.0', service: 'DiskGuardian', hostname: 'demo'}),
    get_settings: () => ({...settings}),
    set_settings: ({patch}) => {
        Object.assign(settings, patch);
        emit('settings-changed', {...settings});
        return {...settings};
    },
    get_state: () => {
        const t = now();
        advance();
        for (const d of DISKS) {
            if (d.temperature.current !== null)
                d.temperature.updated = t;
        }
        return {status: 'ok', platform: 'windows', path: '', error: null, text: JSON.stringify({
            format: 'raw', version: 1, generated: t, disks: DISKS,
            daemon: {version: '1.10.0', os: 'windows', pid: 1, smartctl: true, smartctl_path: 'smartctl', smart_interval: 300, temp_interval: 15, started: T0 - 3 * DAY, btrfs: null, drivetemp: null, request_group: null},
        })};
    },
    disk_io: ({ids}) => {
        // "?fast" (screenshots): every sample is a second later than the one before
        const t = params.has('fast') ? lastIo + 1000 : Date.now();
        step(Math.max(0.05, (t - lastIo) / 1000), t / 1000);
        lastIo = t;
        return Object.fromEntries(ids.filter(i => io[i]).map(i => [i, {t, ...io[i]}]));
    },
    smart_history: ({key}) => historyOf(key),
    send_request: ({request}) => {
        if (request?.action === 'refresh') {
            for (const d of DISKS)
                d.smart_checked = d.smart_updated = now();
            setTimeout(() => emit('state-changed'), 400);
            return null;
        }
        throw DEMO;
    },
    start_write_test: () => { throw DEMO; },
    save_file: ({name, data}) => {
        const png = data[0] === 0x89, a = document.createElement('a');
        a.href = URL.createObjectURL(new Blob([new Uint8Array(data)], {type: png ? 'image/png' : 'application/pdf'}));
        a.download = `${name}.${png ? 'png' : 'pdf'}`;
        a.click();
        setTimeout(() => URL.revokeObjectURL(a.href), 5000);
        return a.download;
    },
    check_update: () => ({available: false, version: '1.10.0', announcements: []}),
    install_update: () => { throw DEMO; },
    install_service: () => { throw DEMO; },
    send_email: () => { throw DEMO; },
    email_password_set: () => false,
    taskbar_light: () => false,
    open_url: ({url}) => { window.open(url, '_blank', 'noopener'); },
};

const win = {
    minimize() {}, toggleMaximize() {}, startDragging() {}, close() {}, show: async () => {}, hide: async () => {}, setSize: async () => {}, isMaximized: async () => false, onResized: async () => () => {},
    label: 'demo',
};
window.__TAURI__ = {
    core: {invoke: async (cmd, args = {}) => (commands[cmd] ? commands[cmd](args) : null)},
    event: {listen: async (event, cb) => { (listeners[event] ??= []).push(cb); return () => {}; }},
    window: {getCurrentWindow: () => win},
    dpi: {LogicalSize: class { constructor(w, h) { this.width = w; this.height = h; } }},
};

// temperatures move a little, like the real ones
setInterval(() => {
    const t = now();
    for (const d of DISKS) {
        const x = d.temperature;
        if (x.current === null)
            continue;
        const mid = x.history[x.history.length - 1][1];
        x.current = Math.max(mid - 2, Math.min(mid + 2, x.current + Math.round((Math.random() - 0.5) * 2.4)));
        x.updated = t;
    }
    emit('state-changed');
}, 5000);

// the page around the demo sets the theme
addEventListener('message', e => {
    if (e.origin === location.origin && (e.data?.theme === 'light' || e.data?.theme === 'dark'))
        commands.set_settings({patch: {theme: e.data.theme}});
});
})();
