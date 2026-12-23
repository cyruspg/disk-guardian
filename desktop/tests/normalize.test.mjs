// Tests the SMART analysis (extension/lib/normalize.js) on saved smartctl samples:
//   node --test tests/
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync, readdirSync, existsSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
import path from 'node:path';

import {parseSmart, evaluate, normalizeDisk, normalizeState, speedClasses, fakeInfo,
    smartHistory, historyNow, historyChanges, historyGrowth, lifeEstimate} from '../../extension/lib/normalize.js';
import {hasSmart} from '../../extension/lib/format.js';

const here = path.dirname(fileURLToPath(import.meta.url));
const fixtures = path.join(here, 'fixtures');
const files = readdirSync(fixtures).filter(f => f.endsWith('.json') && !f.endsWith('.expected.json'));

/** Same steps as the former collector's --parse mode. */
function jsParse(js) {
    const d = parseSmart(js);
    d.temperature = d.temperature_smart;
    delete d.temperature_smart;
    d.kind = d.protocol === 'NVMe' ? 'nvme' : d.protocol === 'SCSI' ? 'sas' : (d.rotation_rate ?? 0) > 0 ? 'hdd' : 'ssd';
    d.health = evaluate(d);
    return d;
}

// Reference results (*.expected.json) were produced by the former Python collector
// (`linuxhealth-collector.py --parse`) and pin the analysis down.
for (const f of files) {
    const exp = path.join(fixtures, f.replace(/\.json$/, '.expected.json'));
    test(`analysis matches reference: ${f}`, {skip: !existsSync(exp) && 'no reference'}, () => {
        const js = JSON.parse(readFileSync(path.join(fixtures, f), 'utf8'));
        const expected = JSON.parse(readFileSync(exp, 'utf8'));
        assert.deepEqual(JSON.parse(JSON.stringify(jsParse(js))), expected);
    });
}

test('raw disk from the Windows / macOS collector', () => {
    const raw = JSON.parse(readFileSync(path.join(fixtures, 'nvme.json'), 'utf8'));
    const d = normalizeDisk({
        name: '/dev/nvme0', path: '/dev/nvme0', dev_type: 'nvme', key: 'CY0AN123456789',
        smart: {error: null, standby: false}, smart_updated: 1700000000,
        temperature: {current: 31, source: 'smart', updated: 1700000000, history: [[1, 30], [2, 31]], min_24h: 30, max_24h: 31},
        raw,
    });
    assert.equal(d.name, 'nvme0');
    assert.equal(d.kind, 'nvme');
    assert.equal(d.temperature.current, 31);
    assert.equal(d.temperature.warn_limit, 84);
    assert.equal(d.life_remaining, 99);
    assert.equal(d.health.level, 'good');
    assert.equal(d.health.score, 99);
});

test('sleeping disk that was never read', () => {
    const d = normalizeDisk({name: '/dev/sdb', path: '/dev/sdb', dev_type: 'sat', smart: {standby: true}, temperature: {current: null, standby: true}, raw: null});
    assert.equal(d.bus, null);
    assert.equal(d.health.level, 'unknown');
    assert.equal(d.health.issues[0].code, 'not_read_standby');
    assert.equal(hasSmart(d), true, 'a sleeping disk keeps its SMART tab');
    assert.equal(hasSmart(normalizeDisk({name: '/dev/sdd', path: '/dev/sdd', dev_type: 'sat', smart: {}, smart_checked: true, temperature: {}, raw: null})), false,
        'no SMART tab for a USB bridge without SMART passthrough');
});

test('failing HDD is critical', () => {
    const js = JSON.parse(readFileSync(path.join(fixtures, 'hdd_bad.json'), 'utf8'));
    const d = jsParse(js);
    assert.equal(d.health.level, 'critical');
    assert.equal(d.self_test.running, true);
    assert.equal(d.self_test.remaining, 90);
});

test('USB flash drive: no SMART, health from Windows checks + read test', () => {
    const raw = JSON.parse(readFileSync(path.join(fixtures, 'usb_flash.json'), 'utf8'));
    const win = {number: 2, size: 61530439680, bus_type: 'USB', health: 'Healthy', status: 'Online',
        events: {bad_blocks: 0, controller: 0, paging: 11, retried: 0},
        volumes: [{letter: 'E:', label: '', fs: 'FAT32', size: 61513662464, free: 60000000000, health: 'Healthy'}]};
    const base = {name: '/dev/sdc', path: '/dev/sdc', dev_type: 'scsi', key: '/dev/sdc', smart: {}, smart_updated: 1, temperature: {}, raw, windows: win};
    const d = normalizeDisk(base);
    assert.equal(d.kind, 'flash');
    assert.equal(d.bus, 'usb');
    assert.deepEqual(d.drive_letters, ['E:']);
    assert.equal(d.smart.available, false);
    assert.equal(hasSmart(d), false, 'no SMART tab for a flash drive');
    assert.equal(d.health.level, 'warning');
    assert.equal(d.health.score, 79);
    assert.deepEqual(d.health.issues.map(i => i.code), ['disk_io_errors', 'flash_untested']);

    const tested = normalizeDisk({...base, windows: {...win, events: {}}, read_test: {running: false, errors: 3, finished: 2}});
    assert.equal(tested.health.level, 'critical');
    assert.equal(tested.health.issues[0].code, 'readtest_errors');

    const clean = normalizeDisk({...base, windows: {...win, events: {}}, read_test: {running: false, errors: 0, finished: 2}});
    assert.equal(clean.health.level, 'good');
    assert.equal(clean.health.score, 100);
    assert.equal(clean.health.issues.length, 0);
});

test('flash drive: fake capacity, write protection, slow areas, brand and SD card checks', () => {
    const raw = JSON.parse(readFileSync(path.join(fixtures, 'usb_flash.json'), 'utf8'));
    const win = {number: 2, size: 128e9, bus_type: 'USB', health: 'Healthy', events: {}, volumes: [], writable: true,
        hw: {hwid: 'USB\\VID_0781&PID_5567&REV_0100'}};
    const base = {name: '/dev/sdc', path: '/dev/sdc', dev_type: 'scsi', key: 'K', smart: {}, smart_updated: 1, temperature: {}, raw, windows: win};
    const codes = d => d.health.issues.map(i => i.code);

    const ok = normalizeDisk({...base, flash_tests: {quick: {running: false, verdict: 'ok', finished: 5}}});
    assert.equal(ok.usb.vid, '0781');
    assert.equal(ok.usb.vendor.name, 'SanDisk');
    assert.equal(ok.health.score, 100);
    assert.deepEqual(codes(ok), []);

    // the quick check saw a wrap-around at 16 GiB
    const fake = normalizeDisk({...base, flash_tests: {quick: {running: false, verdict: 'fake', wrap_at: 16 * 2 ** 30, finished: 5}}});
    assert.equal(fake.health.level, 'critical');
    assert.equal(fake.health.score, 0);
    assert.deepEqual(fake.health.issues[0].params, {size: 16 * 2 ** 30});
    // ... and a newer capacity test that passed clears it
    const cleared = normalizeDisk({...base, flash_tests: {quick: {running: false, verdict: 'fake', wrap_at: 1, finished: 5},
        capacity: {running: false, verdict: 'ok', finished: 9}}});
    assert.equal(cleared.health.level, 'good');
    // the capacity test found scattered data loss; a stopped test counts for nothing
    const lossy = normalizeDisk({...base, flash_tests: {capacity: {running: false, verdict: 'errors', bad: 4096, finished: 9}}});
    assert.deepEqual(codes(lossy), ['write_verify_errors']);
    const stopped = normalizeDisk({...base, flash_tests: {capacity: {running: false, aborted: true, verdict: 'aborted'}}});
    assert.deepEqual(codes(stopped), ['flash_untested']);

    const locked = normalizeDisk({...base, windows: {...win, writable: false}, read_test: {running: false, errors: 0, slow: 40, chunks: 1000, finished: 2}});
    assert.deepEqual(codes(locked), ['write_protected', 'readtest_slow']);
    assert.equal(locked.health.score, 65);

    // a "SanDisk" whose USB id is a cheap controller's / unregistered
    const raw2 = {...raw, scsi_vendor: 'SanDisk', scsi_product: 'Ultra', model_name: 'SanDisk Ultra'};
    const fakeBrand = normalizeDisk({...base, raw: raw2, windows: {...win, hw: {hwid: 'USB\\VID_1E3D&PID_2093'}}, read_test: {running: false, errors: 0, finished: 2}});
    assert.deepEqual(codes(fakeBrand), ['brand_mismatch']);
    const generic = normalizeDisk({...base, windows: {...win, hw: {hwid: 'USB\\VID_ABCD&PID_1234'}}, read_test: {running: false, errors: 0, finished: 2}});
    assert.deepEqual(codes(generic), ['usb_fake_id']);

    // trend: the last read test is half as fast as the best earlier one
    const slower = normalizeDisk({...base, read_test: {running: false, errors: 0, finished: 2},
        test_log: [{type: 'read', avg: 40}, {type: 'read', avg: 38}, {type: 'read', avg: 20}]});
    assert.deepEqual(slower.health.issues.map(i => [i.code, i.params.pct]), [['flash_slower', 50]]);

    // SD card in a built-in reader (Windows bus type SD) / Linux mmcblk
    const sd = normalizeDisk({name: '/dev/sdd', path: '/dev/sdd', key: 'S', smart: {}, temperature: {},
        windows: {number: 3, size: 64e9, bus_type: 'SD', events: {}, volumes: []}});
    assert.equal(sd.kind, 'flash');
    assert.equal(sd.is_card, true);
    const mmc = normalizeDisk({name: 'mmcblk0', path: '/dev/mmcblk0', key: 'M', smart: {}, temperature: {},
        block: {size: 32e9, ro: true, usb: null}});
    assert.equal(mmc.kind, 'flash');
    assert.equal(mmc.write_protected, true);
});

test('fake drive found by the write probe, and made safe by the repair', () => {
    const GiB = 2 ** 30;
    const quick = {running: false, verdict: 'fake', probe: 'done', real_bytes: 7 * GiB, finished: 5};
    const win = vols => ({number: 2, size: 128e9, bus_type: 'USB', events: {}, volumes: vols});
    const base = {name: '/dev/sdc', path: '/dev/sdc', key: 'K', smart: {}, temperature: {}, flash_tests: {quick}};
    // as sold: one 128 GB volume, past the real 7 GiB
    const sold = normalizeDisk({...base, windows: win([{letter: 'E:', size: 127e9, end: 128e9 - 2 ** 20}])});
    assert.deepEqual(fakeInfo(sold), {real: 7 * GiB, limited: false});
    assert.equal(sold.health.issues[0].code, 'fake_capacity');
    assert.deepEqual(sold.health.issues[0].params, {size: 7 * GiB});
    assert.equal(sold.health.score, 0);
    // repaired: the volume ends inside the real storage
    const fixed = normalizeDisk({...base, windows: win([{letter: 'E:', size: 7 * GiB - 2 ** 21, end: 7 * GiB - 2 ** 20}])});
    assert.deepEqual(fakeInfo(fixed), {real: 7 * GiB, limited: true});
    assert.equal(fixed.health.issues[0].code, 'fake_capacity_limited');
    assert.equal(fixed.health.level, 'warning');
    assert.equal(fixed.health.score, 70);
    // Linux: the partition table says where the partitions end
    const linux = normalizeDisk({...base, block: {size: 128e9},
        partitions: {segments: [{kind: 'part', start: 2 ** 20, size: 6 * GiB}, {kind: 'free', start: 6 * GiB + 2 ** 20, size: 100e9}]}});
    assert.equal(fakeInfo(linux).limited, true);
    // nothing known about the partitions: not "limited"
    assert.equal(fakeInfo(normalizeDisk({...base, windows: win([{letter: 'E:', size: 1}])})).limited, false);
    // an honest drive
    assert.equal(fakeInfo(normalizeDisk({...base, flash_tests: {quick: {running: false, verdict: 'ok', finished: 5}}})), null);
});

test('SD speed classes', () => {
    // a card that writes 40 MB/s into its cache but 8 MB/s after it: the video classes need the sustained speed
    assert.deepEqual(speedClasses({seq_write: 40}, 8), ['Class 6', 'V6']);
    assert.deepEqual(speedClasses({seq_write: 8}), ['Class 6', 'V6']);
    assert.deepEqual(speedClasses({seq_write: 35, iops_read: 2000, iops_write: 600}), ['Class 10', 'U3', 'V30', 'A1']);
    assert.deepEqual(speedClasses({seq_write: 95, iops_read: 4500, iops_write: 2100}), ['Class 10', 'U3', 'V90', 'A2']);
    assert.deepEqual(speedClasses({}), []);
});

test('SMART disk on Windows: the Windows log is listed apart and does not lower the score', () => {
    const raw = JSON.parse(readFileSync(path.join(fixtures, 'nvme.json'), 'utf8'));
    const base = {name: '/dev/sdb', path: '/dev/sdb', key: 'k', smart: {}, smart_updated: 1, temperature: {}, raw};
    const plain = normalizeDisk({...base, windows: {number: 1, bus_type: 'NVMe', health: 'Healthy', events: {}, volumes: []}});
    const d = normalizeDisk({...base, windows: {number: 1, bus_type: 'NVMe', health: 'Healthy',
        events: {bad_blocks: 2, retried: 590}, volumes: [{letter: 'D:', health: 'Unhealthy'}]}});
    assert.equal(d.kind, 'nvme');
    assert.equal(d.health.score, plain.health.score);
    assert.equal(d.health.level, plain.health.level);
    for (const code of ['disk_bad_blocks', 'disk_io_errors', 'fs_repair'])
        assert.equal(d.health.issues.find(i => i.code === code)?.scope, 'other', code);
    // health issues come first
    const firstOther = d.health.issues.findIndex(i => i.scope === 'other');
    assert.ok(d.health.issues.slice(firstOther).every(i => i.scope === 'other'));
    // Windows itself flagging the disk (from its SMART) still counts
    const bad = normalizeDisk({...base, windows: {number: 1, bus_type: 'NVMe', health: 'Unhealthy', events: {}, volumes: []}});
    assert.equal(bad.health.level, 'critical');
});

test('USB hard disk: CRC errors point at the USB cable and do not lower the score', () => {
    const raw = JSON.parse(readFileSync(path.join(fixtures, 'ata_ssd.json'), 'utf8'));
    const d = normalizeDisk({name: '/dev/sdb', path: '/dev/sdb', key: 'k', dev_type: 'sat', smart: {}, smart_updated: 1, temperature: {}, raw,
        windows: {number: 1, bus_type: 'USB', health: 'Healthy', events: {}, volumes: []}});
    const crc = d.health.issues.find(i => i.code.startsWith('crc_errors'));
    assert.equal(crc?.code, 'crc_errors_usb');
    assert.equal(crc.scope, 'other');
    assert.equal(d.health.score, 90); // same as without the CRC errors (ata_ssd.expected.json)
    assert.ok(!d.health.issues.some(i => i.scope !== 'other' && i.code.startsWith('crc')));
});

test('Linux disk: lsblk info, partitions and btrfs errors', () => {
    const raw = JSON.parse(readFileSync(path.join(fixtures, 'ata_ssd.json'), 'utf8'));
    const d = normalizeDisk({
        name: 'sda', path: '/dev/sda', key: 'S1', smart: {}, smart_updated: 1, temperature: {}, raw,
        block: {model: 'Disk', serial: 'S1', size: 500107862016, rota: false, tran: 'sata', removable: false},
        filesystems: [{name: 'sda2', fstype: 'btrfs', mounts: ['/']}],
        partitions: {table: 'gpt', count: 2, segments: []},
        btrfs: [{mount: '/', errors_total: 3, devices: [], scrub: {errors: 'no errors found'}}],
        usage: {today_hours: 2, days: []},
    });
    assert.equal(d.bus, 'sata');
    assert.equal(d.removable, false);
    assert.equal(d.partitions.count, 2);
    assert.equal(d.usage.today_hours, 2);
    assert.ok(d.health.issues.some(i => i.code === 'btrfs_errors' && i.params.count === 3));
    assert.ok(!d.health.issues.some(i => i.code === 'btrfs_scrub_errors'));
    assert.equal('_rota' in d, false);
});

test('Linux USB stick (lsblk tran usb) is a flash drive', () => {
    const raw = JSON.parse(readFileSync(path.join(fixtures, 'usb_flash.json'), 'utf8'));
    const d = normalizeDisk({name: 'sdc', path: '/dev/sdc', key: 'k', smart: {}, smart_updated: 1, temperature: {}, raw,
        block: {tran: 'usb', removable: true, size: 61530439680}});
    assert.equal(d.kind, 'flash');
    assert.equal(d.removable, true);
});

test('disk whose first SMART read is still running', () => {
    const d = normalizeDisk({name: '/dev/sdb', path: '/dev/sdb', key: 'k', smart: {scanning: true}, temperature: {current: 46}, raw: null});
    assert.equal(d.smart.pending, true);
    assert.equal(d.health.level, 'unknown');
    assert.equal(d.health.issues[0].code, 'smart_pending');
    const failed = normalizeDisk({name: '/dev/sdb', path: '/dev/sdb', key: 'k', smart_checked: 5, smart: {error: 'read_failed'}, temperature: {}, raw: null});
    assert.equal(failed.smart.pending, false);
    assert.equal(failed.health.issues[0].code, 'smart_read_failed');
});

test('temperature limits: the disk\'s own by default, the type\'s values otherwise', async () => {
    const {tempThresholds} = await import('../../extension/lib/format.js');
    const settings = o => ({get_int: k => o[k] ?? 0, get_boolean: k => Boolean(o[k])});
    const base = {'temp-warn-nvme': 65, 'temp-crit-nvme': 78, 'temp-warn-hdd': 50, 'temp-crit-hdd': 58};
    const nvme = {kind: 'nvme', temperature: {warn_limit: 82, crit_limit: 85}};
    assert.deepEqual(tempThresholds(settings({...base, 'temp-from-disk': true}), nvme), [82, 85]);
    assert.deepEqual(tempThresholds(settings({...base, 'temp-from-disk': false}), nvme), [65, 78]);
    // only a warning limit: critical stays above it
    const hdd = {kind: 'hdd', media: 'hdd', temperature: {warn_limit: 60}};
    assert.deepEqual(tempThresholds(settings({...base, 'temp-from-disk': true}), hdd), [60, 65]);
    // unbelievable values are ignored
    const odd = {kind: 'nvme', temperature: {warn_limit: 0, crit_limit: 250}};
    assert.deepEqual(tempThresholds(settings({...base, 'temp-from-disk': true}), odd), [65, 78]);
});

test('RAID logical drive: health from the disks behind the controller', () => {
    // ssacli data of a disk behind a P440ar (raid.rs pd_json)
    const member = (key, status, passed, extra = {}) => ({
        name: `P440ar · ${key}`, path: `hpssa:0:${key}`, key, raid_member: {label: `P440ar · ${key}`, source: 'ssacli'},
        smart_updated: 1, smart_checked: 1,
        raw: {
            device: {type: 'ssacli', protocol: 'SCSI'}, model_name: 'HP EG0600FBVFP', serial_number: key,
            smart_support: {available: true, enabled: true}, smart_status: {passed}, rotation_rate: 10000,
            temperature: {current: 31}, disk_guardian: {source: 'ssacli', status, ...extra},
        },
    });
    const volume = level => ({
        name: 'sdb', path: '/dev/sdb', key: 'vol', smart_checked: 1, smart: {error: null},
        raid: {controller: 'Smart Array P440ar', level, status: 'OK', members: ['S1', 'S2']},
    });
    let st = normalizeState({format: 'raw', disks: [volume('RAID 0'), member('S1', 'OK', true), member('S2', 'OK', true)]});
    let v = st.disks[0];
    assert.equal(v.health.level, 'good');
    assert.equal(v.health.score, 100);
    assert.ok(v.health.issues.some(i => i.code === 'raid0_risk'));
    assert.equal(hasSmart(v), false);

    // the controller's SMART trip ("Predictive Failure") fails the disk and, in RAID 0, the array
    st = normalizeState({format: 'raw', disks: [volume('RAID 0'), member('S1', 'OK', true), member('S2', 'Predictive Failure', false)]});
    assert.equal(st.disks[2].health.level, 'critical');
    assert.equal(st.disks[0].health.level, 'critical');
    assert.ok(st.disks[0].health.issues.some(i => i.code === 'raid_member_problem'));
    // a redundant array is only degraded
    st = normalizeState({format: 'raw', disks: [volume('RAID 1+0'), member('S1', 'OK', true), member('S2', 'Failed', false)]});
    assert.equal(st.disks[0].health.level, 'warning');

    // SSD wear from the controller; a rebuild is a warning on the disk
    const ssd = normalizeDisk(member('S3', 'Rebuilding', true, {life_remaining: 97}));
    assert.equal(ssd.life_remaining, 97);
    assert.ok(ssd.health.issues.some(i => i.code === 'raid_disk_status' && i.params.status === 'Rebuilding'));

    // Windows without ssacli
    const blind = normalizeState({format: 'raw', disks: [{...volume('RAID 0'), raid: {tool_missing: true, members: []}}]}).disks[0];
    assert.equal(blind.health.issues[0].code, 'raid_tool_missing');
});

test('software RAID (md / ZFS) and MegaRAID media errors', () => {
    const disk = (key, extra = {}) => ({
        name: key, path: `/dev/${key}`, key, smart_updated: 1, smart_checked: 1,
        raw: {device: {type: 'sat', protocol: 'ATA'}, model_name: `WDC ${key}`, serial_number: key,
            smart_support: {available: true, enabled: true}, smart_status: {passed: true}, rotation_rate: 7200, ...extra},
    });
    const md = {name: 'md0', path: '/dev/md0', key: '/dev/md0', model: 'md0', smart_checked: 1,
        raid: {controller: 'Linux software RAID (md)', level: 'RAID 1', status: 'Degraded', members: ['sda', 'sdb'],
            member_status: {sda: 'OK', sdb: 'Failed'}}};
    const st = normalizeState({format: 'raw', disks: [md, disk('sda'), disk('sdb')]});
    const v = st.disks[0];
    assert.equal(v.kind, 'raid');
    assert.equal(v.health.level, 'warning'); // a mirror with one disk out is degraded, not lost
    assert.ok(v.health.issues.some(i => i.code === 'raid_member_status' && i.params.status === 'Failed'));
    assert.ok(v.health.issues.some(i => i.code === 'raid_volume_status'));

    const pool = {...md, raid: {...md.raid, level: 'ZFS raidz1', status: 'FAULTED', member_status: {}}};
    assert.equal(normalizeState({format: 'raw', disks: [pool, disk('sda'), disk('sdb')]}).disks[0].health.level, 'critical');

    // MegaRAID / PERC disk through storcli: media errors, HDD without an rpm
    const mr = normalizeDisk({name: 'PERC · 32:0', path: 'storcli:c0/e32/s0', key: 'W0K1', smart_updated: 1, smart_checked: 1,
        raw: {device: {type: 'storcli', protocol: 'SCSI'}, model_name: 'SEAGATE ST600MM0088', smart_support: {available: true, enabled: true},
            smart_status: {passed: true}, disk_guardian: {source: 'storcli', status: 'OK', media: 'hdd', media_errors: 3}}});
    assert.equal(mr.media, 'hdd');
    assert.equal(mr.health.level, 'warning');
    assert.ok(mr.health.issues.some(i => i.code === 'raid_media_errors' && i.params.count === 3));
});

test('surface test: repaired sectors are a warning until the next clean test, on every system', () => {
    const load = f => JSON.parse(readFileSync(new URL(`./fixtures/${f}`, import.meta.url)));
    const disk = rt => normalizeDisk({name: 'sda', path: '/dev/sda', key: 'K', smart: {}, smart_updated: 1, temperature: {}, raw: load('ata_ssd.json'), read_test: rt,
        repair: {blocked: null, size: 1000, areas: 1, smart: 0}});
    const clean = disk({running: false, errors: 0, finished: 2});
    const bad = disk({running: false, errors: 2, finished: 2});
    const repaired = disk({running: false, errors: 0, repaired: 3, finished: 2});
    assert.equal(bad.health.issues[0].code, 'readtest_errors');
    assert.equal(bad.health.level, 'critical');
    const issue = repaired.health.issues.find(i => i.code === 'readtest_repaired');
    assert.deepEqual([issue.severity, issue.params.count], ['warning', 3]);
    assert.equal(repaired.health.score, clean.health.score - 10);
    assert.ok(!clean.health.issues.some(i => i.code.startsWith('readtest')));
    assert.equal(disk({running: true, errors: 2}).health.score, clean.health.score);
    assert.equal(bad.repair.areas, 1);
});

test('secure erase: only drives the collector offers it for have it', () => {
    const disk = x => normalizeDisk({name: 'nvme0n1', path: '/dev/nvme0n1', key: 'K', smart: {}, temperature: {}, ...x});
    assert.equal(disk({}).erase, null); // an older collector
    assert.equal(disk({erase: null}).erase, null);
    assert.equal(disk({erase: {blocked: null}}).erase, null);
    assert.deepEqual(disk({erase: {blocked: 'boot', methods: ['block'], size: 1}}).erase.methods, ['block']);
});

// ------------------------------------------------------------------ benchmark

const benchRun = (at, r, w, rnd) => ({type: 'bench', at, seq_q8: [r, w], seq_q1: [r, w], rnd_q32: [500, 500], rnd_q1: [rnd, 100]});
const benchDisk = (r, w, rnd, extra = {}) => {
    const v = mbps => ({mbps, iops: 1, us: 1, p99: 1});
    return {kind: 'nvme', media: 'ssd', bus: 'nvme', flash_tests: {bench: {running: false, finished: 9, results: {
        seq_q8: {read: v(r), write: v(w)}, rnd_q1: {read: v(rnd), write: v(100)}}, ...extra.bench}}, ...extra};
};

test('benchmark: what the numbers mean', async () => {
    const {benchVerdict} = await import('../../extension/lib/normalize.js');
    const rates = (...a) => {
        const {everyday, large, hints} = benchVerdict(benchDisk(...a));
        assert.deepEqual(hints, []);
        return [everyday, large];
    };
    assert.deepEqual(rates(7000, 6000, 80), ['excellent', 'excellent']); // NVMe
    assert.deepEqual(rates(560, 520, 35), ['good', 'good']);             // SATA SSD
    assert.deepEqual(rates(220, 210, 0.7), ['slow', 'fair']);            // hard disk
    assert.deepEqual(rates(300, 40, 6), ['fair', 'slow']);               // USB stick
    assert.equal(benchVerdict({flash_tests: {}}), null);
    assert.equal(benchVerdict({flash_tests: {bench: {running: false, aborted: true, results: {}}}}), null);
});

test('benchmark: hints about what holds the drive back', async () => {
    const {benchVerdict} = await import('../../extension/lib/normalize.js');
    const codes = extra => benchVerdict(benchDisk(3500, 3000, 60, extra)).hints.map(h => h.code);
    const hw = (link_speed, link_width) => ({windows: {hw: {link_speed, link_width, max_link_speed: 4, max_link_width: 4}}});
    assert.deepEqual(codes(hw(3, 4)), ['pcie']);
    assert.deepEqual(codes(hw(4, 2)), ['pcie']);
    assert.deepEqual(codes(hw(4, 4)), []);
    assert.deepEqual(benchVerdict(benchDisk(3500, 3000, 60, hw(3, 4))).hints[0].params, {now: 'PCIe 3.0 x4', max: 'PCIe 4.0 x4'});
    assert.deepEqual(codes({link_speed: '3.0 Gb/s', max_link_speed: '6.0 Gb/s'}), ['sata']);
    assert.deepEqual(codes({link_speed: '6.0 Gb/s', max_link_speed: '6.0 Gb/s'}), []);
    assert.deepEqual(codes({usb: {speed: 480}}), ['usb2']);
    assert.deepEqual(codes({temperature: {warn_limit: 80}, bench: {temp_max: 81}}), ['hot']);
    assert.deepEqual(codes({temperature: {warn_limit: 80}, bench: {temp_max: 60}}), []);
    assert.deepEqual(codes({bench_volume: {free: 5, size: 100}}), ['full']);
    assert.deepEqual(codes({test_log: [benchRun(1, 7000, 6000, 80), benchRun(2, 3500, 3000, 60)]}), ['slower']);
});

test('benchmark: compared with the best earlier run', async () => {
    const {benchTrend} = await import('../../extension/lib/normalize.js');
    assert.equal(benchTrend([]), null);
    assert.equal(benchTrend([benchRun(1, 7000, 6000, 80)]), null);
    assert.equal(benchTrend([benchRun(1, 7000, 6000, 80), benchRun(2, 7100, 6100, 81)]), 0);
    // in any order; other tests do not count
    assert.equal(benchTrend([benchRun(3, 7000, 3000, 80), {type: 'speed', at: 4, read: 1}, benchRun(1, 7000, 6000, 80), benchRun(2, 6900, 4000, 79)]), 50);
});

// ------------------------------------------------------------------ long-term history

const sample = f => {
    const v = JSON.parse(readFileSync(path.join(fixtures, f), 'utf8'));
    return v.raw && typeof v.raw === 'object' ? v.raw : v;
};
const asDisk = raw => normalizeDisk({key: 'X', name: 'sda', raw, smart_updated: 5e8, smart_checked: 5e8, smart: {}, temperature: {min_24h: 30, max_24h: 40}});
/** The line smartlog.rs writes for a smartctl result. */
const logLine = (raw, t, d) => {
    const l = {t, d, ok: raw.smart_status?.passed, poh: 100};
    const table = raw.ata_smart_attributes?.table, nv = raw.nvme_smart_health_information_log;
    if (table)
        l.ata = Object.fromEntries(table.map(a => [a.id, [a.value, a.raw.value]]));
    else if (nv)
        l.nvme = nv;
    return l;
};

for (const f of ['ata_ssd.json', 'hdd_bad.json', 'nvme.json']) {
    test(`the history gives the same score as the reading itself: ${f}`, () => {
        const raw = sample(f), d = asDisk(raw);
        const line = {...logLine(raw, 4e8, '2026-01-01'), poh: 1e9};
        const [p] = smartHistory(d, JSON.stringify(line));
        assert.equal(p.score, historyNow(d).score);
        assert.deepEqual(p.errors, historyNow(d).errors);
    });
}

test('history: errors that appear lower the score from that day on, and are listed', () => {
    const raw = sample('hdd_bad.json'), d = asDisk(raw);
    const day = (n, pending) => {
        const l = logLine(raw, 4e8 + n * 86400, `2026-01-0${n}`);
        for (const id of [5, 187, 196, 197, 198, 199, 10, 184])
            if (l.ata[id])
                l.ata[id][1] = 0;
        l.ata[197] = [100, pending];
        l.ok = true;
        return JSON.stringify(l);
    };
    const pts = smartHistory(d, [day(1, 0), day(2, 0), '{"t": 15', day(3, 8), ''].join('\n'));
    assert.equal(pts.length, 3);
    assert.equal(pts[0].score, pts[1].score);
    assert.ok(pts[2].score < pts[1].score, JSON.stringify(pts));
    assert.deepEqual(historyChanges(pts), [{t: pts[2].t, key: 'pending', from: 0, to: 8}]);
});

test('history: growth per day and per week', () => {
    const noon = n => new Date(2026, 2, 20 + n, 12).getTime() / 1000; // over a change to summer time
    const pts = [0, 1, 2, 5, 14].map(n => ({t: noon(n), written: n * 100}));
    const days = historyGrowth(pts, 'written');
    assert.deepEqual(days.map(x => x.v), [100, 100, 300, 0, 0, 900, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert.equal(new Date(days[14].t * 1000).getHours(), 0);
    assert.deepEqual(historyGrowth(pts, 'written', 7).map(x => x.v), [1400, 0, 0]);
    // a counter that starts again does not count backwards
    assert.deepEqual(historyGrowth([{t: noon(0), poh: 50}, {t: noon(1), poh: 3}, {t: noon(2), poh: 9}], 'poh').map(x => x.v), [0, 6, 0]);
    assert.deepEqual(historyGrowth([], 'poh'), []);
});

test('history: SSD wear that was not recorded at first', () => {
    const d = {...asDisk(sample('ata_ssd.json')), life_source: 'devstat', life_remaining: 80};
    const line = (t, used) => JSON.stringify({t, d: 'x', ok: true, ata: {9: [99, 1]}, ...(used === undefined ? {} : {used})});
    assert.deepEqual(smartHistory(d, [line(1), line(2, 10), line(3)].join('\n')).map(p => p.life), [90, 90, 80]);
});

// ------------------------------------------------------------------ SSD life estimate

{
    const DAY = 86400, T = 1.8e9, TB = 1e12;
    const ssd = (used, o = {}) => ({kind: 'nvme', life_remaining: 100 - used, life_source: 'nvme', data_written: 100 * TB, data_approx: false, power_on_hours: 5000, smart_updated: T, ...o});
    // `n` days of history with `perDay` bytes a day, up to the 100 TB of today
    const hist = (n, perDay, gap = () => false) => Array.from({length: n + 1}, (_x, i) => n - i).filter(i => !gap(i))
        .map(i => ({t: T - i * DAY, written: 100 * TB - i * perDay, poh: 5000 - i * 4}));

    test('life: time left between used and used + 1 percent', () => {
        // 20 % used by 100 TB: 400 TB left (376 TB when it is nearly 21 %), at 0.2 TB a day
        const e = lifeEstimate(ssd(20), hist(60, 0.2 * TB));
        assert.equal(e.state, 'time');
        assert.equal(Math.round(e.high), 2000);
        assert.equal(Math.round(e.low), Math.round(100 * 79 / 21 / 0.2));
        assert.ok(e.bytes > 376 * TB && e.bytes < 400 * TB);
        assert.equal(e.since, T - 60 * DAY);
    });

    test('life: weeks switched off count as calendar time, old habits do not', () => {
        const pts = hist(60, 0.2 * TB, i => i > 20 && i < 40);
        assert.equal(Math.round(lifeEstimate(ssd(20), pts).high), 2000);
        const old = [{t: T - 900 * DAY, written: 0, poh: 0}, ...hist(180, 0.2 * TB)];
        assert.equal(Math.round(lifeEstimate(ssd(20), old).high), 2000);
    });

    test('life: a short history falls back to the two weeks of daily use, a new disk waits', () => {
        const date = i => { const x = new Date((T - i * DAY) * 1000); return [x.getFullYear(), x.getMonth() + 1, x.getDate()].map(v => String(v).padStart(2, '0')).join('-'); };
        const days = n => ({days: Array.from({length: n}, (_x, i) => ({date: date(n - 1 - i), hours: 5, written: 0.2 * TB}))});
        const e = lifeEstimate(ssd(20, {usage: days(14)}), hist(1, TB));
        assert.equal(e.state, 'time');
        assert.ok(e.high > 1850 && e.high <= 2010, String(e.high));
        assert.equal(lifeEstimate(ssd(20, {usage: days(3)}), hist(1, TB)).state, 'wait');
        assert.equal(lifeEstimate(ssd(20)).state, 'wait');
    });

    test('life: no number where there is none to give', () => {
        const h = hist(60, 0.2 * TB);
        assert.equal(lifeEstimate(ssd(3), h).state, 'more');
        assert.equal(lifeEstimate(ssd(0, {data_written: 5 * TB}), h).state, 'new');
        assert.equal(lifeEstimate(ssd(0, {data_written: 5 * TB}), h).bytes, null);
        assert.equal(lifeEstimate(ssd(100), h).state, 'spent');
        assert.equal(lifeEstimate(ssd(99), h).low, 0);
        assert.equal(lifeEstimate(ssd(20), h.map(p => ({...p, written: 9, poh: 9}))).state, 'wait');
        assert.equal(lifeEstimate(ssd(20, {life_source: 'attr232'}), h), null);
        assert.equal(lifeEstimate(ssd(20, {kind: 'hdd'}), h), null);
        assert.equal(lifeEstimate(ssd(20, {life_remaining: null}), h), null);
    });

    test('life: power-on hours when the bytes written are not known, no bytes when their unit is not', () => {
        const h = hist(60, 0.2 * TB);
        const e = lifeEstimate(ssd(50, {data_written: null}), h);
        assert.equal(e.bytes, null);
        assert.equal(Math.round(e.high), 1250); // 5000 hours more at 4 a day
        const approx = lifeEstimate(ssd(20, {data_approx: true}), h);
        assert.deepEqual([approx.bytes, Math.round(approx.high)], [null, 2000]);
    });
}

// ------------------------------------------------------------------ a drive locked with a password

test('a locked drive says so, and keeps its health score', () => {
    const raw = sample('ata_ssd.json'), base = asDisk(raw);
    const security = o => normalizeDisk({key: 'X', name: 'sda', raw: {...raw, ata_security: o}, smart_updated: 5e8, smart: {}, temperature: {min_24h: 30, max_24h: 40},
        read_test: {running: false, errors: 900, finished: 5e8}});
    const d = security({state: 39, enabled: true, locked: true});
    assert.equal(d.password_locked, true);
    assert.deepEqual(d.health.issues.find(i => i.code === 'password_locked'), {severity: 'warning', code: 'password_locked', params: {}, scope: 'other'});
    // the reads it refused are not bad sectors
    assert.equal(d.health.issues.some(i => i.code === 'readtest_errors'), false);
    assert.equal(d.health.score, base.health.score);
    // a password that was entered, or none
    for (const o of [{state: 35, enabled: true, frozen: true, locked: false}, {state: 41, enabled: false}, undefined]) {
        const x = security(o);
        assert.equal(x.password_locked, false);
        assert.ok(x.health.issues.some(i => i.code === 'readtest_errors'));
    }
});
