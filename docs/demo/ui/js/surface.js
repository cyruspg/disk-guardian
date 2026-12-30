// Surface test: the dialog (drive, kind of test, configuration, block view, help), its
// card on the disk's page, and the start of a test. Tests that write to a drive go through
// the administrator prompt (start_write_test in app.rs).
import {_, getLanguage, fmt, esc, icon, kv, lvl, invoke, toast, sendRequest, displayName, deviceId} from './common.js';
import {confirmAsk, speedMap, took} from './flash.js';
import {surfaceScene, sceneCard} from './art.js';
import {finished} from '../lib/normalize.js';

const pct = (v, digits = 0) => `${fmt.num(v, digits)}${getLanguage() === 'fa' ? '٪' : '%'}`;
const mbs = v => (typeof v === 'number' ? _('{v} MB/s', {v: fmt.num(v, 1)}) : null);

/** impact: safe = nothing written, keep = writes but keeps the data, wipe = all data deleted */
const MODES = {
    read: {impact: 'safe', label: () => _('Read test'),
        desc: () => _('Reads the whole surface and checks that every sector is accessible and readable. Nothing is written, and problems that are found are not fixed. The speed of every block is measured: slower areas are shown darker.')},
    write: {impact: 'wipe', label: () => _('Write test'),
        desc: () => _('Overwrites the whole surface with the test pattern. The drive replaces weak sectors with spare ones while they are written. Nothing is read back: use the write + read test to be sure the data holds.')},
    write_read: {impact: 'wipe', label: () => _('Write + read test'),
        desc: () => _('Overwrites the whole surface with the test pattern, then reads everything back and compares it. The most thorough test for a new or suspicious drive.')},
    refresh: {impact: 'keep', label: () => _('Read + write + read test (refreshes the data)'),
        more: () => _('The extensive refresh (under Configuration) writes every block twice.'),
        desc: () => _('Reads every block, writes the same data back and checks it. This refreshes weak areas and old data without losing files. Sectors that stay unreadable are overwritten with zeros. Do not switch the computer off during the test.')},
    reinit: {impact: 'wipe', label: () => _('Reinitialize the disk surface'),
        desc: () => _('Overwrites the surface as many times as chosen under Configuration, the last time with zeros, and checks every sector. Afterwards the drive is empty and unpartitioned, like new.')},
    repair: {impact: 'keep', label: () => _('Disk repair (read test with sector repair)'),
        more: () => _('When it is finished, the files on the bad sectors are listed (NTFS and ext4).'),
        desc: () => _('Reads the whole surface like the read test, then repairs the bad sectors it found: each one is read again several times to save its data and is then rewritten, so the drive replaces it. Sectors that stay unreadable are overwritten with zeros.')},
    quickfix: {impact: 'keep', label: () => _('Quick Fix (repairs only the known bad sectors)'),
        more: () => `${_('It also checks the surroundings of the bad sectors and the partition table at the start and the end of the drive.')} ${_('When it is finished, the files on the bad sectors are listed (NTFS and ext4).')}`,
        desc: () => _('Repairs only the bad sectors already known from the last test and from SMART, without reading the whole drive. Each one is read again several times to save its data and is then rewritten. Takes seconds to minutes instead of hours.')},
};
const IMPACT = {
    safe: ['good', () => _('Safe: the data on the drive is not changed')],
    keep: ['warning', () => _('Keeps the data, but writes to the drive: make a backup first')],
    wipe: ['critical', () => _('DESTRUCTIVE: all data on the drive is deleted')],
};
/** the word to type before all data is deleted (the same in every language) */
const WIPE_WORD = 'DELETE';
const DEFAULTS = {from: 0, to: 100, order: 'forward', pattern: 'random', stop_errors: 0, level: 2, extensive: false};

let ctx = {settings: null, disks: () => []};
const s = {page: 'test', keys: [], multi: false, mode: 'read', shown: null, starting: false, options: {...DEFAULTS}};
const dlg = () => document.getElementById('surface-dlg');

export const modeName = m => MODES[m]?.label() ?? _('Surface test');

// ------------------------------------------------------------------ state of a disk

const runningTest = d => (d.read_test?.running ? d.read_test : d.flash_tests?.quickfix?.running ? d.flash_tests.quickfix : null);
const isBusy = d => Boolean(d.read_test?.running || Object.values(d.flash_tests ?? {}).some(t => t?.running));
const testable = () => ctx.disks().filter(d => d.read_test_supported);
const byKey = k => ctx.disks().find(d => d.key === k);
const knownBad = d => (d.repair?.areas ?? 0) + (d.repair?.smart ?? 0);
const deviceNumber = d => (Number.isInteger(d.disk_number) ? String(d.disk_number) : deviceId(d));

/** "[1]  953 GB  D: H:  Lexar SSD NM620 1TB  [serial]": left to right, so with Latin digits in Persian too */
function diskLine(d) {
    const size = d.capacity ? fmt.bytes(d.capacity).replace(/[۰-۹]/g, c => String(c.charCodeAt(0) - 0x06F0)).replace('/', '.') : null;
    return [`[${deviceNumber(d)}]`, size, d.drive_letters?.join(' ') || null,
        displayName(ctx.settings, d), d.serial ? `[${d.serial}]` : null].filter(Boolean).join('  ');
}

/** Why this test cannot run on this disk, or null. */
function blockedText(d, mode) {
    if (isBusy(d))
        return _('A test is already running on this drive.');
    if (d.password_locked)
        return _('This drive is locked with a password');
    if (mode === 'read')
        return null;
    switch (MODES[mode].impact === 'wipe' ? d.repair?.wipe_blocked ?? d.repair?.blocked : d.repair?.blocked) {
    case 'boot': return _('The computer starts from this drive, so its data cannot be deleted.');
    case 'system': return _('The system runs from this drive, so only the read test can run on it.');
    case 'readonly': return _('The drive is write-protected.');
    case null: break;
    default: return _('This test cannot run on this drive.');
    }
    if (mode === 'quickfix' && !knownBad(d))
        return _('No known bad sectors on this drive. Run the read test first, or choose Disk repair.');
    return null;
}

function errorText(e) {
    switch (e) {
    case 'busy': return _('The drive is in use. Close the files and programs that use it (on Linux, unmount it), then try again.');
    case 'disconnected':
    case 'no_answer': return _('The drive stopped answering. Check its cable or port.');
    default: return e;
    }
}

function phaseText(t) {
    const name = {
        read: () => _('Reading…'), write: () => _('Writing…'), verify: () => _('Checking what was written…'), refresh: () => _('Refreshing…'),
        slow: () => _('Checking the slow areas again…'), search: () => _('Reading the known bad areas…'), files: () => _('Looking up the files on the bad sectors…'), repair: () => _('Repairing…'),
    }[t.phase] ?? (() => _('Reading…'));
    return `${name()} ${pct(t.progress ?? 0, 1)}`;
}

/** Text and level of a finished quick fix. */
export function fixText(f) {
    const done = (f.recovered ?? 0) + (f.zeroed ?? 0) + (f.readable ?? 0);
    if (f.verdict === 'clean')
        return [_('Nothing to repair: all known bad areas can be read now'), 'good'];
    if (f.verdict === 'fixed')
        return [_('{n} sectors repaired', {n: fmt.num(done)}), 'good'];
    return [_('{n} sectors could not be repaired: the drive is failing. Copy your data off it and replace it.',
        {n: fmt.num(Math.round((f.remaining_bytes ?? 0) / 4096))}), 'critical'];
}

// ------------------------------------------------------------------ progress and result

function progress(d) {
    const t = runningTest(d);
    if (!t)
        return '';
    const span = (t.to ?? t.total ?? 0) - (t.from ?? 0);
    const facts = [
        t.type === 'quickfix' ? null : `${fmt.bytes(t.done ?? 0)} / ${fmt.bytes(span)}`, mbs(t.avg_mbps),
        t.passes > 1 ? _('Step {a} of {b}', {a: fmt.num(t.pass ?? 1), b: fmt.num(t.passes)}) : null,
        t.left > 0 ? _('{t} left', {t: took(t.left)}) : null,
        t.errors ? _('{n} unreadable areas', {n: fmt.num(t.errors)}) : null,
    ].filter(Boolean);
    return `<div class="running"><b>${esc(phaseText(t))}</b>
        <span class="bar"><i class="fill-${t.errors ? 'crit' : 'good'}" style="inline-size:${Number(t.progress) || 0}%"></i></span>
        <span class="muted">${facts.map(f => `<bdi>${esc(f)}</bdi>`).join(' · ')}</span></div>`;
}

const stopButton = d => `<button type="button" class="btn btn-pill" data-req='${esc(JSON.stringify({action: d.read_test?.running ? 'readtest_abort' : 'flashtest_abort', disk: d.key}))}'>${icon('stop')}${esc(_('Stop'))}</button>`;

const note = (text, level) => `<div class="issue issue-${lvl(level)}">${icon(level === 'good' ? 'ok' : level === 'critical' ? 'error' : 'warning')}<span>${esc(text)}</span></div>`;

function result(d) {
    const rt = d.read_test, f = d.flash_tests?.quickfix;
    const out = [];
    if (rt && !rt.running) {
        if (rt.error)
            out.push(note(errorText(rt.error), 'warning'));
        else if (rt.errors > 0)
            out.push(note(_('{n} unreadable areas', {n: fmt.num(rt.errors)}), 'critical'));
        else if (rt.aborted)
            out.push(note(_('Stopped at {p}%', {p: fmt.num(rt.progress ?? 0, 1)}), 'warning'));
        else
            out.push(note(_('No errors'), 'good'));
        out.push(`<div class="kv-grid">
            ${kv(_('Test type'), modeName(rt.fix ? 'repair' : rt.mode ?? 'read'))}
            ${kv(_('Last run'), fmt.ago(rt.finished))}
            ${kv(_('Read speed'), mbs(rt.read_mbps ?? (rt.mode ? null : rt.avg_mbps)))}
            ${kv(_('Write speed'), mbs(rt.write_mbps))}
            ${kv(_('Slowest'), mbs(rt.min_mbps))}
            ${typeof rt.slow === 'number' ? kv(_('Slow areas'), fmt.num(rt.slow), rt.slow > 5 ? 'warning' : null) : ''}
            ${kv(_('Duration'), took(rt.seconds))}
            ${rt.recovered || rt.zeroed ? kv(_('Data saved'), fmt.num(rt.recovered ?? 0)) + kv(_('Overwritten with zeros'), fmt.num(rt.zeroed ?? 0), rt.zeroed ? 'warning' : null) : ''}</div>`);
    }
    // the last quick fix, unless a newer test replaced it
    if (f && !f.running && (f.finished ?? 0) >= (rt?.running ? Infinity : rt?.finished ?? 0)) {
        const done = finished(f);
        if (f.error)
            out.push(note(`${_('Quick Fix')}: ${errorText(f.error)}`, 'warning'));
        if (done) {
            out.push(note(...fixText(done)));
            if (done.verdict !== 'clean')
                out.push(`<div class="kv-grid">${kv(_('Data saved'), fmt.num((done.recovered ?? 0) + (done.readable ?? 0)))}
                    ${kv(_('Overwritten with zeros'), fmt.num(done.zeroed ?? 0), done.zeroed ? 'warning' : null)}
                    ${kv(_('Duration'), took(done.seconds))}</div>`);
        }
        if (f.lost_bytes > 0)
            out.push(`<p class="t-warn small">${esc(_('{size} of data could not be saved. Check the file system for damaged files (chkdsk, fsck).', {size: fmt.bytes(f.lost_bytes)}))}</p>`);
        out.push(fileList(f.files));
    }
    return out.join('');
}

/** The files on the repaired sectors (surface.rs files_json). */
function fileList(x) {
    if (!x)
        return '';
    const rows = (x.list ?? []).map(f => `<li><bdi dir="ltr">${esc(f.path)}</bdi><b class="t-${f.damaged ? 'crit' : 'good'}">${esc(f.damaged ? _('Damaged') : _('Data saved'))}</b></li>`).join('');
    const more = (x.count ?? 0) - (x.list ?? []).length;
    return `<div class="sf-files"><h4>${esc(_('Files on the bad sectors'))}</h4>
        ${rows ? `<ul>${rows}</ul>` : ''}
        ${more > 0 ? `<p class="muted small">${esc(_('and {n} more', {n: fmt.num(more)}))}</p>` : ''}
        ${x.unknown ? `<p class="t-warn small">${esc(_('For some sectors the file could not be determined.'))}</p>` : rows ? '' : `<p class="muted small">${esc(_('No files are on these sectors.'))}</p>`}</div>`;
}

// ------------------------------------------------------------------ card on the disk's page

export function surfacePanel(d) {
    if (!d.read_test_supported)
        return '';
    const run = runningTest(d);
    if (d.password_locked && !run) // earlier results only say that it refused to be read
        return sceneCard(surfaceScene(d), `<header class="chart-head"><h3>${esc(_('Surface test'))}</h3></header>
            <p class="muted">${esc(MODES.read.desc())}</p>${note(_('This drive is locked with a password'), 'warning')}`);
    const bad = knownBad(d);
    const open = (mode, label, cls, ico) => `<button class="btn ${cls} btn-pill" data-surface="${mode}">${esc(label)}<span class="btn-dot">${icon(ico)}</span></button>`;
    return `${sceneCard(surfaceScene(d), `
        <header class="chart-head"><h3>${esc(_('Surface test'))}</h3>${bad ? `<small class="t-warn">${esc(_('{n} known bad areas', {n: fmt.num(bad)}))}</small>` : ''}</header>
        <p class="muted">${esc(MODES.read.desc())}</p>
        ${progress(d)}
        <div class="btn-row">${run ? stopButton(d)
            : `<button class="btn btn-primary btn-pill" ${isBusy(d) ? 'disabled' : ''} data-req='${esc(JSON.stringify({action: 'readtest', disk: d.key}))}'>${esc(_('Start read test'))}<span class="btn-dot">${icon('play')}</span></button>`}
          ${!run && bad && !d.repair?.blocked ? open('quickfix', _('Quick Fix'), 'btn-primary', 'shield') : ''}
          ${open('', _('All surface tests'), '', 'next')}</div>`)}
      ${d.read_test?.map?.length || (d.read_test && !run) || d.flash_tests?.quickfix ? `<section class="card">${speedMap(d.read_test)}${result(d)}</section>` : ''}`;
}

// ------------------------------------------------------------------ dialog pages

const picked = () => s.keys.map(byKey).filter(Boolean);

function testPage() {
    const list = testable();
    const m = MODES[s.mode];
    const drives = s.multi
        ? `<div class="sf-disks">${list.map(d => `<label><input type="checkbox" data-sf-key="${esc(d.key)}" ${s.keys.includes(d.key) ? 'checked' : ''}><bdi dir="ltr">${esc(diskLine(d))}</bdi></label>`).join('')}</div>`
        : `<span class="select" dir="ltr"><select data-sf-disk aria-label="${esc(_('Disk'))}">${list.map(d => `<option value="${esc(d.key)}" ${s.keys[0] === d.key ? 'selected' : ''}>${esc(diskLine(d))}</option>`).join('')}</select></span>`;
    return `<p class="muted">${esc(_('Choose the drive and the kind of test, and read the details below before you start. “View” shows the surface block by block and the last result.'))}</p>
      <div class="sf-form">
        <span class="sf-label">${esc(_('Disk'))}</span>
        <div class="sf-field">${drives}
          ${list.length > 1 ? `<button type="button" class="btn btn-pill sf-multi" data-sf-multi>${esc(s.multi ? _('One disk drive') : _('Multiple disk drives'))}</button>` : ''}</div>
        <span class="sf-label">${esc(_('Test type'))}</span>
        <div class="sf-field"><span class="select"><select data-sf-mode aria-label="${esc(_('Test type'))}">${Object.entries(MODES).map(([k, x]) =>
            `<option value="${k}" ${k === s.mode ? 'selected' : ''}>${esc(x.label())}${x.impact === 'wipe' ? ` — ${esc(IMPACT.wipe[1]())}` : ''}</option>`).join('')}</select></span></div>
        <span class="sf-label">${esc(_('Data impact'))}</span>
        <b class="t-${lvl(IMPACT[m.impact][0])}">${esc(IMPACT[m.impact][1]())}</b>
      </div>
      <div class="sf-desc"><p>${esc(m.desc())}</p>${m.more ? `<p>${esc(m.more())}</p>` : ''}${m.impact === 'safe' ? '' : `<p>${esc(_('Tests that write to a drive need administrator approval.'))}</p>`}</div>
      <div id="sf-notes">${notes()}</div>
      <p class="sf-warning">${icon('warning')}<b>${esc(_('Warning: there is no warranty for the data on any drive. Back up important files before every test.'))}</b></p>`;
}

/** What keeps the test from starting, per chosen drive. */
function notes() {
    return picked().map(d => [d, blockedText(d, s.mode)]).filter(([, t]) => t)
        .map(([d, t]) => note(s.multi ? `${displayName(ctx.settings, d)}: ${t}` : t, 'warning')).join('');
}

function configPage() {
    const o = s.options;
    const sel = (key, list) => `<span class="select"><select data-sf-opt="${key}">${list.map(([v, label]) => `<option value="${v}" ${String(o[key]) === String(v) ? 'selected' : ''}>${esc(label)}</option>`).join('')}</select></span>`;
    const num = key => `<span class="num-in sf-num"><input type="number" min="0" max="100" step="1" data-sf-opt="${key}" value="${esc(o[key])}"><i>%</i></span>`;
    const row = (label, hint, ctl) => `<div class="set-row"><div><b>${esc(label)}</b>${hint ? `<small>${esc(hint)}</small>` : ''}</div>${ctl}</div>`;
    return `<div class="set-card">
        ${row(_('Part of the drive'), _('From the start to the end of the drive, in percent'), `${num('from')}<span class="muted">–</span>${num('to')}`)}
        ${row(_('Order of the blocks'), '', sel('order', [['forward', _('Forward')], ['backward', _('Backward')], ['random', _('Random')], ['butterfly', _('Butterfly (from both ends)')]]))}
        ${row(_('Test pattern'), _('What the write tests write to the drive'), sel('pattern', [['random', _('Random data')], ['zero', _('Zeros')], ['one', _('Ones')], ['alternate', _('Alternating bits (55 AA)')]]))}
        ${row(_('Overwrite cycles'), _('How many times “Reinitialize the disk surface” overwrites everything. More cycles take longer.'), sel('level', [1, 2, 3, 5, 7, 10].map(n => [n, fmt.num(n)])))}
        ${row(_('Extensive refresh'), _('The read + write + read test overwrites every block once more before its data is written back. More thorough, but a power failure or crash during the test destroys data.'),
            `<label class="switch"><input type="checkbox" data-sf-opt="extensive" ${o.extensive ? 'checked' : ''} aria-label="${esc(_('Extensive refresh'))}"><i></i></label>`)}
        ${row(_('Stop after this many bad areas'), '', sel('stop_errors', [[0, _('Never')], ...[1, 10, 100, 1000].map(n => [n, fmt.num(n)])]))}
      </div>`;
}

/** Shade 0 (fast) .. 4 (slowest): the slower a block, the darker. */
const shade = (v, med) => [0.85, 0.65, 0.45, 1 / 3].filter(x => v < med * x).length;

function viewPage() {
    const list = testable();
    const d = byKey(s.shown) ?? picked()[0] ?? list[0];
    if (!d)
        return '';
    const rt = d.read_test ?? {};
    const cells = rt.blocks ?? rt.map ?? [];
    const vals = cells.filter(v => typeof v === 'number' && v > 0).sort((a, b) => a - b);
    const med = vals[vals.length >> 1] || 1;
    const from = rt.from ?? 0, span = (rt.to ?? rt.total ?? d.capacity ?? 0) - from;
    const grid = (cells.length ? cells : Array(400).fill(null)).map((v, i) => {
        const cls = v === -1 ? 'bad' : v === -2 ? 'fixed' : typeof v === 'number' ? `s${shade(v, med)}` : '';
        const what = v === -1 ? _('Unreadable areas') : v === -2 ? _('Repaired') : typeof v === 'number' ? mbs(v) : _('Not tested');
        return `<i class="${cls}" title="${esc(`${fmt.bytes(from + span * i / Math.max(cells.length, 1))} · ${what}`)}"></i>`;
    }).join('');
    const bad = Array.isArray(rt.bad) ? rt.bad : [];
    const legend = [['s0', _('Fast')], ['s4', _('Slow')], ['bad', _('Unreadable areas')], ['fixed', _('Repaired')], ['', _('Not tested')]];
    return `<span class="select" dir="ltr"><select data-sf-shown aria-label="${esc(_('Disk'))}">${list.map(x => `<option value="${esc(x.key)}" ${x === d ? 'selected' : ''}>${esc(diskLine(x))}</option>`).join('')}</select></span>
      ${progress(d)}
      ${runningTest(d) ? `<div class="btn-row">${stopButton(d)}</div>` : ''}
      <div class="bview" dir="ltr" role="img" aria-label="${esc(_('Surface test'))}">${grid}</div>
      <div class="bv-legend">${legend.map(([c, t]) => `<span><i class="${c}"></i>${esc(t)}</span>`).join('')}</div>
      ${result(d)}
      ${bad.length ? `<div class="table-wrap"><table class="table"><thead><tr><th>${esc(_('Position'))}</th><th>${esc(_('First sector (LBA)'))}</th><th>${esc(_('Size'))}</th></tr></thead><tbody>
        ${bad.slice(0, 200).map(([at, len]) => `<tr><td>${esc(fmt.bytes(at))}</td><td dir="ltr">${esc(fmt.num(at / (d.raw?.logical_block_size || 512)))}</td><td>${esc(fmt.bytes(len))}</td></tr>`).join('')}</tbody></table></div>` : ''}`;
}

function helpPage() {
    return `<p>${esc(_('Start with the read test. If it finds bad sectors, back up your data and run Quick Fix. Use the destructive tests only on empty drives.'))}</p>
      ${Object.values(MODES).map(m => `<section class="card sf-help"><h4>${esc(m.label())}</h4><b class="small t-${lvl(IMPACT[m.impact][0])}">${esc(IMPACT[m.impact][1]())}</b><p class="muted">${esc(m.desc())}${m.more ? ` ${esc(m.more())}` : ''}</p></section>`).join('')}`;
}

const PAGES = {test: testPage, config: configPage, view: viewPage, help: helpPage};

function footer() {
    const list = picked();
    const ok = list.length && !s.starting && list.every(d => !blockedText(d, s.mode));
    const b = (page, label) => `<button type="button" class="btn btn-pill ${s.page === page ? 'on' : ''}" data-sf-page="${page}">${esc(label)}</button>`;
    return `<button type="button" class="btn ${MODES[s.mode].impact === 'wipe' ? 'btn-danger' : 'btn-primary'} btn-pill" data-sf-start ${ok ? '' : 'disabled'}>${esc(s.starting ? _('Waiting…') : _('Start test'))}<span class="btn-dot">${icon('play')}</span></button>
      <span class="sf-gap"></span>${b('view', _('View'))}<button type="button" class="btn btn-pill" data-sf-close>${esc(_('Close'))}</button>${b('help', _('Help'))}`;
}

function render() {
    const el = dlg();
    const scroll = el.querySelector('.sf-body')?.scrollTop ?? 0;
    const same = el.dataset.page === s.page;
    el.dataset.page = s.page;
    const tab = (page, label) => `<button type="button" role="tab" class="tab ${s.page === page ? 'on' : ''}" aria-selected="${s.page === page}" data-sf-page="${page}"><span>${esc(label)}</span></button>`;
    el.innerHTML = `<div class="sf">
        <header class="sf-head"><h3>${esc(_('Surface test'))}</h3><button type="button" class="icon-btn" data-sf-close aria-label="${esc(_('Close'))}" title="${esc(_('Close'))}">${icon('close')}</button></header>
        <div class="tabs" role="tablist">${tab('test', _('Surface test'))}${tab('config', _('Configuration'))}${tab('view', _('View'))}</div>
        <div class="sf-body">${PAGES[s.page]()}</div>
        <footer class="sf-foot">${footer()}</footer></div>`;
    if (same)
        el.querySelector('.sf-body').scrollTop = scroll;
}

/** New data from the collector: only what depends on it, an open list stays open. */
export function updateSurface() {
    const el = dlg();
    if (!el?.open)
        return;
    if (s.page === 'view' && !el.querySelector('select:focus'))
        return render();
    const n = el.querySelector('#sf-notes');
    if (n)
        n.innerHTML = notes();
    el.querySelector('.sf-foot').innerHTML = footer();
}

// ------------------------------------------------------------------ start

async function start() {
    const list = picked();
    if (!list.length || list.some(d => blockedText(d, s.mode)))
        return;
    const names = list.map(d => `\u2066${diskLine(d)}\u2069`).join('\n');
    const {impact} = MODES[s.mode];
    if (impact === 'wipe' && !await confirmAsk(`${_('ALL DATA on these drives is deleted for good. This cannot be undone:')}\n${names}`,
        _('Delete everything'), true, {title: _('Delete everything and start?'), word: WIPE_WORD}))
        return;
    const risky = s.mode === 'refresh' && s.options.extensive ? `${_('Extensive refresh')}: ${_('A power failure or crash during the test destroys data.')}\n` : '';
    if (impact === 'keep' && !await confirmAsk(`${risky}${_('The drive is taken offline while it is written to: close the files open on it. Data in sectors that stay unreadable is lost. Copy important files off the drive first.')}\n${names}`,
        _('Start test'), false, {title: _('Start the test?')}))
        return;
    const req = {action: 'surface', mode: s.mode, disks: list.map(d => ({key: d.key, size: d.repair?.size ?? 0})), options: s.options};
    let err = null;
    if (impact === 'safe') {
        err = await sendRequest(req);
    } else {
        s.starting = true;
        updateSurface();
        try {
            await invoke('start_write_test', {req});
        } catch (e) {
            err = String(e) === 'not-running' ? _('Collector service is not running') : String(e) === 'cancelled' ? _('Not started: administrator approval was not given.') : String(e);
        }
        s.starting = false;
    }
    toast(err ?? _('Request sent'), err ? 'warn' : 'good');
    if (!err) {
        s.shown = list[0].key;
        s.page = 'view';
    }
    render();
}

export function openSurface(key, mode = '') {
    s.page = 'test';
    s.multi = false;
    s.keys = [byKey(key)?.read_test_supported ? key : testable()[0]?.key].filter(Boolean);
    s.shown = s.keys[0] ?? null;
    s.mode = MODES[mode] ? mode : 'read';
    render();
    if (!dlg().open)
        dlg().showModal();
}

export function initSurface(c) {
    ctx = c;
    const el = dlg();
    el.addEventListener('mousedown', e => {
        if (e.target === el)
            el.close();
    });
    el.addEventListener('click', async e => {
        const b = e.target.closest('button');
        if (!b || b.disabled)
            return;
        if ('sfClose' in b.dataset)
            return el.close();
        if ('sfStart' in b.dataset)
            return start();
        if (b.dataset.sfPage) {
            // the page buttons at the bottom also lead back
            s.page = b.closest('.sf-foot') && s.page === b.dataset.sfPage ? 'test' : b.dataset.sfPage;
            return render();
        }
        if ('sfMulti' in b.dataset) {
            s.multi = !s.multi;
            s.keys = s.keys.slice(0, 1);
            return render();
        }
        if (b.dataset.req) {
            const err = await sendRequest(JSON.parse(b.dataset.req));
            toast(err ?? _('Request sent'), err ? 'warn' : 'good');
        }
    });
    el.addEventListener('change', e => {
        const t = e.target, set = t.dataset;
        if ('sfDisk' in set) {
            s.keys = [t.value];
            s.shown = t.value;
        } else if (set.sfKey) {
            s.keys = [...el.querySelectorAll('[data-sf-key]')].filter(c2 => c2.checked).map(c2 => c2.dataset.sfKey);
            return updateSurface();
        } else if ('sfMode' in set) {
            s.mode = t.value;
        } else if ('sfShown' in set) {
            s.shown = t.value;
            t.blur();
        } else if (set.sfOpt) {
            const num = set.sfOpt !== 'order' && set.sfOpt !== 'pattern';
            s.options[set.sfOpt] = t.type === 'checkbox' ? t.checked : num ? Number(t.value) || 0 : t.value;
            const o = s.options;
            o.from = Math.min(99, Math.max(0, Math.round(o.from)));
            o.to = Math.min(100, Math.max(o.from + 1, Math.round(o.to)));
        }
        render();
    });
}
