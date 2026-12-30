// SMART analysis shared by the desktop app (desktop/ui) and the GNOME Shell extension.
// The collector (Rust, desktop/src-tauri/src/collector.rs) publishes raw `smartctl -j -x`
// output per disk plus OS details (lsblk / Windows disk info); this file turns it into the
// disk schema the UIs show: parsed attributes, counters, kind, health score and issues.
// Must stay free of GJS / browser imports. Tests: desktop/tests/normalize.test.mjs.

const ATA_COUNTERS = {
    5: 'reallocated',
    196: 'reallocated_events',
    197: 'pending',
    198: 'offline_uncorrectable',
    187: 'reported_uncorrect',
    10: 'spin_retry',
    199: 'crc_errors',
    188: 'command_timeout',
    184: 'end_to_end_errors',
    12: 'power_cycles_attr',
    192: 'unsafe_shutdowns',
    193: 'load_cycles',
    4: 'start_stop',
};
const ATA_PACKED = new Set([188, 193, 4, 12, 192]);
const ATA_WATCH = new Set([5, 10, 184, 187, 196, 197, 198]);
const ATA_LIFE_ATTRS = [231, 233, 202, 177, 169, 173, 232];
const VIRTUAL_RE = /VMware|QEMU|VBOX|VirtualBox|Virtual disk|Msft Virtual|Red Hat|VirtIO|BHYVE|Xen/i;
export const DEFAULT_TEMP_LIMIT = {hdd: 55, ssd: 70, nvme: 80, sas: 60};

/** Python int(): bool -> 0/1, number -> truncated, numeric string -> number, else null. */
export function toInt(v) {
    if (typeof v === 'boolean')
        return v ? 1 : 0;
    if (typeof v === 'number')
        return Number.isFinite(v) ? Math.trunc(v) : null;
    if (typeof v === 'string' && v.trim() !== '') {
        const n = Number(v.trim());
        return Number.isFinite(n) ? Math.trunc(n) : null;
    }
    return null;
}

function dig(d, ...keys) {
    for (const k of keys) {
        if (d === null || d === undefined || typeof d !== 'object')
            return null;
        d = d[k];
    }
    return d ?? null;
}

const or = (...vals) => {
    // Python `a or b or c`: first truthy value, else the last one
    for (const v of vals)
        if (v)
            return v;
    return vals[vals.length - 1] ?? null;
};

function ataDevstat(js, name) {
    for (const page of dig(js, 'ata_device_statistics', 'pages') ?? []) {
        for (const row of page?.table ?? []) {
            if (row?.name === name && dig(row, 'flags', 'valid') !== false)
                return toInt(row.value);
        }
    }
    return null;
}

function parseSelftests(js) {
    const tests = [];
    const log = dig(js, 'ata_smart_self_test_log', 'extended') || dig(js, 'ata_smart_self_test_log', 'standard') || {};
    for (const t of (log.table ?? []).slice(0, 15)) {
        const val = toInt(dig(t, 'status', 'value')) || 0;
        const nib = val >> 4;
        tests.push({
            type: dig(t, 'type', 'string'),
            status: dig(t, 'status', 'string'),
            passed: nib === 0 ? true : (nib >= 3 && nib <= 8 ? false : null),
            hours: toInt(t.lifetime_hours),
        });
    }
    for (const t of (dig(js, 'nvme_self_test_log', 'table') ?? []).slice(0, 15)) {
        const val = toInt(dig(t, 'self_test_result', 'value'));
        tests.push({
            type: dig(t, 'self_test_code', 'string'),
            status: dig(t, 'self_test_result', 'string'),
            passed: val === 0 ? true : ([5, 6, 7].includes(val) ? false : null),
            hours: toInt(t.power_on_hours),
        });
    }
    const scsiKeys = Object.keys(js).filter(k => k.startsWith('scsi_self_test_') && /^\d+$/.test(k.slice(15))).sort();
    for (const k of scsiKeys) {
        const t = js[k];
        const val = toInt(dig(t, 'result', 'value'));
        tests.push({
            type: dig(t, 'code', 'string'),
            status: dig(t, 'result', 'string'),
            passed: val === 0 ? true : ([3, 4, 5, 6, 7].includes(val) ? false : null),
            hours: toInt(dig(t, 'power_on_time', 'hours')),
        });
    }
    return tests;
}

function parseSelftestRunning(js) {
    const st = dig(js, 'ata_smart_data', 'self_test', 'status') ?? {};
    const val = toInt(st.value);
    if (val !== null && (val >> 4) === 15)
        return {running: true, text: st.string ?? null, remaining: toInt(st.remaining_percent)};
    const op = dig(js, 'nvme_self_test_log', 'current_self_test_operation') ?? {};
    if (toInt(op.value)) {
        const done = toInt(dig(js, 'nvme_self_test_log', 'current_self_test_completion_percent'));
        return {running: true, text: op.string ?? null, remaining: done !== null ? 100 - done : null};
    }
    return {running: false, text: null, remaining: null};
}

/** Normalize `smartctl -j -x` output (port of parse_smart). */
export function parseSmart(js) {
    const r = {};
    const dev = js.device ?? {};
    r.protocol = dev.protocol ?? null;
    r.dev_type = dev.type ?? null;
    let model = js.model_name;
    if (!model)
        model = [js.scsi_vendor, js.scsi_product].filter(Boolean).join(' ') || null;
    r.model = model ?? null;
    r.model_family = js.model_family ?? null;
    r.vendor = js.scsi_vendor ?? null;
    r.serial = js.serial_number ?? null;
    r.firmware = js.firmware_version || js.scsi_revision || null;
    r.capacity = or(toInt(dig(js, 'user_capacity', 'bytes')), toInt(js.nvme_total_capacity));
    r.rotation_rate = Number.isInteger(js.rotation_rate) ? js.rotation_rate : null;
    r.form_factor = dig(js, 'form_factor', 'name');
    r.sata_version = dig(js, 'sata_version', 'string');
    r.link_speed = dig(js, 'interface_speed', 'current', 'string');
    r.max_link_speed = dig(js, 'interface_speed', 'max', 'string');
    r.nvme_version = dig(js, 'nvme_version', 'string');
    r.transport = dig(js, 'scsi_transport_protocol', 'name');

    const isNvme = r.protocol === 'NVMe';
    let avail = dig(js, 'smart_support', 'available');
    let enabled = dig(js, 'smart_support', 'enabled');
    if (isNvme) {
        avail = avail === null ? true : avail;
        enabled = enabled === null ? true : enabled;
    }
    if (avail === null && (js.smart_status || (js.scsi_grown_defect_list !== undefined && js.scsi_grown_defect_list !== null)))
        avail = true;
    r.smart = {
        available: Boolean(avail),
        enabled: enabled !== null ? Boolean(enabled) : Boolean(avail),
        passed: dig(js, 'smart_status', 'passed'),
        error: null,
        standby: false,
    };

    r.power_on_hours = toInt(dig(js, 'power_on_time', 'hours'));
    r.power_cycles = toInt(js.power_cycle_count);

    const t = js.temperature ?? {};
    const sct = dig(js, 'ata_sct_status', 'temperature') ?? {};
    const cur = toInt(t.current);
    const temp = {
        current: cur && cur > 0 ? cur : null,
        lifetime_max: or(toInt(t.lifetime_max), toInt(sct.lifetime_max)),
        lifetime_min: or(toInt(t.lifetime_min), toInt(sct.lifetime_min)),
        warn_limit: or(toInt(t.op_limit_max), toInt(sct.op_limit_max)),
        crit_limit: or(toInt(t.critical_limit_max), toInt(t.drive_trip), toInt(sct.limit_max)),
    };
    r.temperature_smart = temp;

    const counters = {};
    const lbs = toInt(js.logical_block_size) || 512;

    // ---- ATA
    let life = null, lifeSrc = null, written = null, read = null, approx = false;
    const table = dig(js, 'ata_smart_attributes', 'table') ?? [];
    const byId = new Map();
    const attrs = [];
    for (const a of table) {
        const aid = toInt(a.id);
        const rawV = toInt(dig(a, 'raw', 'value'));
        const val = toInt(a.value);
        const worst = toInt(a.worst);
        const thresh = toInt(a.thresh);
        const wf = a.when_failed || '';
        let status = 'ok';
        if (wf === 'now' || (thresh && val !== null && val <= thresh))
            status = 'failing';
        else if (wf === 'past')
            status = 'warn';
        else if (ATA_WATCH.has(aid) && rawV)
            status = 'warn';
        else if (aid === 199 && rawV)
            status = 'info';
        const rawStr = dig(a, 'raw', 'string');
        attrs.push({
            id: aid, name: a.name ?? null, value: val, worst, thresh,
            raw: rawStr !== null ? rawStr : rawV,
            raw_value: rawV, when_failed: wf || null,
            prefail: Boolean(dig(a, 'flags', 'prefailure')), status,
        });
        byId.set(aid, [val, rawV]);
        if (aid in ATA_COUNTERS && rawV !== null)
            counters[ATA_COUNTERS[aid]] = ATA_PACKED.has(aid) ? rawV % 2 ** 32 : rawV;
    }
    r.attributes = attrs;

    let errlog = dig(js, 'ata_smart_error_log', 'extended', 'count');
    if (errlog === null)
        errlog = dig(js, 'ata_smart_error_log', 'summary', 'count');
    if (errlog !== null)
        counters.error_log_entries = toInt(errlog);

    if (table.length) {
        const used = ataDevstat(js, 'Percentage Used Endurance Indicator');
        const isSsd = r.rotation_rate === 0;
        if (used !== null && isSsd) {
            life = Math.max(0, 100 - used);
            lifeSrc = 'devstat';
        } else if (isSsd) {
            for (const aid of ATA_LIFE_ATTRS) {
                const v = byId.get(aid)?.[0];
                if (v !== undefined && v !== null && v >= 0 && v <= 100) {
                    life = v;
                    lifeSrc = `attr${aid}`;
                    break;
                }
            }
        }
        const sw = ataDevstat(js, 'Logical Sectors Written');
        const sr = ataDevstat(js, 'Logical Sectors Read');
        if (sw !== null) {
            written = sw * lbs;
        } else if (byId.get(241)?.[1]) {
            written = byId.get(241)[1] * lbs;
            approx = true;
        }
        if (sr !== null) {
            read = sr * lbs;
        } else if (byId.get(242)?.[1]) {
            read = byId.get(242)[1] * lbs;
            approx = true;
        }
    }

    // ---- NVMe
    const nvLog = js.nvme_smart_health_information_log;
    r.nvme = nvLog && typeof nvLog === 'object' && !Array.isArray(nvLog) ? nvLog : null;
    if (r.nvme) {
        const nv = r.nvme;
        const pu = toInt(nv.percentage_used);
        if (pu !== null) {
            life = Math.max(0, 100 - pu);
            lifeSrc = 'nvme';
        }
        const dw = toInt(nv.data_units_written);
        const dr = toInt(nv.data_units_read);
        written = dw !== null ? dw * 512000 : written;
        read = dr !== null ? dr * 512000 : read;
        for (const k of ['critical_warning', 'media_errors', 'num_err_log_entries', 'unsafe_shutdowns',
            'available_spare', 'available_spare_threshold']) {
            if (nv[k] !== undefined && nv[k] !== null)
                counters[k] = toInt(nv[k]);
        }
        if (r.power_on_hours === null)
            r.power_on_hours = toInt(nv.power_on_hours);
        if (r.power_cycles === null)
            r.power_cycles = toInt(nv.power_cycles);
        if (temp.current === null)
            temp.current = toInt(nv.temperature);
        const wct = js.nvme_warning_composite_temperature ? toInt(js.nvme_warning_composite_temperature) : null;
        const cct = js.nvme_critical_composite_temperature ? toInt(js.nvme_critical_composite_temperature) : null;
        temp.warn_limit = temp.warn_limit || wct;
        temp.crit_limit = temp.crit_limit || cct;
    }

    // ---- SCSI / SAS
    const scsi = {};
    if (r.protocol === 'SCSI') {
        const gd = js.scsi_grown_defect_list;
        if (gd !== undefined && gd !== null) {
            counters.grown_defects = toInt(gd);
            scsi.grown_defects = toInt(gd);
        }
        let unc = 0;
        let haveUnc = false;
        for (const kind of ['read', 'write', 'verify']) {
            const ec = dig(js, 'scsi_error_counter_log', kind);
            if (!ec || typeof ec !== 'object')
                continue;
            scsi[kind] = {
                corrected: toInt(ec.total_errors_corrected),
                uncorrected: toInt(ec.total_uncorrected_errors),
                gigabytes: ec.gigabytes_processed ?? null,
            };
            if (ec.total_uncorrected_errors !== undefined && ec.total_uncorrected_errors !== null) {
                haveUnc = true;
                unc += toInt(ec.total_uncorrected_errors) || 0;
            }
            const gb = Number(ec.gigabytes_processed);
            if (ec.gigabytes_processed !== undefined && ec.gigabytes_processed !== null && Number.isFinite(gb)) {
                if (kind === 'write')
                    written = Math.trunc(gb * 1e9);
                else if (kind === 'read')
                    read = Math.trunc(gb * 1e9);
            }
        }
        if (haveUnc)
            counters.scsi_uncorrected = unc;
        const ss = js.scsi_start_stop_cycle_counter ?? {};
        scsi.start_stop_cycles = toInt(ss.accumulated_start_stop_cycles);
        scsi.load_unload_cycles = toInt(ss.accumulated_load_unload_cycles);
        scsi.specified_start_stop = toInt(ss.specified_cycle_count_over_device_lifetime);
        if (r.power_cycles === null && scsi.start_stop_cycles !== null)
            r.power_cycles = scsi.start_stop_cycles;
        const pu = toInt(js.scsi_percentage_used_endurance_indicator);
        if (pu !== null) {
            life = Math.max(0, 100 - pu);
            lifeSrc = 'scsi';
        }
        if (r.smart.passed === null) {
            const ie = dig(js, 'smart_status', 'scsi', 'ie_string');
            if (ie)
                scsi.informational_exception = ie;
        }
    }
    r.scsi = Object.keys(scsi).length ? scsi : null;

    // a disk behind a RAID controller, as the controller's tool (ssacli) reports it
    const dg = js.disk_guardian;
    if (dg && typeof dg === 'object') {
        if (life === null && Number.isInteger(dg.life_remaining)) {
            life = dg.life_remaining;
            lifeSrc = 'controller';
        }
        r.controller_status = dg.status ?? null;
        if (Number.isInteger(dg.media_errors))
            counters.controller_media_errors = dg.media_errors;
    }

    r.counters = counters;
    r.life_remaining = life;
    r.life_source = lifeSrc;
    r.data_written = written;
    r.data_read = read;
    r.data_approx = approx;
    r.self_tests = parseSelftests(js);
    r.self_test = parseSelftestRunning(js);
    return r;
}

/** kind / media like Collector._classify (no lsblk: bus comes from the smartctl -d type). */
export function classify(d) {
    const name = d.name ?? '';
    const proto = d.protocol;
    const rr = d.rotation_rate;
    let media = Number.isInteger(rr) ? (rr > 0 ? 'hdd' : 'ssd') : (d._rota ? 'hdd' : 'ssd');
    let kind;
    if (/^nvme/.test(name) || d.bus === 'nvme' || proto === 'NVMe') {
        kind = 'nvme';
        media = 'ssd';
    } else if (d.bus === 'virtio' || VIRTUAL_RE.test(`${d.vendor ?? ''} ${d.model ?? ''}`)) {
        kind = 'virtual';
    } else if ((d.bus === 'usb' && proto !== 'ATA' && !(rr > 0)) || d.bus === 'sd' || d.bus === 'mmc') {
        // USB stick / card reader / SD card / eMMC: no real SMART
        kind = 'flash';
        media = 'ssd';
    } else if (d.bus === 'sas' || (proto === 'SCSI' && !['usb', 'virtio'].includes(d.bus))) {
        kind = 'sas';
    } else {
        kind = media;
    }
    return {kind, media};
}

/** Health score / level / issues (port of evaluate). */
export function evaluate(d) {
    const issues = [];
    let ded = 0;
    const add = (severity, code, params = {}) => issues.push({severity, code, params});
    // problems that are not the disk wearing out (cable, logs, heat, file system): listed
    // apart and never lower the health score, which comes from SMART alone
    const side = (severity, code, params = {}) => issues.push({severity, code, params, scope: 'other'});
    const sm = d.smart ?? {};
    const c = d.counters ?? {};

    if (d.password_locked)
        side('warning', 'password_locked');
    if (!d.smart_updated && sm.error === 'read_failed') {
        add('info', 'smart_read_failed', {usb: d.bus === 'usb'});
        return {score: null, level: 'unknown', issues};
    }
    if (!d.smart_updated && sm.standby) {
        add('info', 'not_read_standby');
        return {score: null, level: 'unknown', issues};
    }
    if (!d.smart_updated && sm.pending) {
        add('info', 'smart_pending');
        return {score: null, level: 'unknown', issues};
    }
    const cnt = k => (Number.isInteger(c[k]) && c[k] > 0 ? c[k] : 0);

    if (!sm.available)
        add('info', 'smart_unavailable');
    else if (!sm.enabled)
        add('warning', 'smart_disabled');

    if (sm.passed === false) {
        add('critical', 'smart_failed');
        ded += 100;
    }
    // RAID controller: "Rebuilding", "Erase In Progress", ... (a failure is smart_failed above)
    const cs = d.controller_status;
    if (cs && !RAID_OK.test(cs) && sm.passed !== false)
        add('warning', 'raid_disk_status', {status: cs});
    // media errors the RAID controller counted on this disk (MegaRAID / PERC)
    const me = cnt('controller_media_errors');
    if (me) {
        add(me >= 50 ? 'critical' : 'warning', 'raid_media_errors', {count: me});
        ded += 10 + Math.min(30, me);
    }
    for (const a of d.attributes ?? []) {
        if (a.when_failed === 'now') {
            add('critical', 'attr_failing_now', {name: a.name, id: a.id});
            ded += 40;
        } else if (a.when_failed === 'past') {
            add('warning', 'attr_failed_past', {name: a.name, id: a.id});
            ded += 10;
        }
    }
    const fl = (a, b) => Math.floor(a / b);
    let n = cnt('reallocated');
    if (n) {
        add(n >= 100 ? 'critical' : 'warning', 'reallocated', {count: n});
        ded += 10 + Math.min(30, fl(n, 5));
    }
    n = cnt('pending');
    if (n) {
        add(n >= 10 ? 'critical' : 'warning', 'pending', {count: n});
        ded += 15 + Math.min(30, n);
    }
    n = cnt('offline_uncorrectable');
    if (n) {
        add(n >= 10 ? 'critical' : 'warning', 'uncorrectable', {count: n});
        ded += 15 + Math.min(30, n);
    }
    n = cnt('reported_uncorrect');
    if (n) {
        add('warning', 'reported_uncorrect', {count: n});
        ded += 10 + Math.min(20, n);
    }
    n = cnt('spin_retry');
    if (n) {
        add('warning', 'spin_retry', {count: n});
        ded += 10;
    }
    n = cnt('end_to_end_errors');
    if (n) {
        add('warning', 'end_to_end', {count: n});
        ded += 10;
    }
    n = cnt('crc_errors');
    if (n)
        side(n >= 50 ? 'warning' : 'info', d.bus === 'usb' ? 'crc_errors_usb' : 'crc_errors', {count: n});
    n = cnt('error_log_entries');
    if (n && d.kind !== 'nvme')
        side('info', 'error_log', {count: n});
    if (d.nvme) {
        const cw = cnt('critical_warning');
        if (cw) {
            add('critical', 'nvme_critical_warning', {value: cw});
            ded += 50;
        }
        const spare = c.available_spare;
        const thr = c.available_spare_threshold;
        if (Number.isInteger(spare) && Number.isInteger(thr) && thr > 0 && spare <= thr) {
            add('critical', 'spare_low', {value: spare, threshold: thr});
            ded += 40;
        }
        n = cnt('media_errors');
        if (n) {
            add('warning', 'media_errors', {count: n});
            ded += 10 + Math.min(30, n);
        }
    }
    n = cnt('grown_defects');
    if (n) {
        add(n >= 100 ? 'critical' : 'warning', 'grown_defects', {count: n});
        ded += 10 + Math.min(30, fl(n, 5));
    }
    n = cnt('scsi_uncorrected');
    if (n) {
        add('warning', 'scsi_uncorrected', {count: n});
        ded += 10 + Math.min(20, n);
    }
    const tests = d.self_tests ?? [];
    if (tests.length && tests[0].passed === false) {
        add('critical', 'selftest_failed', {type: tests[0].type, hours: tests[0].hours});
        ded += 40;
    }
    const life = d.life_remaining;
    if (Number.isInteger(life)) {
        if (life <= 10)
            add('critical', 'wear_out', {life});
        else if (life <= 30)
            add('warning', 'wear_high', {life});
    }
    const temp = d.temperature ?? {};
    const cur = temp.current;
    const limit = temp.warn_limit || DEFAULT_TEMP_LIMIT[d.kind] || DEFAULT_TEMP_LIMIT[d.media] || 60;
    if (typeof cur === 'number' && cur >= limit)
        side('warning', 'temp_high', {temp: cur, limit});

    for (const b of d.btrfs ?? []) {
        if (b.errors_total)
            side('warning', 'btrfs_errors', {count: b.errors_total, mount: b.mount});
        const scrubErr = b.scrub?.errors;
        if (scrubErr && String(scrubErr).toLowerCase() !== 'no errors found')
            side('warning', 'btrfs_scrub_errors', {mount: b.mount, text: scrubErr});
    }

    const sev = new Set(issues.filter(isHealth).map(i => i.severity));
    if (!sm.available && !sev.has('warning') && !sev.has('critical'))
        return {score: null, level: 'unknown', issues};

    let score = 100 - ded;
    if (Number.isInteger(life))
        score = Math.min(score, life);
    score = Math.max(0, Math.min(100, score));
    let level;
    if (sev.has('critical')) {
        level = 'critical';
        score = Math.min(score, 30);
    } else if (sev.has('warning')) {
        level = 'warning';
    } else {
        level = 'good';
    }
    issues.sort(bySeverity);
    return {score, level, issues};
}

/**
 * One disk of the raw (Windows / macOS) state -> Linux schema.
 * raw disk: {name, path, dev_type, key, smart: {error, error_detail, standby}, smart_updated,
 *            smart_checked, temperature: {current, source, updated, standby, history, min_24h, max_24h},
 *            last_request, raw: <smartctl -j -x> | null}
 */
export function normalizeDisk(rd) {
    const name = String(rd.name ?? rd.path ?? '?').replace(/^\/dev\//, '');
    const WIN_BUS = {USB: 'usb', NVMe: 'nvme', SATA: 'sata', SAS: 'sas', SCSI: 'scsi', RAID: 'raid', SD: 'sd', MMC: 'mmc'};
    const blk = rd.block ?? {};
    // Windows: model / size / media from the storage driver, so a disk is shown with its
    // name before its first SMART read is done (SMART values win once they are there)
    const win = rd.windows ?? {};
    const tran = String(blk.tran ?? '').toLowerCase() || null;
    const bus = WIN_BUS[rd.windows?.bus_type] ?? (/^(usb|snt)/.test(rd.dev_type ?? '') ? 'usb' : null)
        ?? tran ?? (/^x?vd/.test(name) ? 'virtio' : /^nvme/.test(name) ? 'nvme' : /^mmcblk/.test(name) ? 'mmc' : (rd.bus ?? null));
    let d = {
        name, path: rd.path ?? null, key: rd.key ?? name, bus, removable: Boolean(blk.removable) || bus === 'usb',
        smart: {available: false, enabled: false, passed: null, error: null, standby: false},
        smart_updated: rd.smart_updated ?? null, smart_checked: rd.smart_checked ?? null,
        attributes: [], counters: {}, self_tests: [], self_test: {running: false},
        model: rd.model ?? blk.model ?? (win.model || null), serial: blk.serial ?? (win.serial || null),
        capacity: blk.size ?? (win.size || null),
        vendor: blk.vendor ?? null, _rota: Boolean(blk.rota) || win.media === 'hdd' || rd.raw?.disk_guardian?.media === 'hdd',
        filesystems: Array.isArray(rd.filesystems) ? rd.filesystems : [], partitions: rd.partitions ?? null,
        btrfs: Array.isArray(rd.btrfs) ? rd.btrfs : [], usage: rd.usage ?? null,
        last_request: rd.last_request ?? null,
    };
    let tsmart = {};
    if (rd.raw && typeof rd.raw === 'object') {
        const p = parseSmart(rd.raw);
        tsmart = p.temperature_smart;
        delete p.temperature_smart;
        for (const [k, v] of Object.entries(p)) {
            if (['model', 'serial', 'capacity', 'vendor'].includes(k) && !v)
                continue;
            d[k] = v;
        }
    }
    d.smart = {...d.smart, ...(rd.smart ?? {})};
    // first read not finished yet (running now, or queued after the other disks)
    d.smart.pending = !d.smart.error && !d.smart.standby && (Boolean(rd.smart?.scanning) || !rd.smart_checked);
    if (rd.smart?.error === 'read_failed')
        d.smart.available = Boolean(d.smart_updated);
    const {current: _cur, ...limits} = tsmart;
    d.temperature = {current: null, source: null, updated: null, ...limits, ...(rd.temperature ?? {})};
    d = {...d, ...classify(d)};
    delete d._rota;
    // Windows: "Disk 1" with drive letters instead of smartctl's /dev/sdX
    if (rd.windows && Number.isInteger(rd.windows.number)) {
        d.disk_number = rd.windows.number;
        d.volumes = Array.isArray(rd.windows.volumes) ? rd.windows.volumes : [];
        d.drive_letters = d.volumes.map(v => v.letter).filter(Boolean).sort();
        d.windows = rd.windows;
    }
    // hardware RAID: a logical drive (its health is that of its disks) / a disk behind the controller
    d.raid = rd.raid && typeof rd.raid === 'object' ? rd.raid : null;
    d.raid_member = rd.raid_member && typeof rd.raid_member === 'object' ? rd.raid_member : null;
    if (d.raid) {
        d.smart = {...d.smart, available: false, passed: null, error: null, pending: false};
        d.kind = 'raid';
    }
    d.read_test = rd.read_test ?? null;
    // what a sector repair could do: {blocked, size, areas, smart} (collector.rs repair_info)
    d.repair = rd.repair && typeof rd.repair === 'object' ? rd.repair : null;
    // secure erase of an NVMe SSD: {blocked, methods, size} (collector.rs erase_info)
    d.erase = rd.erase && Array.isArray(rd.erase.methods) ? rd.erase : null;
    // locks found on the drive: {locks, blocked, size, fs, ata, tcg} (collector.rs lock_info)
    d.lock = rd.lock && Array.isArray(rd.lock.locks) ? rd.lock : null;
    d.flash_tests = rd.flash_tests && typeof rd.flash_tests === 'object' ? rd.flash_tests : {};
    d.test_log = Array.isArray(rd.test_log) ? rd.test_log : [];
    d.test_volume = rd.test_volume ?? null;
    // where a benchmark would run: {root, free, size, enough, sustain} (collector.rs bench_volumes)
    d.bench_volume = rd.bench_volume ?? null;
    // start of the long-term SMART history (unix time, smartlog.rs)
    d.smart_since = rd.smart_since ?? null;
    d.flash_usage = rd.flash_usage ?? null;
    d.write_protected = win.writable === false || blk.ro === true;
    d.usb = usbInfo(rd);
    d.read_test_supported = Boolean(rd.read_test_supported ?? Number.isInteger(d.disk_number));
    d.raw = rd.raw && typeof rd.raw === 'object' ? rd.raw : null;
    // waits for the password that is set in the drive (ATA security)
    d.password_locked = d.raw?.ata_security?.locked === true;
    d.identify = rd.identify ?? null;
    if (!rd.key)
        d.key = d.serial || name;
    if (d.kind === 'flash') {
        d.is_card = d.bus === 'sd' || d.bus === 'mmc' || CARD_RE.test(`${d.model ?? ''} ${d.usb?.product ?? ''}`);
        // the SCSI "OK" of a USB stick says nothing about its flash memory
        d.smart = {...d.smart, available: false, passed: null};
        d.health = flashHealth(d);
    } else {
        d.health = withWindowsChecks(evaluate(d), d);
    }
    return d;
}

// ------------------------------------------------------------------ long-term history

/** Error counters of the history, the most telling first. */
export const HISTORY_ERRORS = ['reallocated', 'pending', 'offline_uncorrectable', 'reported_uncorrect', 'media_errors',
    'grown_defects', 'scsi_uncorrected', 'end_to_end_errors', 'spin_retry', 'crc_errors'];

/** The health score from SMART alone: without heat, file systems and the checks of Windows. */
const smartScore = d => evaluate({...d, btrfs: [], temperature: {}}).score;

/**
 * The long-term SMART history of disk `d` (smartlog.rs, one JSON object per line) as
 * [{t, day, score, written, poh, temp: [min, max] | null, errors: {counter: n}, ok}], oldest first.
 * The score of every point follows the same rules as the score of today.
 */
export function smartHistory(d, text) {
    const lines = [];
    for (const l of String(text ?? '').split('\n')) {
        try {
            const v = JSON.parse(l);
            if (Number.isFinite(v?.t) && typeof v.d === 'string')
                lines.push(v);
        } catch {} // a line cut off by a crash
    }
    lines.sort((a, b) => a.t - b.t);
    const limits = new Map((d.attributes ?? []).map(a => [String(a.id), a]));
    const failedAt = (id, v) => limits.get(id)?.thresh > 0 && v !== null && v <= limits.get(id).thresh;
    // an attribute that failed before the recording began has been "failed in the past" all along
    const recorded = new Set(lines.flatMap(l => Object.entries(l.ata ?? {}).filter(([id, a]) => failedAt(id, toInt(a?.[0]))).map(([id]) => id)));
    const failed = new Set([...limits].filter(([id, a]) => a.when_failed && !recorded.has(id)).map(([id]) => id));
    // SSD wear of the days when it was not written down yet: the next known value
    if (d.life_source === 'devstat') {
        let next = Number.isInteger(d.life_remaining) ? 100 - d.life_remaining : null;
        for (let i = lines.length - 1; i >= 0; i--)
            next = lines[i].used ??= next;
    }
    return lines.map(l => {
        const c = {}, attributes = [];
        let life = null;
        for (const [id, a] of Object.entries(l.ata ?? {})) {
            const value = toInt(a?.[0]), raw = toInt(a?.[1]), now = failedAt(id, value);
            if (id in ATA_COUNTERS && raw !== null)
                c[ATA_COUNTERS[id]] = ATA_PACKED.has(Number(id)) ? raw % 2 ** 32 : raw;
            attributes.push({id: Number(id), name: limits.get(id)?.name ?? null, when_failed: now ? 'now' : failed.has(id) ? 'past' : null});
            if (now)
                failed.add(id);
            if (d.life_source === `attr${id}`)
                life = value;
        }
        for (const [k, v] of Object.entries(l.nvme ?? {})) {
            if (['critical_warning', 'media_errors', 'available_spare', 'available_spare_threshold'].includes(k))
                c[k] = toInt(v);
        }
        if (l.scsi) {
            c.grown_defects = toInt(l.scsi.grown);
            c.scsi_uncorrected = toInt(l.scsi.uncorrected);
        }
        const used = toInt(l.nvme?.percentage_used ?? l.scsi?.used ?? l.used);
        if (used !== null)
            life = Math.max(0, 100 - used);
        const poh = toInt(l.poh);
        const score = smartScore({
            ...d, smart_updated: l.t, smart: {available: true, enabled: true, passed: l.ok ?? null}, counters: c, attributes,
            nvme: l.nvme ?? null, life_remaining: life, controller_status: null,
            // the results a drive keeps of its self-tests carry the hour they ended
            self_tests: (d.self_tests ?? []).filter(x => poh !== null && x.hours !== null && x.hours <= poh),
        });
        return {
            t: l.t, day: l.d, ok: l.ok ?? null, score, life, written: toInt(l.written), poh,
            temp: Array.isArray(l.temp) && l.temp.every(Number.isFinite) ? l.temp : null,
            errors: Object.fromEntries(HISTORY_ERRORS.filter(k => Number.isInteger(c[k])).map(k => [k, c[k]])),
        };
    });
}

/** Disk `d` as it is now, as one more point of its history; null when it was not read. */
export function historyNow(d) {
    if (!d.raw || !d.smart_updated)
        return null;
    const {min_24h: lo, max_24h: hi} = d.temperature ?? {};
    return {
        t: d.smart_updated, day: null, ok: d.smart?.passed ?? null, score: smartScore(d), life: d.life_remaining ?? null,
        written: d.data_written ?? null, poh: d.power_on_hours ?? null,
        temp: Number.isFinite(lo) && Number.isFinite(hi) ? [lo, hi] : null,
        errors: Object.fromEntries(HISTORY_ERRORS.filter(k => Number.isInteger(d.counters?.[k])).map(k => [k, d.counters[k]])),
    };
}

/** What changed in the error counters: [{t, key, from, to}], the latest first; key "smart" = the drive's own verdict. */
export function historyChanges(points) {
    const out = [];
    for (let i = 1; i < points.length; i++) {
        const a = points[i - 1], b = points[i];
        if (a.ok === true && b.ok === false)
            out.push({t: b.t, key: 'smart', from: null, to: null});
        for (const k of HISTORY_ERRORS) {
            if (Number.isInteger(a.errors[k]) && Number.isInteger(b.errors[k]) && a.errors[k] !== b.errors[k])
                out.push({t: b.t, key: k, from: a.errors[k], to: b.errors[k]});
        }
    }
    return out.reverse();
}

/**
 * How much a growing counter ("written", "poh") grew per bucket of `days` days, as [{t, v}].
 * A line holds the first reading of its day, so what came until the next line belongs to that day.
 */
export function historyGrowth(points, field, days = 1) {
    const p = points.filter(x => typeof x[field] === 'number');
    if (p.length < 2)
        return [];
    // buckets start at midnight, local time (a day may have 23 or 25 hours)
    const midnight = t => new Date(t * 1000).setHours(0, 0, 0, 0);
    const first = midnight(p[0].t), bucket = t => Math.floor(Math.round((midnight(t) - first) / 864e5) / days);
    const start = i => { const x = new Date(first); return x.setDate(x.getDate() + i * days) / 1000; };
    const out = Array.from({length: bucket(p.at(-1).t) + 1}, (_x, i) => ({t: start(i), v: 0}));
    for (let i = 0; i + 1 < p.length; i++)
        out[bucket(p[i].t)].v += Math.max(0, p[i + 1][field] - p[i][field]);
    return out;
}

/** Where the wear figure is a share of the rated endurance. Not attr232: that is the spare area. */
const WEAR_SOURCES = new Set(['nvme', 'devstat', 'scsi', 'attr231', 'attr233', 'attr202', 'attr177', 'attr169', 'attr173']);
const LIFE_CAP = 10 * 365.25;

/** Average use per calendar day: {written, poh, since}; from the long-term history, else from the last two weeks. */
function usePerDay(d, points) {
    const end = points.at(-1)?.t, p = points.filter(x => x.t >= end - 180 * 86400);
    const span = p.length > 1 ? (end - p[0].t) / 86400 : 0;
    if (span >= 14) {
        const sum = field => {
            const v = p.map(x => x[field]).filter(Number.isFinite);
            return v.slice(1).reduce((s, x, i) => s + Math.max(0, x - v[i]), 0) / span;
        };
        return {written: sum('written'), poh: sum('poh'), since: p[0].t};
    }
    const days = (d.usage?.days ?? []).filter(x => x?.date);
    if (!days.length || !d.smart_updated)
        return null;
    const since = new Date(`${days[0].date}T00:00:00`).getTime() / 1000, n = (d.smart_updated - since) / 86400;
    const sum = field => days.reduce((s, x) => s + (x[field] || 0), 0) / n;
    return n >= 6 ? {written: sum('written'), poh: sum('hours'), since} : null;
}

/**
 * How long the flash memory of an SSD lasts at the present pace; null for a disk that reports no wear.
 * state: "time" (low..high days) | "more" (than ten years) | "new" (under 1 % used) | "wait" (pace not known yet) | "spent".
 * The drive gives its wear in whole percent, so the truth lies between `used` and `used + 1`.
 * bytes = what can still be written, null when unknown. Only information: the health score does not use it.
 */
export function lifeEstimate(d, points = []) {
    if (d.kind === 'hdd' || d.raid || !Number.isInteger(d.life_remaining) || !WEAR_SOURCES.has(d.life_source))
        return null;
    const used = 100 - d.life_remaining;
    if (used >= 100)
        return {state: 'spent', bytes: null};
    const left = (total, wear) => total * (100 - wear) / wear;
    const written = d.data_written > 0 ? d.data_written : null;
    const bytes = used > 0 && written && !d.data_approx ? left(written, used + 0.5) : null;
    const pace = usePerDay(d, points);
    const [total, perDay] = written && pace?.written > 0 ? [written, pace.written] : [d.power_on_hours, pace?.poh];
    if (!(total > 0 && perDay > 0))
        return {state: used > 0 ? 'wait' : 'new', bytes};
    const low = left(total, used + 1) / perDay;
    if (low >= LIFE_CAP)
        return {state: 'more', bytes, since: pace.since};
    return used > 0 ? {state: 'time', low, high: left(total, used) / perDay, bytes, since: pace.since} : {state: 'new', bytes};
}

// ------------------------------------------------------------------ Windows checks

/** Issues from Windows itself: disk health status, System log disk errors (30 days),
 *  file system health, and the surface read test. Returns {issues, ded}. */
export function windowsChecks(d, all = false) {
    const issues = [];
    let ded = 0;
    const add = (severity, code, params = {}) => issues.push({severity, code, params});
    // the Windows log and the file system: shown apart, they count only when there is no SMART
    const side = (severity, code, params = {}, cost = 0) => {
        issues.push({severity, code, params, ...(all ? {} : {scope: 'other'})});
        if (all)
            ded += cost;
    };
    const w = d.windows ?? {};
    if (w.health === 'Unhealthy') {
        add('critical', 'win_unhealthy');
        ded += 60;
    } else if (w.health === 'Warning') {
        add('warning', 'win_warning');
        ded += 20;
    }
    const ev = w.events ?? {};
    if (ev.bad_blocks > 0)
        side(all ? 'critical' : 'warning', 'disk_bad_blocks', {count: ev.bad_blocks}, 40);
    const io = (ev.controller || 0) + (ev.paging || 0) + (ev.retried || 0);
    if (io > 0)
        side(all || io >= 50 ? 'warning' : 'info', 'disk_io_errors', {count: io}, Math.min(30, 10 + io));
    for (const v of d.volumes ?? []) {
        if (v.health && v.health !== 'Healthy')
            side('warning', 'fs_repair', {letter: v.letter}, 10);
    }
    // a locked drive refuses every read: that says nothing about its surface
    const rt = d.password_locked ? null : d.read_test;
    if (rt && !rt.running && !rt.error && rt.errors > 0) {
        add('critical', 'readtest_errors', {count: rt.errors});
        ded += 50;
    } else if (rt && !rt.running && !rt.error && rt.repaired > 0) {
        // until the next test shows the drive clean
        add('warning', 'readtest_repaired', {count: rt.repaired});
        ded += 10;
    }
    return {issues, ded};
}

/** An issue that is about the health of the disk itself (and counts in its score). */
export const isHealth = i => i.scope !== 'other';

function level(issues, score) {
    const sev = new Set(issues.filter(isHealth).map(i => i.severity));
    if (sev.has('critical'))
        return ['critical', Math.min(score, 30)];
    if (sev.has('warning'))
        return ['warning', score];
    return ['good', score];
}

const ORDER = {critical: 0, warning: 1, info: 2};
/** Health issues first, then the other problems; the worst first in each. */
function bySeverity(a, b) {
    return (isHealth(b) - isHealth(a)) || (ORDER[a.severity] ?? 3) - (ORDER[b.severity] ?? 3);
}

/** SMART health plus the Windows checks. */
export function withWindowsChecks(h, d) {
    if (!d.windows && !d.read_test) // the surface test counts on every system
        return h;
    const extra = windowsChecks(d);
    if (!extra.issues.length)
        return h;
    const issues = [...h.issues, ...extra.issues].sort(bySeverity);
    if (h.score === null)
        return {...h, issues};
    const [lvl, score] = level(issues, Math.max(0, h.score - extra.ded));
    return {score, level: lvl, issues};
}

// ------------------------------------------------------------------ flash drives / memory cards

/** Memory card (in a card reader) rather than a USB stick, from the device name. */
const CARD_RE = /\b(SD|SDHC|SDXC|MMC|micro ?SD|card ?reader|CardReader|Multi-?Card|CF)\b|SD\/MMC|STORAGE DEVICE/i;

/**
 * Who the USB vendor id belongs to. On a USB stick it is usually the brand itself; makers of
 * USB storage chips (controllers / card readers) show up on unbranded and re-branded drives.
 * `generic`: no registered vendor — typical of counterfeit drives.
 */
export const USB_VENDORS = {
    '0781': {name: 'SanDisk'}, '0951': {name: 'Kingston'}, '8564': {name: 'Transcend'}, '125f': {name: 'ADATA'},
    '154b': {name: 'PNY'}, '0930': {name: 'Toshiba / Kioxia'}, '04e8': {name: 'Samsung'}, '1005': {name: 'Apacer'},
    '054c': {name: 'Sony'}, '05dc': {name: 'Lexar'}, '1b1c': {name: 'Corsair'}, '18a5': {name: 'Verbatim'},
    '03f0': {name: 'HP'}, '0718': {name: 'Imation'}, '0bc2': {name: 'Seagate'}, '1058': {name: 'Western Digital'},
    '13fe': {name: 'Phison', chip: true}, '0d7d': {name: 'Phison', chip: true}, '090c': {name: 'Silicon Motion', chip: true},
    '058f': {name: 'Alcor Micro', chip: true}, '1e3d': {name: 'Chipsbank', chip: true}, '048d': {name: 'ITE', chip: true},
    '1f75': {name: 'Innostor', chip: true}, '0bda': {name: 'Realtek', chip: true}, '05e3': {name: 'Genesys Logic', chip: true},
    '14cd': {name: 'Super Top', chip: true}, '152d': {name: 'JMicron', chip: true}, '174c': {name: 'ASMedia', chip: true},
    '2109': {name: 'VIA Labs', chip: true}, '0ea0': {name: 'Ours Technology', chip: true},
    'abcd': {name: null, generic: true}, '0000': {name: null, generic: true}, '1234': {name: null, generic: true},
};

/** Brands whose genuine drives always use one of these vendor ids. */
const BRAND_VIDS = [
    [/sandisk/i, 'SanDisk', ['0781']],
    [/kingston/i, 'Kingston', ['0951', '13fe']],
    [/samsung/i, 'Samsung', ['04e8', '090c']],
    [/transcend/i, 'Transcend', ['8564']],
    [/lexar/i, 'Lexar', ['05dc']],
    [/toshiba|kioxia/i, 'Toshiba / Kioxia', ['0930']],
    [/adata/i, 'ADATA', ['125f']],
    [/\bpny\b/i, 'PNY', ['154b']],
    [/corsair/i, 'Corsair', ['1b1c']],
    [/sony/i, 'Sony', ['054c']],
];

/** USB ids of the drive: Linux sysfs (block.usb), Windows parent device id (USB\VID_xxxx&PID_yyyy). */
function usbInfo(rd) {
    const u = rd.block?.usb;
    let vid = u?.vid ?? null, pid = u?.pid ?? null;
    const m = /VID_([0-9A-F]{4})&PID_([0-9A-F]{4})/i.exec(rd.windows?.hw?.hwid ?? '');
    if (!vid && m)
        [vid, pid] = [m[1], m[2]];
    if (!vid)
        return null;
    vid = vid.toLowerCase();
    pid = pid?.toLowerCase() ?? null;
    return {
        vid, pid, vendor: USB_VENDORS[vid] ?? null, manufacturer: u?.manufacturer ?? null, product: u?.product ?? null,
        speed: typeof u?.speed === 'number' ? u.speed : null, version: u?.version ?? null,
    };
}

/** A brand name on the drive that its USB vendor id contradicts: [code, params] or null. */
export function brandCheck(d) {
    const vid = d.usb?.vid;
    if (!vid)
        return null;
    if (USB_VENDORS[vid]?.generic)
        return ['usb_fake_id', {vid: `${vid}:${d.usb.pid ?? '????'}`}];
    if (d.is_card)
        return null; // the name of a card reader is the reader's, not the card's
    const text = `${d.model ?? ''} ${d.usb.manufacturer ?? ''} ${d.usb.product ?? ''}`;
    const hit = BRAND_VIDS.find(([re]) => re.test(text));
    return hit && !hit[2].includes(vid) ? ['brand_mismatch', {brand: hit[1]}] : null;
}

/** A finished test result (not running, stopped or failed), else null. */
export function finished(t) {
    return t && !t.running && !t.error && !t.aborted ? t : null;
}

/** How much slower (percent) the last benchmark is than the best earlier one, or null. Only
 *  the numbers that hardly vary from run to run, and the one that dropped the most. */
export function benchTrend(log) {
    const runs = (log ?? []).filter(e => e.type === 'bench').sort((a, b) => (a.at ?? 0) - (b.at ?? 0));
    if (runs.length < 2)
        return null;
    const last = runs.pop();
    let drop = null;
    for (const [id, i] of [['seq_q8', 0], ['seq_q8', 1], ['rnd_q1', 0]]) {
        const v = last[id]?.[i], best = Math.max(0, ...runs.map(e => e[id]?.[i] ?? 0));
        if (typeof v === 'number' && best > 0)
            drop = Math.max(drop ?? 0, Math.round((best - v) / best * 100));
    }
    return drop;
}

const PCIE_GEN = {1: '1.0', 2: '2.0', 3: '3.0', 4: '4.0', 5: '5.0', 6: '6.0'};

/**
 * What the last benchmark says: {everyday, large, hints: [{code, params}]}, or null.
 * everyday (4 KiB reads, one at a time) and large (sequential, the slower direction) are
 * excellent | good | fair | slow: roughly NVMe SSD, SATA SSD, hard disk / good USB stick, less.
 */
export function benchVerdict(d) {
    const t = finished(d.flash_tests?.bench);
    if (!t?.results)
        return null;
    const rate = (v, steps) => (typeof v !== 'number' ? null : v >= steps[0] ? 'excellent' : v >= steps[1] ? 'good' : v >= steps[2] ? 'fair' : 'slow');
    const {seq_q8: seq, rnd_q1: rnd} = t.results;
    const slower = typeof seq?.read?.mbps === 'number' && typeof seq?.write?.mbps === 'number' ? Math.min(seq.read.mbps, seq.write.mbps) : null;
    const hints = [];
    const hw = d.windows?.hw ?? {};
    const lanes = (s, w) => PCIE_GEN[s] * w;
    if (d.kind === 'nvme' && lanes(hw.link_speed, hw.link_width) < lanes(hw.max_link_speed, hw.max_link_width))
        hints.push({code: 'pcie', params: {now: `PCIe ${PCIE_GEN[hw.link_speed]} x${hw.link_width}`, max: `PCIe ${PCIE_GEN[hw.max_link_speed]} x${hw.max_link_width}`}});
    const gbps = s => parseFloat(s);
    if (d.bus !== 'usb' && gbps(d.link_speed) < gbps(d.max_link_speed) && gbps(d.link_speed) < 6)
        hints.push({code: 'sata', params: {now: d.link_speed, max: d.max_link_speed}});
    if (d.usb?.speed === 480)
        hints.push({code: 'usb2', params: {}});
    const limit = d.temperature?.warn_limit;
    if (limit > 0 && t.temp_max >= limit)
        hints.push({code: 'hot', params: {temp: t.temp_max}});
    const vol = d.bench_volume;
    if (d.media === 'ssd' && vol?.size > 0 && vol.free / vol.size < 0.1)
        hints.push({code: 'full', params: {}});
    const drop = benchTrend(d.test_log);
    if (drop >= 25)
        hints.push({code: 'slower', params: {drop}});
    return {everyday: rate(rnd?.read?.mbps, [50, 20, 5]), large: rate(slower, [2500, 400, 100]), hints};
}

/** How much slower the last test is than the best earlier one of the same kind (percent), or null. */
export function flashTrend(log) {
    let worst = null;
    for (const [type, field] of [['read', 'avg'], ['speed', 'read'], ['speed', 'write']]) {
        const vals = (log ?? []).filter(e => e.type === type && typeof e[field] === 'number' && e[field] > 0).map(e => e[field]);
        if (vals.length < 2)
            continue;
        const best = Math.max(...vals.slice(0, -1));
        const drop = Math.round((best - vals[vals.length - 1]) / best * 100);
        if (worst === null || drop > worst)
            worst = drop;
    }
    return worst;
}

/**
 * SD speed classes the measured speeds meet (MB/s = 10^6 bytes/s). Sequential write for
 * Class 2–10, UHS U1 / U3 and Video V6–V90; random 4 KiB IOPS (+10 MB/s) for A1 / A2.
 */
export function speedClasses(sp, steady = null) {
    // the video / UHS classes promise a minimum speed: the speed after the drive's fast
    // cache (capacity test) when it is known
    const w = typeof steady === 'number' && typeof sp?.seq_write === 'number' ? Math.min(sp.seq_write, steady) : sp?.seq_write;
    const out = [];
    if (typeof w !== 'number')
        return out;
    const cls = [10, 6, 4, 2].find(c => w >= c);
    if (cls)
        out.push(`Class ${cls}`);
    if (w >= 30)
        out.push('U3');
    else if (w >= 10)
        out.push('U1');
    const v = [90, 60, 30, 10, 6].find(c => w >= c);
    if (v)
        out.push(`V${v}`);
    const [r, ww] = [sp.iops_read, sp.iops_write];
    if (typeof r === 'number' && typeof ww === 'number' && w >= 10) {
        if (r >= 4000 && ww >= 2000)
            out.push('A2');
        else if (r >= 1500 && ww >= 500)
            out.push('A1');
    }
    return out;
}

/** Where the last partition / volume ends on the disk (bytes), or null when unknown. */
export function partitionEnd(d) {
    const ends = [];
    for (const v of d.volumes ?? []) {
        if (typeof v.end === 'number')
            ends.push(v.end);
    }
    for (const s of d.partitions?.segments ?? []) {
        if (s.kind === 'part' && typeof s.start === 'number' && typeof s.size === 'number')
            ends.push(s.start + s.size);
    }
    return ends.length ? Math.max(...ends) : null;
}

/**
 * Real storage of a fake drive and whether its partitions already fit inside it (after
 * the repair, or partitioned like that by hand): {real, limited} or null when not fake.
 */
export function fakeInfo(d) {
    const ft = d.flash_tests ?? {};
    const q = finished(ft.quick), cap = finished(ft.capacity);
    const capOk = cap?.verdict === 'ok' && (!q || (cap.finished ?? 0) >= (q.finished ?? 0));
    let real = null;
    if (cap?.verdict === 'fake')
        real = cap.real_estimate;
    else if (q?.verdict === 'fake' && !capOk)
        real = q.real_bytes ?? q.wrap_at;
    else
        return null;
    const end = partitionEnd(d);
    return {real, limited: typeof real === 'number' && end !== null && end <= real};
}

/** Health of a flash drive / memory card (no SMART): Windows checks, write protection,
 *  the quick check, capacity test and read test, the speed trend and the USB ids. */
export function flashHealth(d) {
    const {issues, ded: base} = windowsChecks(d, true);
    let ded = base;
    const add = (severity, code, params = {}, cost = 0) => {
        issues.push({severity, code, params});
        ded += cost;
    };
    if (d.write_protected)
        add('warning', 'write_protected', {}, 20);
    const ft = d.flash_tests ?? {};
    const q = finished(ft.quick), cap = finished(ft.capacity);
    // a newer capacity test that passed overrules what the quick check suspected
    const capOk = cap?.verdict === 'ok' && (!q || (cap.finished ?? 0) >= (q.finished ?? 0));
    const fake = fakeInfo(d);
    if (fake?.limited)
        add('warning', 'fake_capacity_limited', {size: fake.real}, 30); // safe to use, but not what was sold
    else if (fake)
        add('critical', 'fake_capacity', {size: fake.real}, 100);
    else if (cap?.verdict === 'errors')
        add('critical', 'write_verify_errors', {size: cap.bad}, 60);
    else if (q?.verdict === 'suspect' && !capOk)
        add('warning', 'fake_suspect', {}, 20);
    else if (q?.verdict === 'errors')
        add('warning', 'quick_unreadable', {count: q.failed}, 20);
    const rt = finished(d.read_test);
    if (rt && rt.slow > Math.max(5, (rt.chunks ?? 0) * 0.01))
        add('warning', 'readtest_slow', {count: rt.slow}, 15);
    const drop = flashTrend(d.test_log);
    if (drop !== null && drop >= 30)
        add('info', 'flash_slower', {pct: drop});
    const brand = brandCheck(d);
    if (brand)
        add('warning', brand[0], brand[1]);
    const tested = rt || q || cap;
    if (!tested)
        issues.push({severity: 'info', code: 'flash_untested', params: {}});
    const [lvl, score] = level(issues, Math.max(0, 100 - ded));
    return {score, level: lvl, issues: issues.sort(bySeverity)};
}

/** States of a disk or array that are fine / that mean failure. */
const RAID_OK = /^(ok|online|optimal|spare|hot spare|unconfigured)$/i;
const RAID_BAD = /fail|offline|faulted|unavail|suspended|missing|removed/i;

/** Health of a RAID logical drive from the disks behind it. RAID 0 keeps no copy, so a
 *  failing disk puts the whole array at risk; a redundant array is degraded (warning). */
export function raidHealth(d, all) {
    const r = d.raid ?? {};
    const issues = [];
    const add = (severity, code, params = {}) => issues.push({severity, code, params});
    if (r.tool_missing) {
        add('info', r.tool_missing === 'storcli' ? 'raid_tool_missing_storcli' : 'raid_tool_missing');
        return {score: null, level: 'unknown', issues};
    }
    const members = (r.members ?? []).map(k => all.find(x => x.key === k)).filter(Boolean);
    if (!members.length) {
        add('info', 'raid_no_members');
        return {score: null, level: 'unknown', issues};
    }
    const raid0 = /^raid\s*0$/i.test(String(r.level ?? '').trim());
    const st = String(r.status ?? '').trim();
    if (st && !/^ok$/i.test(st))
        add(RAID_BAD.test(st) ? 'critical' : 'warning', 'raid_volume_status', {status: st});
    // software RAID: the state of each disk in the array
    for (const [k, s] of Object.entries(r.member_status ?? {})) {
        if (RAID_OK.test(String(s)))
            continue;
        const m = members.find(x => x.key === k);
        add(RAID_BAD.test(String(s)) && raid0 ? 'critical' : 'warning', 'raid_member_status', {name: m?.model || m?.name || k, status: s});
    }
    let score = 100, known = false;
    for (const m of members) {
        const h = m.health ?? {};
        if (typeof h.score === 'number') {
            score = Math.min(score, h.score);
            known = true;
        }
        if (h.level === 'warning' || h.level === 'critical')
            add(h.level === 'critical' && !raid0 ? 'warning' : h.level, 'raid_member_problem', {name: m.model || m.name});
    }
    add('info', 'raid_volume', {level: r.level || 'RAID', controller: r.controller || '', count: members.length});
    if (raid0)
        add('info', 'raid0_risk');
    const sev = new Set(issues.map(i => i.severity));
    const lv = sev.has('critical') ? 'critical' : sev.has('warning') ? 'warning' : known ? 'good' : 'unknown';
    if (lv === 'critical')
        score = Math.min(score, 30);
    issues.sort(bySeverity);
    return {score: known ? score : null, level: lv, issues};
}

/** Normalize a whole state object. States from the old Python collector (no
 *  `format: "raw"`) are already normalized and returned unchanged. */
export function normalizeState(state) {
    if (!state || state.format !== 'raw')
        return state;
    const disks = (state.disks ?? []).map(normalizeDisk);
    for (const d of disks) {
        if (d.raid)
            d.health = raidHealth(d, disks);
    }
    return {...state, disks};
}
