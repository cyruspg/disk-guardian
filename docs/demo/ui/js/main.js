// Main window: dashboard of all disks + one disk (overview, SMART, self-tests, information) + settings.
import {
    _, getLanguage, languageChoices, fmt, invoke, listen, currentWindow, loadSettings, saveSettings, applyLanguage, loadState, esc, icon, kindIcon,
    lvl, sparkline, kv, tempText, displayName, toast, sendRequest, deviceName, deviceId,
} from './common.js';
import {featureGroups, specSections, powerStates} from './specs.js';
import {getLanguageTag} from '../lib/i18n.js';
import {ABOUT, ABOUT_DESCRIPTION, aboutDate} from '../lib/about.js';
import {initUpdates, updatesPage, bindUpdatesPage, refresh as refreshUpdates} from './updates.js';
import {startPerf, perfBody, perfId} from './perf.js';
import {flashCards, flashTests, confirmAsk} from './flash.js';
import {surfacePanel, openSurface, updateSurface, initSurface} from './surface.js';
import {erasePage, canErase, eraseBlocked, chooseMethod, startErase} from './erase.js';
import {unlockPanel, canUnlock, setUnlock, startUnlock} from './unlock.js';
import {benchBody, setBenchRuns, shareBench, syncLive} from './bench.js';
import {historyCard, initHistory, lifeTexts} from './history.js';
import {openReport} from './report.js';
import {toolArt, healthScene} from './art.js';
import {EVENTS, ACTIONS, alertOn, emailReady, checkAlerts, initAlerts, testAlert, sendTestMail} from './alerts.js';

const SEVERITY_ICON = {critical: 'error', warning: 'warning', info: 'info'};
const ATTR_STATUS = {ok: 'OK', warn: 'Watch', failing: 'Failing', info: 'Info'};
const ATTR_LEVEL = {ok: 'good', warn: 'warning', failing: 'critical', info: 'unknown'};
const LEVEL_ORDER = {critical: 0, warning: 1, unknown: 2, good: 3};
const VIEWS = ['dashboard', 'disk', 'smart', 'perf', 'info', 'tests', 'surface', 'bench', 'erase', 'unlock'];

let settings;
let snap = {status: 'loading', state: null};
let platform = {os: ''};
let selected = null;
let view = 'dashboard';
let dashFilter = 'all';
let featFilter = 'yes';
let featOpen = false;
/** the ⋯ menu of a disk; kept here because every refresh draws the page again */
let moreOpen = false;
let serviceBusy = false;
let emailPwSet = false;
/** state changed while the window was hidden: render when it is shown */
let staleView = false;

const $ = sel => document.querySelector(sel);
const disks = () => snap.state?.disks ?? [];
const hidden = () => settings.get_strv('hidden-disks');
const shownDisks = () => disks().filter(d => !hidden().includes(d.key));
const unit = () => settings.get_string('temp-unit') || 'C';
const pct = (v, digits = 0) => `${fmt.num(v, digits)}${getLanguage() === 'fa' ? '٪' : '%'}`;
const has = v => v !== null && v !== undefined;
const scoreText = d => (typeof d.health?.score === 'number' ? fmt.num(d.health.score) : '—');
const sortByHealth = list => [...list].sort((a, b) =>
    (LEVEL_ORDER[a.health?.level] ?? 2) - (LEVEL_ORDER[b.health?.level] ?? 2)
    || (a.health?.score ?? 101) - (b.health?.score ?? 101));

/** Level chip: dot + text, colored by level (never by color alone). */
function chip(level, text = null) {
    return `<span class="chip chip-${lvl(level)}"><i></i>${esc(text ?? fmt.levelLabel(level))}</span>`;
}

function emptyBig(text) {
    return `<div class="empty big">${icon('hdd', 'empty-ico')}<p>${esc(text)}</p></div>`;
}

// ------------------------------------------------------------------ theme

/** settings.theme: auto | light | dark -> html[data-theme] (auto follows the system). */
function applyTheme() {
    document.documentElement.dataset.theme = settings.get_string('theme') || 'auto';
}

function effectiveDark() {
    const t = settings.get_string('theme') || 'auto';
    return t === 'dark' || (t === 'auto' && matchMedia('(prefers-color-scheme: dark)').matches);
}

// ------------------------------------------------------------------ top bar + banner

function renderStatus() {
    const el = $('#status-line');
    if (snap.status === 'ok' || snap.status === 'stale')
        el.textContent = `${_('{n} disks', {n: disks().length})} · ${_('updated {t}', {t: fmt.ago(snap.state?.generated)})}`;
    else
        el.textContent = snap.status === 'loading' ? _('Loading…') : '';
}

function renderNav() {
    const tb = $('#btn-theme');
    const dark = effectiveDark();
    tb.querySelector('.ico').style.setProperty('--i', `url(../icons/${dark ? 'light-mode' : 'dark-mode'}.svg)`);
    tb.title = _(dark ? 'Light' : 'Dark');
    tb.setAttribute('aria-label', `${_('Theme')}: ${tb.title}`);
}

function renderBanner() {
    const el = $('#banner');
    const linux = platform.os === 'linux';
    let title = null, body = '', action = null;
    if (snap.status === 'missing' || snap.status === 'error') {
        title = linux ? _('Collector service is not running') : _('The collector service is not installed or not running');
        body = linux
            ? _('Install the disk-guardian package or run: sudo systemctl enable --now disk-guardian')
            : _('Disk Guardian reads SMART data with a small background service that needs administrator rights once to install.');
        action = linux ? _('Start service') : _('Install service');
        if (snap.status === 'error' && snap.error)
            body += ` (${snap.error})`;
    } else if (snap.status === 'stale') {
        title = _('Data is outdated — the collector may have stopped');
        action = linux ? _('Start service') : _('Install service');
    } else if (snap.status === 'nosmartctl') {
        title = _('smartctl was not found');
        body = platform.os === 'macos'
            ? _('Install smartmontools, for example: brew install smartmontools')
            : _('Install smartmontools from smartmontools.org, then restart the service.');
    } else if (snap.status === 'ok' && !disks().length) {
        title = _('No disks found');
    }
    el.hidden = !title;
    if (!title)
        return;
    el.innerHTML = `${icon('warning', 'banner-ico')}
        <div class="banner-text"><strong>${esc(title)}</strong>${body ? `<p>${esc(body)}</p>` : ''}</div>
        ${action ? `<button class="btn btn-primary" id="btn-service" ${serviceBusy ? 'disabled' : ''}>${esc(serviceBusy ? _('Waiting…') : action)}</button>` : ''}`;
    $('#btn-service')?.addEventListener('click', installService);
}

async function installService() {
    serviceBusy = true;
    renderBanner();
    try {
        await invoke('install_service');
        toast(_('The collector service is running.'), 'good');
    } catch (e) {
        toast(`${_('Could not start the service')}: ${e}`, 'warn');
    }
    serviceBusy = false;
    await refreshState();
}

// ------------------------------------------------------------------ dashboard

function diskCard(d, isDefault) {
    const h = d.health ?? {};
    const [tt, tl] = tempText(settings, d);
    const meta = [d.password_locked ? _('Locked') : '', fmt.kindLabel(d), deviceName(d), d.capacity ? fmt.bytes(d.capacity) : ''].filter(Boolean).join(' · ');
    return `<button class="dcard ${isDefault ? 'hero' : ''}" data-open="${esc(d.key)}">
      <span class="dcard-top">
        <span class="dcard-name"><b>${esc(displayName(settings, d))}</b>
          <small>${isDefault ? icon('star-fill', 'dc-star') : ''}<bdi>${esc(meta)}</bdi></small></span>
        <span class="dcard-score">${esc(scoreText(d))}</span>
      </span>
      <span class="dcard-foot">${chip(h.level)}<span class="dcard-temp ${tl !== 'ok' && tl !== 'unknown' ? `t-${lvl(tl)}` : ''}">${esc(tt)}</span></span>
    </button>`;
}

function chartCard(title, sub, body, cls = '') {
    return `<section class="card chart ${cls}"><header class="chart-head"><h3>${esc(title)}</h3>${sub ? `<small>${esc(sub)}</small>` : ''}</header>${body}</section>`;
}

/** Temperature of every disk as a bar, hottest first, with the warning threshold of its type. */
function tempsChart(list) {
    const rows = list.filter(d => typeof d.temperature?.current === 'number')
        .sort((a, b) => b.temperature.current - a.temperature.current);
    if (!rows.length)
        return chartCard(_('Temperature'), '', `<p class="empty">${esc(_('No history yet'))}</p>`);
    const pos = c => Math.max(3, Math.min(100, (c - 20) / 60 * 100));
    const body = `<div class="trows">${rows.map(d => {
        const t = d.temperature.current;
        const [w] = fmt.tempThresholds(settings, d);
        const tl = fmt.tempLevel(settings, d);
        return `<div class="trow" title="${esc(displayName(settings, d))}">
          <bdi class="row-name">${esc(displayName(settings, d))}</bdi>
          <span class="tbar"><i class="tfill lvl-${lvl(tl === 'ok' ? 'good' : tl)}" style="inline-size:${pos(t).toFixed(1)}%"></i><i class="tmark" style="inset-inline-start:${pos(w).toFixed(1)}%"></i></span>
          <b class="${tl === 'ok' ? '' : `t-${lvl(tl)}`}">${esc(fmt.temp(t, unit(), true))}</b></div>`;
    }).join('')}</div>`;
    return chartCard(_('Temperature'), `${_('Now')} · | = ${_('Warning')}`, body);
}

function usageDates(list, n = 14) {
    const set = new Set();
    for (const d of list)
        for (const x of d.usage?.days ?? [])
            set.add(x.date);
    return [...set].sort().slice(-n);
}

const hourClass = h => (!has(h) ? 'none' : h <= 0 ? 'h0' : h < 3 ? 'h1' : h < 6 ? 'h2' : h < 10 ? 'h3' : 'h4');

function heatCells(d, dates) {
    const m = new Map((d.usage?.days ?? []).map(x => [x.date, x.hours]));
    return dates.map(day => {
        const h = m.get(day);
        return `<i class="hc ${hourClass(h)}" title="${esc(day)} · ${esc(has(h) ? fmt.hours(h) : '—')}"></i>`;
    }).join('');
}

/** Hours powered on per day, one row per disk. */
function usageChart(list) {
    const dates = usageDates(list);
    if (!dates.length)
        return chartCard(_('Hours per day'), '', `<p class="empty">${esc(_('Usage history fills in day by day.'))}</p>`);
    const body = `<div class="hrows" style="--days:${dates.length}">${list.map(d => `<div class="hrow">
        <bdi class="row-name">${esc(displayName(settings, d))}</bdi><span class="hcells">${heatCells(d, dates)}</span></div>`).join('')}</div>
      <div class="legend"><i class="hc none"></i><i class="hc h1"></i><i class="hc h2"></i><i class="hc h3"></i><i class="hc h4"></i></div>`;
    return chartCard(_('Hours per day'), _('Usage'), body);
}

const weekday = date => new Date(`${date}T12:00:00`).toLocaleDateString(getLanguageTag(),
    {weekday: ['fa', 'ar'].includes(getLanguage()) ? 'narrow' : 'short'});

/** Bytes written per day: [[date, bytes]] of the last `n` days (sum over `list`). */
function writtenPerDay(list, n = 7) {
    return usageDates(list, n).map(date => [date, list.reduce((sum, d) =>
        sum + ((d.usage?.days ?? []).find(x => x.date === date)?.written ?? 0), 0)]);
}

function writesBars(days) {
    const max = Math.max(...days.map(([, v]) => v), 1);
    return `<div class="wbars">${days.map(([date, v]) => {
        const peak = v === max && v > 0;
        return `<span class="wcol ${peak ? 'peak' : ''}" title="${esc(date)} · ${esc(fmt.bytes(v))}">
          <span class="wtrack"><i style="block-size:${Math.max(4, v / max * 100).toFixed(1)}%">${peak ? `<span class="wlabel">${esc(fmt.bytes(v))}</span>` : ''}</i></span>
          <small>${esc(weekday(date))}</small></span>`;
    }).join('')}</div>`;
}

function writesChart(list) {
    const days = writtenPerDay(list);
    if (!days.some(([, v]) => v > 0))
        return chartCard(_('Written per day'), '', `<p class="empty">${esc(_('Usage history fills in day by day.'))}</p>`);
    return chartCard(_('Written per day'), _('All disks'), writesBars(days));
}

function dashboardView() {
    const all = shownDisks();
    if (!all.length)
        return emptyBig(snap.status === 'loading' ? _('Loading…') : _('No disks found'));
    const count = {critical: 0, warning: 0, good: 0, unknown: 0};
    for (const d of all)
        count[d.health?.level in count ? d.health.level : 'unknown']++;
    const kinds = [...new Set(all.map(d => d.kind))];
    if (!kinds.includes(dashFilter))
        dashFilter = 'all';
    const list = sortByHealth(all.filter(d => dashFilter === 'all' || d.kind === dashFilter));
    const def = settings.get_string('default-disk');
    const testable = all.filter(d => d.smart?.available && !d.smart?.standby && !d.self_test?.running);
    const filters = [['all', _('All'), all.length], ...kinds.map(k => [k, fmt.kindLabel({kind: k}), all.filter(d => d.kind === k).length])];
    return `
      <section class="page-head">
        <div class="head-title">
          <h1>${esc(_('{n} disks', {n: all.length}))}</h1>
          <div class="chip-row">${Object.entries(count).filter(([, n]) => n).map(([k, n]) => chip(k, `${fmt.levelLabel(k)} ${fmt.num(n)}`)).join('')}</div>
        </div>
        ${testable.length ? `<button class="btn btn-primary btn-pill" data-testall>${esc(_('Short test on all disks'))}<span class="btn-dot">${icon('play')}</span></button>` : ''}
      </section>
      ${kinds.length > 1 ? `<div class="filters" role="group" aria-label="${esc(_('Filter'))}">${filters.map(([id, t, n]) =>
        `<button class="${dashFilter === id ? 'on' : ''}" aria-pressed="${dashFilter === id}" data-dfilter="${esc(id)}">${esc(t)} <b>${esc(fmt.num(n))}</b></button>`).join('')}</div>` : ''}
      <section class="disk-grid">${list.map(d => diskCard(d, d.key === def)).join('')}</section>
      <section class="dash-charts">${tempsChart(all)}${usageChart(all)}${writesChart(all)}</section>`;
}

// ------------------------------------------------------------------ one disk: shared head

function switcher(d) {
    return `<nav class="switcher" aria-label="${esc(_('Disks'))}">
      <h2 class="side-title">${esc(_('Disks'))}<span>${esc(fmt.num(shownDisks().length))}</span></h2>${shownDisks().map(x => `
      <button class="sw ${x.key === d.key ? 'on' : ''}" aria-current="${x.key === d.key ? 'page' : 'false'}" data-disk="${esc(x.key)}">
        <span class="sw-row">
          <span class="sw-dot lvl-${lvl(x.health?.level)}">${icon(kindIcon(x))}</span>
          <span class="sw-text"><bdi>${esc(displayName(settings, x))}</bdi><small>${[fmt.kindLabel(x), x.capacity ? fmt.bytes(x.capacity) : null, x.drive_letters?.join(' ')].filter(Boolean).map(v => `<bdi>${esc(v)}</bdi>`).join(' · ')}</small></span>
        </span>
        ${sideStats(x)}
      </button>`).join('')}</nav>`;
}

/** Health and temperature of one disk in the sidebar, each tinted by its own level. */
function sideStats(x) {
    const score = x.health?.score;
    const [tt, tl] = tempText(settings, x);
    const tLvl = tl === 'ok' ? 'good' : tl === 'unknown' ? 'none' : lvl(tl);
    return `<span class="sw-stats">
      <span class="sw-stat s-${lvl(x.health?.level)}" title="${esc(_('Health'))}">
        <span class="sw-meter"><i style="inline-size:${typeof score === 'number' ? Math.max(4, Math.min(100, score)) : 0}%"></i><b>${typeof score === 'number' ? esc(pct(score)) : '—'}</b></span></span>
      <span class="sw-stat s-${tLvl}" title="${esc(_('Temperature'))}"><span class="sw-meter temp"><b>${esc(tt)}</b></span></span>
    </span>`;
}

/** What there is to see about one disk: [view, label, icon]. */
const DISK_TABS = [['disk', 'Overview', null], ['smart', 'SMART', 'lh-heart-symbolic'], ['perf', 'Performance', 'speed'], ['info', 'Information', 'info']];

const testRuns = (d, ...types) => types.some(t => d.flash_tests?.[t]?.running);
/** What can be done with it: view -> label, whether this disk has it, whether it runs now. */
const DISK_TOOLS = {
    tests: {label: d => (d.kind === 'flash' ? _('Tests') : _('Health test')),
        has: d => d.kind === 'flash' || Boolean((d.kind !== 'virtual' && (d.smart?.available || d.smart?.standby)) || d.self_test?.running || d.self_tests?.length),
        runs: d => Boolean(d.self_test?.running) || testRuns(d, 'quick', 'fix', 'capacity', 'speed')},
    surface: {label: () => _('Surface test'), has: d => Boolean(d.read_test_supported),
        runs: d => Boolean(d.read_test?.running) || testRuns(d, 'quickfix')},
    bench: {label: () => _('Benchmark'), has: d => platform.os !== 'macos' && !d.raid_member, runs: d => testRuns(d, 'bench', 'sustain')},
    erase: {label: () => _('Erase'), has: canErase, runs: d => testRuns(d, 'erase'), danger: true},
    unlock: {label: () => _('Remove lock'), has: canUnlock, runs: d => testRuns(d, 'unlock')},
};

/** SMART only for disks that have it, a tool only where it can do something. */
const hasView = (d, v) => (v === 'smart' ? fmt.hasSmart(d) : v in DISK_TOOLS ? DISK_TOOLS[v].has(d) : true);

function diskTabs(d) {
    return `<div class="tabs" role="tablist" aria-label="${esc(displayName(settings, d))}">${DISK_TABS.filter(([v]) => hasView(d, v)).map(([v, label, ico]) => `
      <button role="tab" class="tab ${view === v ? 'on' : ''}" aria-selected="${view === v}" data-tab="${v}">${icon(ico ?? kindIcon(d))}<span>${esc(_(label))}</span></button>`).join('')}</div>`;
}

/** The toolbar under the disk's name. A running test is marked: it can be on another page. */
function diskTools(d) {
    const list = Object.entries(DISK_TOOLS).filter(([v]) => hasView(d, v));
    return list.length ? `<div class="tools" role="toolbar" aria-label="${esc(_('Tools'))}">${list.map(([v, t]) => {
        const runs = t.runs(d), label = t.label(d);
        return `<button class="tool ${view === v ? 'on' : ''} ${t.danger ? 'tool-danger' : ''} ${t.danger && eraseBlocked(d) ? 'off' : ''}" aria-pressed="${view === v}" data-tab="${v}"
          title="${esc(runs ? `${label}: ${_('Test in progress')}` : label)}">${toolArt(v)}<span>${esc(label)}</span>${runs ? '<i class="tool-run"></i>' : ''}</button>`;
    }).join('')}</div>` : '';
}

/** On a tool's page: why its buttons are off while another test runs. */
function busyNote(d) {
    const other = Object.entries(DISK_TOOLS).find(([v, t]) => v !== view && t.runs(d) && hasView(d, v));
    if (!other || (other[0] === 'tests' && d.self_test?.running))
        return '';
    return `<div class="issue issue-unknown">${icon('info')}<span>${esc(_('A test is already running on this drive.'))} <button class="link-btn" data-tab="${other[0]}">${esc(other[1].label(d))}</button></span></div>`;
}

function diskHead(d) {
    const isDef = settings.get_string('default-disk') === d.key;
    const badges = [
        fmt.kindLabel(d), d.capacity ? fmt.bytes(d.capacity) : null, deviceId(d),
        d.drive_letters?.length ? d.drive_letters.join(' ') : null,
        d.password_locked ? _('Locked') : null, d.bus === 'usb' ? _('USB') : null, d.smart?.standby ? _('Standby') : null,
        d.raid_member ? _('RAID member') : null, d.raid?.level ?? null,
    ].filter(Boolean);
    return `<section class="page-head">
        <div class="head-title">
          <div class="title-row"><button class="back-btn" data-home title="${esc(_('Dashboard'))}" aria-label="${esc(_('Dashboard'))}">${icon('next')}<span>${esc(_('Dashboard'))}</span></button>
            <h1 class="disk-title"><bdi>${esc(displayName(settings, d))}</bdi></h1>
            <div class="more"><button class="round-btn" data-more aria-haspopup="true" aria-expanded="${moreOpen}" title="${esc(_('More'))}" aria-label="${esc(_('More'))}">${icon('more')}</button>
              ${moreOpen ? `<div class="more-menu">
                <button data-star="${esc(d.key)}" aria-pressed="${isDef}">${icon(isDef ? 'star-fill' : 'star')}<span>${esc(isDef ? _('Default disk') : _('Set as default disk'))}</span></button>
                <button data-report>${icon('download')}<span>${esc(_('Health report'))}</span></button>
                <button data-rename>${icon('pencil')}<span>${esc(_('Display name'))}</span></button></div>` : ''}</div></div>
          <div class="chip-row">${badges.map((b, i) => `<span class="badge ${i === 0 ? 'badge-ink' : ''}"><bdi>${esc(b)}</bdi></span>`).join('')}</div>
        </div>
      </section>
      ${diskTools(d)}${diskTabs(d)}${view in DISK_TOOLS ? busyNote(d) : ''}`;
}

// ------------------------------------------------------------------ one disk: overview

function issueRow(i) {
    return `<div class="issue issue-${lvl(i.severity === 'info' ? 'info' : i.severity)} sev-${esc(i.severity)}">
      ${icon(SEVERITY_ICON[i.severity] ?? 'info')}<span>${esc(fmt.issueText(i, unit()))}</span></div>`;
}

/** Read test summary: [text, sub, level] */
function readTestSummary(d) {
    const rt = d.read_test;
    if (!rt)
        return [_('Not run yet'), '', null];
    if (rt.running)
        return [pct(rt.progress ?? 0, 1), _('Reading…'), null];
    if (rt.error)
        return ['—', rt.error, 'warning'];
    if (rt.errors > 0)
        return [_('{n} unreadable areas', {n: fmt.num(rt.errors)}), fmt.ago(rt.finished), 'critical'];
    if (rt.aborted)
        return [_('Stopped at {p}%', {p: fmt.num(rt.progress ?? 0, 1)}), fmt.ago(rt.finished), null];
    return [_('No errors'), fmt.ago(rt.finished), 'good'];
}

function stat(caption, value, sub = '', level = null, cls = '') {
    return `<section class="card stat ${cls}"><span class="cap">${esc(caption)}</span>
      <b class="stat-value ${level ? `t-${lvl(level)}` : ''}"><bdi>${esc(value)}</bdi></b>${sub ? `<small><bdi>${esc(sub)}</bdi></small>` : ''}</section>`;
}

/** The drive waits for a password that is set in it (ATA security): what that means and what helps. */
function lockedCard(d) {
    if (!d.password_locked)
        return '';
    return `<section class="card locked-card span-3">
        <span class="lk-icon">${icon('lock')}</span>
        <div><h3>${esc(_('This drive is locked with a password'))}</h3>
          <p>${esc(_('The password was set in the drive itself, usually from the BIOS of a laptop. Until it is entered, the files cannot be read or deleted and the drive cannot be tested or erased. The health values are still correct.'))}</p>
          <h4>${esc(_('What you can do'))}</h4>
          <ul><li>${esc(_('Connect the drive to the computer it came from and enter the password there. The BIOS of that computer can also turn the password off.'))}</li>
            <li>${esc(_('If you bought it used, ask the seller for the password.'))}</li>
            <li>${esc(_('If nobody knows it, ask the maker of the computer or the drive, with proof of purchase.'))}</li></ul>
          <p class="muted small">${esc(_('This app cannot remove the password.'))}${d.raw?.ata_security?.pw_attempts_exceeded ? ` ${esc(_('The drive accepts no more attempts now. Disconnect it from power completely, connect it again, then try once more.'))}` : ''}</p></div>
      </section>`;
}

function healthCard(d) {
    const h = d.health ?? {};
    const issues = (h.issues ?? []).filter(i => i.code !== 'password_locked'); // has a card of its own
    const own = issues.filter(i => i.scope !== 'other'), other = issues.filter(i => i.scope === 'other');
    const score = typeof h.score === 'number' ? Math.max(0, Math.min(100, h.score)) : null;
    return `<section class="card health span-2">
        <div class="health-top">
          <div><span class="cap">${esc(_('Health score'))}</span>
            <div class="score-row"><b class="score-big">${esc(scoreText(d))}</b>${chip(h.level)}</div></div>
          ${score === null ? '' : `<div class="score-meter" role="img" aria-label="${esc(_('Health score'))} ${esc(fmt.num(score))}">
            <span class="score-track"><i class="score-fill lvl-${lvl(h.level)}" style="inline-size:${score}%"></i></span>
            <span class="score-scale"><span>${esc(fmt.num(0))}</span><span>${esc(fmt.num(100))}</span></span></div>`}
        </div>
        <div class="issues">${own.length ? own.map(issueRow).join('')
            : `<div class="issue issue-good">${icon('ok')}<span>${esc(other.length ? _('The disk itself reports no problems') : _('No problems found'))}</span></div>`}</div>
        ${other.length ? `<div class="issues-other"><span class="cap">${esc(_('Other problems'))}</span>
          <small>${esc(_('Cable, system log, temperature or file system. They do not lower the health score.'))}</small>
          <div class="issues">${other.map(issueRow).join('')}</div></div>` : ''}
        <button class="btn btn-pill health-report" data-report>${icon('download')}${esc(_('Health report'))}</button>
      </section>`;
}

function lifeCard(d) {
    const life = d.life_remaining;
    if (typeof life !== 'number') {
        const [smText, smSub, smLevel] = fmt.smartStatus(d);
        return stat(_('SMART status'), smText, smSub, smLevel, 'center');
    }
    const r = 54, c = 2 * Math.PI * r;
    const level = life <= 10 ? 'critical' : life <= 30 ? 'warning' : 'good';
    const e = lifeTexts(d, renderView);
    return `<section class="card life center"${e?.time ? ` title="${esc(e.note)}"` : ''}>
        <div class="life-dial"><svg class="life-ring lvl-${lvl(level)}" viewBox="0 0 128 128" role="img" aria-label="${esc(_('Life remaining'))} ${esc(pct(life))}">
          <circle class="life-track" cx="64" cy="64" r="${r}"/>
          <circle class="life-fill" cx="64" cy="64" r="${r}" stroke-dasharray="${(c * Math.max(0, Math.min(100, life)) / 100).toFixed(1)} 999" transform="rotate(-90 64 64)"/>
        </svg>
        <b class="life-value">${esc(pct(life))}</b></div>
        <span class="cap">${esc(_('Life remaining'))}</span>
        ${e?.time ? `<span class="life-time"><b><bdi>${esc(e.time)}</bdi></b><small>${esc(_('Estimated time left'))}</small></span>` : e ? `<small>${esc(e.note)}</small>` : ''}
        ${e?.bytes ? `<small>${esc(_('Can still be written'))}: <bdi>${esc(e.bytes)}</bdi></small>` : ''}
      </section>`;
}

function powerCard(d) {
    const days = (d.usage?.days ?? []).slice(-14);
    const dates = days.map(x => x.date);
    return `<section class="card stat">
        <span class="cap">${esc(_('Power-on time'))}</span>
        <b class="stat-value"><bdi>${esc(fmt.hours(d.power_on_hours))}</bdi></b>
        <small><bdi>${esc(fmt.duration(d.power_on_hours))}</bdi>${typeof d.usage?.today_hours === 'number' ? ` · ${esc(_('Today'))} ${esc(fmt.hours(d.usage.today_hours))}` : ''}</small>
        ${dates.length ? `<span class="cap mt">${esc(_('Hours per day'))}</span><span class="hcells strip" style="--days:${dates.length}">${heatCells(d, dates)}</span>` : ''}
      </section>`;
}

function writesCard(d) {
    const days = writtenPerDay([d]);
    if (!days.some(([, v]) => v > 0))
        return stat(_('Data written'), fmt.bytes(d.data_written, d.data_approx), _('Total'));
    return `<section class="card chart"><header class="chart-head"><h3>${esc(_('Written per day'))}</h3></header>${writesBars(days)}</section>`;
}

function dataCard(d) {
    const w = d.data_written, r = d.data_read;
    const [smText, , smLevel] = fmt.smartStatus(d);
    return `<section class="card stat">
        <div class="two"><span><span class="cap">${esc(_('Data written'))}</span><b class="stat-mid"><bdi>${esc(fmt.bytes(w, d.data_approx))}</bdi></b></span>
          <span><span class="cap">${esc(_('Data read'))}</span><b class="stat-mid"><bdi>${esc(fmt.bytes(r, d.data_approx))}</bdi></b></span></div>
        ${w || r ? `<span class="ratio"><i style="flex:${w || 0}"></i><i style="flex:${r || 0}"></i></span>` : ''}
        <div class="mini-kv">
          ${kv(_('Power cycles'), has(d.power_cycles) ? fmt.num(d.power_cycles) : null)}
          ${kv(_('SMART status'), smText, smLevel)}
          ${kv(_('Capacity'), d.capacity ? fmt.bytes(d.capacity) : null)}
        </div>
      </section>`;
}

function volumesCard(d) {
    if (d.volumes?.length) {
        return `<section class="card span-3 vols"><header class="chart-head"><h3>${esc(_('Volumes'))}</h3></header><div class="vol-grid">${d.volumes.map(v => {
            const used = v.size ? (v.size - (v.free ?? 0)) / v.size * 100 : 0;
            const lv = used >= 95 ? 'crit' : used >= 85 ? 'warn' : 'good';
            return `<div class="vol">
              <b class="vol-letter" dir="ltr">${esc(v.letter)}</b>
              <div class="vol-main"><div class="vol-top"><bdi>${esc([v.label, v.fs].filter(Boolean).join(' · '))}</bdi>
                ${v.health && v.health !== 'Healthy' ? `<span class="badge badge-warn">${esc(v.health)}</span>` : ''}
                <span class="vol-free"><bdi>${esc(fmt.bytes(v.free))}</bdi> ${esc(_('free'))} / <bdi>${esc(fmt.bytes(v.size))}</bdi></span></div>
                <span class="bar"><i class="fill-${lv}" style="inline-size:${used.toFixed(1)}%"></i></span></div></div>`;
        }).join('')}</div></section>`;
    }
    const segs = fmt.partitionSegments(d);
    if (!segs.length)
        return '';
    return `<section class="card span-3 vols"><header class="chart-head"><h3>${esc(_('Partitions'))}</h3><small>${esc(fmt.partitionTableName(d.partitions?.table))}</small></header>
      <div class="part-bar">${segs.map(s => `<i class="${s.kind === 'free' ? 'free' : ''}" style="flex:${s.width}" title="${esc(fmt.partitionTitle(s))}"></i>`).join('')}</div>
      <div class="vol-grid">${segs.filter(s => s.kind !== 'free').map(s => {
          const u = fmt.partitionUsage(s);
          const used = u ? u.used / u.size * 100 : null;
          return `<div class="vol"><div class="vol-main"><div class="vol-top"><bdi><b>${esc(fmt.partitionTitle(s))}</b> · ${esc(fmt.partitionFs(s))}</bdi>
            <span class="vol-free"><bdi>${esc(fmt.bytes(s.size))}</bdi></span></div>
            ${used === null ? '' : `<span class="bar"><i class="fill-${used >= 95 ? 'crit' : used >= 85 ? 'warn' : 'good'}" style="inline-size:${used.toFixed(1)}%"></i></span>`}</div></div>`;
      }).join('')}</div></section>`;
}

function livePanel(d) {
    const t = d.temperature ?? {};
    const [tt, tl] = tempText(settings, d);
    const [w, c] = fmt.tempThresholds(settings, d);
    const pos = v => Math.max(0, Math.min(100, (v - 20) / 70 * 100));
    const chips = [[_('Min 24h'), t.min_24h], [_('Max 24h'), t.max_24h], [_('Lifetime max'), t.lifetime_max]].filter(([, v]) => has(v));
    return `<aside class="live" aria-label="${esc(_('Temperature'))}">
        <div class="live-head">${icon('lh-thermometer-symbolic')}<span>${esc(_('Temperature'))}</span>
          ${t.source ? `<small>${esc(_('source: {s}', {s: t.source}))}</small>` : ''}</div>
        <div class="live-temp ${tl === 'ok' || tl === 'unknown' ? '' : `t-${lvl(tl)}`}">${esc(tt)}</div>
        ${t.standby ? `<p class="live-note">${esc(_('Sleeping (not woken up)'))}</p>` : ''}
        <div class="live-spark">${sparkline(t.history, 'good', 92)}</div>
        ${(t.history ?? []).length < 2 ? `<p class="live-note">${esc(_('No history yet'))}</p>` : `<p class="live-note">${esc(_('Last 24 hours'))}</p>`}
        ${chips.length ? `<div class="live-chips">${chips.map(([k, v]) => `<span><small>${esc(k)}</small><b>${esc(fmt.temp(v, unit(), true))}</b></span>`).join('')}</div>` : ''}
        ${typeof t.current === 'number' && w && c ? `<div class="gauge">
          <div class="gauge-bar" dir="ltr"><i style="flex:${Math.max(1, w - 20)}"></i><i style="flex:${Math.max(1, c - w)}"></i><i style="flex:${Math.max(1, 90 - c)}"></i>
            <b class="gauge-mark" style="left:${pos(t.current).toFixed(1)}%"></b></div>
          <div class="gauge-labels" dir="ltr"><span style="left:${pos(w).toFixed(1)}%">${esc(fmt.temp(w, unit(), true))}</span><span style="left:${pos(c).toFixed(1)}%">${esc(fmt.temp(c, unit(), true))}</span></div>
        </div>` : ''}
      </aside>`;
}

/** A RAID logical drive: the disks behind the controller, each with its health. */
function raidCard(d) {
    const r = d.raid ?? {};
    const members = (r.members ?? []).map(k => disks().find(x => x.key === k)).filter(Boolean);
    const sub = [r.controller, r.level, r.array ? _('Array {a}', {a: r.array}) : null].filter(Boolean).join(' · ');
    return `<section class="card span-2 raid-card">
        <header class="chart-head"><h3>${esc(_('Disks in this array'))}</h3>${sub ? `<small><bdi>${esc(sub)}</bdi></small>` : ''}</header>
        ${members.length ? `<div class="raid-list">${members.map(m => {
            const [tt] = tempText(settings, m);
            const meta = [m.raid_member?.label, fmt.kindLabel(m), m.capacity ? fmt.bytes(m.capacity) : null, tt].filter(Boolean).join(' · ');
            return `<button class="raid-row" data-open="${esc(m.key)}">
              <span class="ft-icon">${icon(kindIcon(m))}</span>
              <span class="raid-name"><b><bdi>${esc(displayName(settings, m))}</bdi></b><small><bdi>${esc(meta)}</bdi></small></span>
              <span class="raid-score">${esc(scoreText(m))}</span>${chip(m.health?.level)}</button>`;
        }).join('')}</div>` : `<p class="muted">${esc(fmt.issueText({code: r.tool_missing === 'storcli' ? 'raid_tool_missing_storcli' : r.tool_missing ? 'raid_tool_missing' : 'raid_no_members', params: {}}))}</p>`}
      </section>`;
}

function diskView(d) {
    const cards = d.kind === 'flash'
        ? `${healthCard(d)}${flashCards(d, readTestSummary)}${volumesCard(d)}`
        : d.raid ? `${healthCard(d)}${raidCard(d)}${volumesCard(d)}`
        : `${healthCard(d)}${lifeCard(d)}${powerCard(d)}${writesCard(d)}${dataCard(d)}${volumesCard(d)}`;
    return `${diskHead(d)}<div class="disk-body"><div class="bento">${lockedCard(d)}${cards}</div>${d.kind === 'flash' || d.raid ? '' : livePanel(d)}</div>`;
}

// ------------------------------------------------------------------ one disk: SMART

/** Half-circle gauge; frac 0..1, tick = threshold 0..1 (or null). */
function gauge(label, value, frac, tick, level, sub) {
    const len = Math.PI * 50;
    const a = Math.PI * (1 - (tick ?? 0));
    const tk = tick === null ? '' : `<line class="g-tick" x1="${(60 + 42 * Math.cos(a)).toFixed(1)}" y1="${(60 - 42 * Math.sin(a)).toFixed(1)}" x2="${(60 + 58 * Math.cos(a)).toFixed(1)}" y2="${(60 - 58 * Math.sin(a)).toFixed(1)}"/>`;
    return `<section class="card gauge-card">
        <svg viewBox="0 0 120 68" class="g lvl-${lvl(level)}" role="img" aria-label="${esc(label)} ${esc(value)}">
          <path class="g-track" d="M10 60 A50 50 0 0 1 110 60"/>
          <path class="g-fill" d="M10 60 A50 50 0 0 1 110 60" stroke-dasharray="${(len * Math.max(0, Math.min(1, frac))).toFixed(1)} 999"/>${tk}
        </svg>
        <b class="g-value">${esc(value)}</b><span class="cap">${esc(label)}</span>${sub ? `<small>${esc(sub)}</small>` : ''}
      </section>`;
}

function smartSummary(d) {
    const nv = d.nvme;
    const c = d.counters ?? {};
    if (nv) {
        const cw = nv.critical_warning ?? 0;
        const [w] = fmt.tempThresholds(settings, d);
        return `<section class="smart-top">
          <section class="card hero-card"><b class="hero-num">${esc(cw ? `0x${Number(cw).toString(16)}` : fmt.num(0))}</b>
            <span><b>${esc(_('Critical warning'))}</b><small>${esc(cw ? fmt.issueText({code: 'nvme_critical_warning', params: {value: `0x${Number(cw).toString(16)}`}}) : _('No problems found'))}</small></span></section>
          ${has(nv.available_spare) ? gauge(_('Available spare'), pct(nv.available_spare), nv.available_spare / 100, (nv.available_spare_threshold ?? 0) / 100,
            nv.available_spare <= (nv.available_spare_threshold ?? 0) ? 'critical' : 'good', `${_('Spare threshold')} ${pct(nv.available_spare_threshold ?? 0)}`) : ''}
          ${has(nv.percentage_used) ? gauge(_('Percentage used'), pct(nv.percentage_used), nv.percentage_used / 100, null,
            nv.percentage_used >= 90 ? 'critical' : nv.percentage_used >= 70 ? 'warning' : 'good', has(d.life_remaining) ? `${_('Life remaining')} ${pct(d.life_remaining)}` : '') : ''}
          ${has(nv.temperature) ? gauge(_('Temperature'), fmt.temp(nv.temperature, unit(), true), (nv.temperature - 20) / 70, (w - 20) / 70,
            fmt.tempLevel(settings, d) === 'ok' ? 'good' : fmt.tempLevel(settings, d), `${_('Warning')} ${fmt.temp(w, unit(), true)}`) : ''}
        </section>`;
    }
    const items = [['reallocated', _('Reallocated sectors')], ['pending', _('Pending sectors')],
        ['offline_uncorrectable', _('Uncorrectable sectors')], ['crc_errors', _('CRC errors (cable)')], ['grown_defects', _('Grown defects')]]
        .filter(([k]) => typeof c[k] === 'number');
    if (!items.length)
        return '';
    return `<section class="smart-top">${items.slice(0, 4).map(([k, t], i) => {
        const v = c[k];
        return i === 0
            ? `<section class="card hero-card"><b class="hero-num ${v > 0 ? 'warn' : ''}">${esc(fmt.num(v))}</b><span><b>${esc(t)}</b><small>${esc(v > 0 ? fmt.levelLabel('warning') : _('No problems found'))}</small></span></section>`
            : stat(t, fmt.num(v), '', v > 0 ? 'warning' : null, 'counter');
    }).join('')}</section>`;
}

/** The NVMe health log as [name, value, level]. */
function nvmeRows(d) {
    const nv = d.nvme, u = unit();
    if (!nv)
        return [];
    return [
        [_('Critical warning'), nv.critical_warning ? `0x${Number(nv.critical_warning).toString(16)}` : fmt.num(0), nv.critical_warning ? 'critical' : 'good'],
        [_('Temperature'), fmt.temp(nv.temperature, u)],
        [_('Available spare'), fmt.percent(nv.available_spare), nv.available_spare <= nv.available_spare_threshold ? 'critical' : null],
        [_('Spare threshold'), fmt.percent(nv.available_spare_threshold)],
        [_('Percentage used'), fmt.percent(nv.percentage_used), nv.percentage_used >= 90 ? 'critical' : nv.percentage_used >= 70 ? 'warning' : null],
        [_('Data read'), fmt.bytes(nv.data_units_read * 512000)],
        [_('Data written'), fmt.bytes(nv.data_units_written * 512000)],
        [_('Host read commands'), fmt.num(nv.host_reads)],
        [_('Host write commands'), fmt.num(nv.host_writes)],
        [_('Controller busy time'), _('{n} min', {n: fmt.num(nv.controller_busy_time)})],
        [_('Power cycles'), fmt.num(nv.power_cycles)],
        [_('Power-on hours'), fmt.hours(nv.power_on_hours)],
        [_('Unsafe shutdowns'), fmt.num(nv.unsafe_shutdowns)],
        [_('Media errors'), fmt.num(nv.media_errors), nv.media_errors ? 'warning' : null],
        [_('Error log entries'), fmt.num(nv.num_err_log_entries)],
        [_('Warning temp time'), _('{n} min', {n: fmt.num(nv.warning_temp_time)})],
        [_('Critical temp time'), _('{n} min', {n: fmt.num(nv.critical_comp_time)})],
        ...(nv.temperature_sensors ?? []).map((v, i) => [`${_('Temperature')} ${fmt.num(i + 1)}`, fmt.temp(v, u)]),
    ];
}

function scsiRows(d) {
    const sc = d.scsi;
    if (!sc)
        return [];
    const pair = e => (e ? `${fmt.num(e.corrected)} / ${fmt.num(e.uncorrected)}` : '—');
    const rows = [
        [_('Grown defects'), fmt.num(sc.grown_defects), sc.grown_defects ? 'warning' : null],
        [_('Read: corrected / uncorrected'), pair(sc.read), sc.read?.uncorrected ? 'warning' : null],
        [_('Write: corrected / uncorrected'), pair(sc.write), sc.write?.uncorrected ? 'warning' : null],
        [_('Verify: corrected / uncorrected'), pair(sc.verify), sc.verify?.uncorrected ? 'warning' : null],
        [_('Start/stop cycles'), sc.specified_start_stop ? `${fmt.num(sc.start_stop_cycles)} / ${fmt.num(sc.specified_start_stop)}` : fmt.num(sc.start_stop_cycles)],
        [_('Load/unload cycles'), fmt.num(sc.load_unload_cycles)],
    ];
    if (sc.informational_exception)
        rows.push([_('Status'), sc.informational_exception]);
    return rows;
}

function smartView(d) {
    const out = [];
    const attrs = d.attributes ?? [];
    if (attrs.length) {
        const cols = ['ID', 'Attribute', 'Value', 'Worst', 'Threshold', 'Raw', 'Status'];
        out.push(`<section class="card"><header class="chart-head"><h3>SMART</h3><small>${esc(fmt.num(attrs.length))}</small></header>
          <div class="table-wrap"><table class="table attrs">
          <thead><tr>${cols.map(c => `<th>${esc(_(c))}</th>`).join('')}<th aria-hidden="true"></th></tr></thead><tbody>
          ${attrs.map(a => {
              const v = Number(a.value), th = Number(a.thresh);
              const bar = Number.isFinite(v) && v > 0 ? `<span class="vbar"><i class="lvl-${lvl(ATTR_LEVEL[a.status] ?? 'good')}" style="inline-size:${Math.min(100, v / 253 * 100).toFixed(1)}%"></i>${th > 0 ? `<b style="inset-inline-start:${Math.min(100, th / 253 * 100).toFixed(1)}%"></b>` : ''}</span>` : '';
              return `<tr class="row-${esc(a.status)}"><td>${esc(fmt.num(a.id))}</td>
            <td class="name">${esc((a.name ?? '').replace(/_/g, ' '))}</td><td>${esc(fmt.num(a.value))}</td>
            <td>${esc(fmt.num(a.worst))}</td><td>${esc(fmt.num(a.thresh))}</td><td class="mono">${esc(a.raw ?? '—')}</td>
            <td><span class="badge badge-${lvl(ATTR_LEVEL[a.status] ?? 'good')}">${esc(_(ATTR_STATUS[a.status] ?? 'OK'))}</span></td><td class="vcell">${bar}</td></tr>`;
          }).join('')}
          </tbody></table></div></section>`);
    }
    for (const [name, rows] of [[_('NVMe health log'), nvmeRows(d)], [_('SAS / SCSI counters'), scsiRows(d)]]) {
        if (rows.length)
            out.push(`<section class="card"><header class="chart-head"><h3>${esc(name)}</h3></header><div class="kv-grid">${rows.map(([k, v, l]) => kv(k, v, l)).join('')}</div></section>`);
    }
    if (!out.length) {
        out.push(`<section class="card"><p class="empty">${esc(_('No SMART attributes'))}</p>
          ${d.smart?.error === 'read_failed' ? `<p class="t-warn">${esc(fmt.issueText({code: 'smart_read_failed', params: {}}))}</p>` : ''}
          ${d.smart?.error_detail ? `<pre class="detail-log">${esc(d.smart.error_detail)}</pre>` : ''}</section>`);
    }
    return `${diskHead(d)}${smartSummary(d)}${historyCard(d, unit(), renderView)}${out.join('')}`;
}

// ------------------------------------------------------------------ one disk: self-tests

function testsView(d) {
    if (d.kind === 'flash')
        return `${diskHead(d)}${flashTests(d)}`;
    const st = d.self_test ?? {};
    // ssacli (Windows RAID) cannot start a self-test; a RAID logical drive has none
    const canTest = d.smart?.available && !d.smart?.standby && !st.running && d.raid_member?.source !== 'ssacli' && !d.raid;
    const lr = d.last_request;
    const tests = d.self_tests ?? [];
    const choice = (title, type, iconName) => `<button class="card test-choice" ${canTest ? '' : 'disabled'}
        data-req='${esc(JSON.stringify({action: 'selftest', type, disk: d.key}))}'>
        <span class="tc-icon">${icon(iconName)}</span><b>${esc(title)}</b><span class="tc-go">${icon('play')}</span></button>`;
    const done = typeof st.remaining === 'number' ? 100 - st.remaining : 5;
    return `${diskHead(d)}
      <section class="tests-top">${healthScene(d)}
        ${choice(_('Run short test'), 'short', 'lh-clock-symbolic')}
        ${choice(_('Run extended test'), 'long', 'lh-heart-symbolic')}
      </section>
      <p class="muted pad">${esc(_('Short test takes about 2 minutes, extended can take hours. The disk stays usable.'))}${d.smart?.standby ? ` ${esc(_('Sleeping (not woken up)'))}` : ''}</p>
      ${st.running ? `<section class="card hero-card running-card">
          <div class="run-top"><span><b>${esc(_('Test in progress'))}</b>${typeof st.remaining === 'number' ? `<small>${esc(_('{p}% remaining', {p: fmt.num(st.remaining)}))}</small>` : ''}</span>
            <b class="hero-num">${esc(pct(done))}</b>
            <button class="btn btn-pill btn-ghost" data-req='${esc(JSON.stringify({action: 'abort', disk: d.key}))}'>${icon('stop')}${esc(_('Abort test'))}</button></div>
          <div class="dots" aria-hidden="true">${Array.from({length: 40}, (_x, i) => `<i class="${i < Math.round(done / 2.5) ? 'on' : ''}"></i>`).join('')}</div>
        </section>` : ''}
      ${lr ? `<p class="pad ${lr.ok ? 'muted' : 't-warn'}">${esc(_('Last request: {r}', {r: `${lr.action}${lr.type ? ` (${lr.type})` : ''} — ${lr.ok ? _('accepted') : _('rejected')} · ${fmt.ago(lr.at)}`}))}</p>` : ''}
      <section class="card"><header class="chart-head"><h3>${esc(_('Test history'))}</h3></header>${tests.length ? `<div class="table-wrap"><table class="table">
          <thead><tr><th>${esc(_('Type'))}</th><th>${esc(_('Result'))}</th><th>${esc(_('At hour'))}</th></tr></thead><tbody>
          ${tests.map(t => `<tr><td>${esc(t.type ?? '—')}</td>
            <td><span class="badge badge-${t.passed === true ? 'good' : t.passed === false ? 'crit' : 'unknown'}">${esc(t.status ?? '—')}</span></td>
            <td>${esc(fmt.num(t.hours))}</td></tr>`).join('')}</tbody></table></div>`
        : `<p class="empty">${esc(_('No self-tests recorded'))}</p>`}</section>`;
}

// ------------------------------------------------------------------ one disk: information

function infoView(d) {
    const groups = featureGroups(d);
    const sections = specSections(d, unit());
    const ps = powerStates(d);
    const all = groups.flatMap(([, items]) => items);
    const yes = all.filter(f => f.supported).length;
    const show = f => featFilter === 'all' || (featFilter === 'yes') === f.supported;
    const panel = sec => `<section class="card spec"><header class="chart-head"><h3>${esc(sec.title)}</h3></header>
        ${sec.rows.map(([k, v]) => kv(k, String(v))).join('')}</section>`;
    const summary = sections.find(x => x.id === 'summary');
    const link = sections.find(x => x.id === 'link');
    const vols = (d.volumes ?? []).filter(v => v.letter);
    const passRows = [...(summary?.rows ?? []), ...(link?.rows ?? [])].slice(0, 12);
    const passport = `<section class="card passport">
        <div class="pp-head"><span class="cap">${esc(_('Summary'))}</span><span class="badge badge-ink">${esc(fmt.kindLabel(d))}</span></div>
        <b class="pp-model"><bdi>${esc(d.model || d.name)}</bdi></b>
        <div class="pp-grid">${passRows.map(([k, v]) => `<span><small>${esc(k)}</small><b><bdi>${esc(String(v))}</bdi></b></span>`).join('')}</div>
      </section>`;
    const filterBtn = (id, label, n) => `<button class="${featFilter === id ? 'on' : ''}" aria-pressed="${featFilter === id}" data-ffilter="${id}">${esc(label)} <b>${esc(fmt.num(n))}</b></button>`;
    const featHtml = all.length ? `
      <section class="card fold">
        <header class="chart-head"><h3><button class="fold-btn" data-feat aria-expanded="${featOpen}">${icon(featOpen ? 'chevron-up' : 'chevron-down')}${esc(_('Features'))} <small>${esc(_('Supported'))} ${esc(fmt.num(yes))} / ${esc(fmt.num(all.length))}</small></button></h3>
          ${featOpen ? `<div class="filters small">${filterBtn('all', _('All'), all.length)}${filterBtn('yes', _('Supported'), yes)}${filterBtn('no', _('Not supported'), all.length - yes)}</div>` : ''}</header>
        ${!featOpen ? '' : groups.map(([title, items]) => {
            const rows = items.filter(show);
            return rows.length ? `<div class="feat-group">${groups.length > 1 ? `<h4>${esc(title)}</h4>` : ''}<div class="feat-list">${rows.map(f => `
              <div class="frow ${f.supported ? 'on' : 'off'}" title="${esc(f.supported ? _('Supported') : _('Not supported'))}">
                <span class="fi">${icon(f.supported ? 'check' : 'close')}</span>
                <span class="fname"><b>${esc(f.label)}</b>${f.desc ? `<small>${esc(f.desc)}</small>` : ''}</span>
                ${f.supported && f.detail ? `<span class="fstate">${esc(f.detail)}</span>` : ''}
              </div>`).join('')}</div></div>` : '';
        }).join('')}
      </section>` : `<section class="card"><p class="empty">${esc(_('This disk did not report its features.'))}</p></section>`;
    const maxW = Math.max(...ps.map(p => p.watts ?? 0), 0.001);
    const lat = us => (!us ? '—' : us >= 1000 ? _('{v} ms', {v: fmt.num(us / 1000, 1)}) : _('{v} µs', {v: fmt.num(us)}));
    const psHtml = ps.length ? `
      <section class="card"><header class="chart-head"><h3>${esc(_('Power states'))}</h3><small>${esc(_('{n} power states', {n: ps.length}))}</small></header>
        <div class="ps-list">${ps.map(p => `<div class="ps-row">
            <b dir="ltr">PS${esc(p.id)}</b>
            <span class="ps-bar"><i class="${p.idle ? 'idle' : ''}" style="inline-size:${p.watts === null ? 0 : Math.max(3, p.watts / maxW * 100).toFixed(1)}%"></i></span>
            <b>${p.watts === null ? '—' : esc(_('{v} W', {v: fmt.num(p.watts, 2)}))}</b>
            <span class="badge ${p.idle ? '' : 'badge-good'}">${esc(p.idle ? _('Sleep') : _('Active'))}</span>
            <small>${esc(_('Entry latency'))} ${esc(lat(p.entry))}</small><small>${esc(_('Exit latency'))} ${esc(lat(p.exit))}</small>
          </div>`).join('')}</div></section>` : '';
    const volPanel = vols.length ? `<section class="card spec"><header class="chart-head"><h3>${esc(_('Logical drives'))}</h3></header>
        ${vols.map(v => kv(`⁦${v.letter}⁩`, [v.label, v.fs, fmt.bytes(v.size)].filter(Boolean).join(' · '))).join('')}</section>` : '';
    const rest = sections.filter(x => !['summary', 'link'].includes(x.id)).map(panel).join('');
    return `${diskHead(d)}<div class="info-top">${passport}</div><div class="spec-grid">${link && link.rows.length > 6 ? panel(link) : ''}${volPanel}${rest}</div>${featHtml}${psHtml}`;
}

// ------------------------------------------------------------------ one disk: performance

function perfView(d) {
    return `${diskHead(d)}<div class="perf-body" id="perf-body">${perfBody(d)}</div>`;
}

/** Every second: re-draw the live numbers and charts (only that part of the page). */
function perfTick() {
    if (view !== 'perf')
        return;
    const el = document.getElementById('perf-body');
    const d = disks().find(x => x.key === selected);
    if (el && d)
        el.innerHTML = perfBody(d);
}

// ------------------------------------------------------------------ view switch

function renderView() {
    const el = $('#view');
    const d = disks().find(x => x.key === selected);
    if (view !== 'dashboard' && !d)
        view = 'dashboard';
    else if (view !== 'dashboard' && !hasView(d, view))
        view = 'disk';
    let html = view === 'dashboard' ? dashboardView()
        : view === 'smart' ? smartView(d)
            : view === 'perf' ? perfView(d)
            : view === 'bench' ? `${diskHead(d)}${benchBody(d, settings)}`
            : view === 'tests' ? testsView(d)
            : view === 'surface' ? `${diskHead(d)}${surfacePanel(d)}`
            : view === 'erase' ? `${diskHead(d)}${erasePage(d)}`
            : view === 'unlock' ? `${diskHead(d)}${unlockPanel(d)}`
                : view === 'info' ? infoView(d) : diskView(d);
    // one disk's window: the disk list as a sidebar beside its sections
    if (view !== 'dashboard')
        html = `<div class="disk-layout${shownDisks().length > 1 ? '' : ' single'}">${shownDisks().length > 1 ? `<aside class="disk-side">${switcher(d)}</aside>` : ''}<div class="disk-main">${html}</div></div>`;
    const fresh = el.dataset.v !== `${view}:${selected}`;
    const fromHome = !el.dataset.v || el.dataset.v.startsWith('dashboard:');
    const scroll = fresh ? 0 : el.scrollTop;
    const swPos = [el.querySelector('.switcher')?.scrollLeft ?? 0, el.querySelector('.switcher')?.scrollTop ?? 0];
    el.innerHTML = `<div class="view-in view-${view}">${html}</div>`;
    el.dataset.v = `${view}:${selected}`;
    el.scrollTop = scroll;
    syncLive(view === 'bench' ? d : null, renderView);
    if (fresh)
        playEnter(el.firstElementChild, view !== 'dashboard' && fromHome);
    // keep the disk switcher where it was and bring the selected disk into sight
    const sw = el.querySelector('.switcher'), on = sw?.querySelector('.sw.on');
    if (sw && on) {
        [sw.scrollLeft, sw.scrollTop] = swPos;
        const r = on.getBoundingClientRect(), s = sw.getBoundingClientRect();
        if (r.left < s.left || r.right > s.right)
            sw.scrollLeft += r.left - s.left - (s.width - r.width) / 2;
        if (r.top < s.top || r.bottom > s.bottom)
            sw.scrollTop += r.top - s.top - (s.height - r.height) / 2;
    }
    renderNav();
}

// ------------------------------------------------------------------ motion

const calm = () => matchMedia('(prefers-reduced-motion: reduce)').matches;
const ENTER_PARTS = '.page-head, .tools, .tabs, .filters, .dcard, .card, .chart, .bento > *, .smart-top > *, .tests-top > *, .info-top > *, .spec-grid > *, .running-card';

/** Staggers the parts of a page that was just opened; a refresh of the same page stays still. */
function playEnter(root, fromHome) {
    if (!root || calm())
        return;
    root.classList.add('enter');
    root.classList.toggle('from-home', fromHome);
    // moving between a disk's sections (or disks) animates only the section itself:
    // the sidebar, the disk's name and the section tabs stay still
    const partial = !!root.querySelector('.disk-layout') && !fromHome;
    if (partial)
        root.querySelectorAll('.disk-side, .page-head, .tools, .tabs').forEach(e => e.classList.add('still'));
    let n = 0;
    for (const e of root.querySelectorAll(ENTER_PARTS)) {
        if (e.parentElement.closest('.anim') || e.closest('.still'))
            continue;
        e.classList.add('anim');
        e.style.setProperty('--n', Math.min(n++, 14));
    }
    root.querySelectorAll('.disk-side .sw').forEach((e, i) => e.style.setProperty('--n', Math.min(i, 12)));
    root.querySelectorAll('.wbars').forEach(b => b.querySelectorAll('.wtrack i').forEach((e, i) => e.style.setProperty('--c', i)));
    root.querySelectorAll('.hcells').forEach(r => r.querySelectorAll('.hc').forEach((e, i) => e.style.setProperty('--c', i % 14)));
    root.querySelectorAll('.score-big, .dcard-score, .life-value, .live-temp, .stat-value').forEach(e => e.closest('.still') || countUp(e));
}

const DIGITS = {'۰': 0, '۱': 1, '۲': 2, '۳': 3, '۴': 4, '۵': 5, '۶': 6, '۷': 7, '۸': 8, '۹': 9, '٠': 0, '١': 1, '٢': 2, '٣': 3, '٤': 4, '٥': 5, '٦': 6, '٧': 7, '٨': 8, '٩': 9};

/** Counts the first whole number in an element's text up from zero, keeping the rest of the text. */
function countUp(el) {
    const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    let node;
    while ((node = walk.nextNode()) && !/[\d۰-۹٠-٩]/.test(node.nodeValue));
    if (!node)
        return;
    const text = node.nodeValue;
    const m = text.match(/[\d۰-۹٠-٩][\d۰-۹٠-٩,٬]*/);
    const target = Number(m[0].replace(/[,٬]/g, '').replace(/[۰-۹٠-٩]/g, c => DIGITS[c]));
    if (!Number.isFinite(target) || target < 2)
        return;
    const t0 = performance.now(), dur = Math.min(1100, 500 + target * 6);
    const step = now => {
        if (!node.isConnected)
            return;
        const k = Math.min(1, (now - t0) / dur);
        const v = Math.round(target * (1 - (1 - k) ** 3));
        node.nodeValue = text.slice(0, m.index) + fmt.num(v) + text.slice(m.index + m[0].length);
        if (k < 1)
            requestAnimationFrame(step);
        else
            node.nodeValue = text;
    };
    requestAnimationFrame(step);
}

/** Switches the theme with a circle that spreads from the theme button. */
function themeSwitch(btn, swap) {
    if (!document.startViewTransition || calm())
        return swap();
    const r = btn.getBoundingClientRect();
    const x = r.left + r.width / 2, y = r.top + r.height / 2;
    const end = Math.hypot(Math.max(x, innerWidth - x), Math.max(y, innerHeight - y));
    const t = document.startViewTransition(swap);
    t.ready.then(() => document.documentElement.animate(
        {clipPath: [`circle(0 at ${x}px ${y}px)`, `circle(${end}px at ${x}px ${y}px)`]},
        {duration: 600, easing: 'cubic-bezier(0.22, 1, 0.36, 1)', pseudoElement: '::view-transition-new(root)'})).catch(() => {});
}

function openDisk(key, v = 'disk') {
    selected = key;
    view = v;
    renderView();
}

// ------------------------------------------------------------------ settings dialog

let settingsPage = 'general';

/** Rows that only make sense when another switch is on: [row key, required key]. */
const DEPENDS = [['tray-mode', 'tray-enabled'], ['float-opacity', 'float-enabled'], ['float-locked', 'float-enabled'], ['float-disks', 'float-enabled']];

function syncSettingsDeps(dlg) {
    for (const [key, need] of DEPENDS)
        dlg.querySelector(`[data-row="${key}"]`)?.classList.toggle('off', !settings.o[need]);
}

function renderSettings() {
    const dlg = $('#settings-dlg');
    const s = settings.o;
    const linux = platform.os === 'linux';
    const os = platform.os;
    const sel = (key, options) => `<span class="select"><select data-key="${key}">${options.map(([v, t]) =>
        `<option value="${esc(v)}" ${String(s[key]) === v ? 'selected' : ''}>${esc(t)}</option>`).join('')}</select></span>`;
    const seg = (key, options, fallback = '') => `<div class="seg" role="radiogroup">${options.map(([v, t]) =>
        `<label><input type="radio" name="${key}" value="${esc(v)}" data-key="${key}" ${String(s[key] ?? fallback) === v ? 'checked' : ''}><span>${esc(t)}</span></label>`).join('')}</div>`;
    const sw = key => `<label class="switch"><input type="checkbox" data-key="${key}" ${s[key] ? 'checked' : ''}><i></i></label>`;
    const row = (key, title, control, sub = '') => `<div class="set-row" data-row="${key}"><div><b>${esc(title)}</b>${sub ? `<small>${esc(sub)}</small>` : ''}</div>${control}</div>`;
    const group = (title, rows) => `<div class="set-group">${title ? `<h4>${esc(title)}</h4>` : ''}<div class="set-card">${rows}</div></div>`;
    const num = key => `<span class="num-in"><input type="number" min="20" max="100" data-key="${key}" value="${esc(s[key])}"><i>°C</i></span>`;
    const opacity = Number(s['float-opacity'] ?? 94);
    const aliases = s['disk-aliases'] ?? {};
    const theme = s.theme || 'auto';
    const themeCard = (v, t) => `<label class="theme-pick ${theme === v ? 'on' : ''}"><input type="radio" name="theme" value="${v}" data-key="theme" ${theme === v ? 'checked' : ''}>
        <span class="tp-shot tp-${v}" aria-hidden="true"><i></i><i></i><i></i></span><span class="tp-name">${esc(t)}</span></label>`;

    const pages = [
        ['general', 'settings', _('General'), `
          <div class="set-group"><h4>${esc(_('Theme'))}</h4><div class="theme-row" role="radiogroup" aria-label="${esc(_('Theme'))}">
            ${themeCard('light', _('Light'))}${themeCard('dark', _('Dark'))}${themeCard('auto', _('Automatic'))}</div></div>
          ${group('', `
            ${row('language', _('Language'), sel('language', languageChoices(_('Automatic'))))}
            ${row('temp-unit', _('Temperature unit'), seg('temp-unit', [['C', '°C'], ['F', '°F']]))}
            ${row('autostart', _('Start at login'), sw('autostart'))}`)}`],
        ['tray', 'tray', os === 'macos' ? _('Menu bar') : _('Tray icon'), `
          ${group('', `
            ${row('tray-enabled', _('Show temperature in the tray'), sw('tray-enabled'), linux ? _('GNOME shows temperatures in the top panel through the Disk Guardian extension.') : '')}
            ${row('tray-mode', _('Show'), seg('tray-mode', [['max', _('Hottest disk')], ['default', _('Default disk')], ['all', _('All disks')]]))}`)}`],
        ...(os === 'windows' ? [['taskbar', 'taskbar', _('Taskbar'), `
          ${group('', row('taskbar-enabled', _('Show in the taskbar'), sw('taskbar-enabled'), _('Temperatures next to the clock, inside the Windows taskbar.')))}`],
          ['explorer', 'shield', _('File Explorer'), `
          ${group('', row('explorer-health', _('Show health on drives'), sw('explorer-health'), _('Health score and a colored badge on every drive in This PC.')))}`]] : []),
        ['widget', 'widget', _('Floating widget'), `
          ${group('', `
            ${row('float-enabled', _('Show floating widget'), sw('float-enabled'))}
            ${row('float-opacity', _('Opacity'), `<div class="range"><input type="range" min="40" max="100" data-key="float-opacity" value="${esc(opacity)}" style="--p:${(opacity - 40) / 60 * 100}%"><output>${esc(pct(opacity))}</output></div>`)}
            ${row('float-locked', _('Lock position'), sw('float-locked'))}`)}
          ${disks().length ? `<div class="set-group" data-row="float-disks"><h4>${esc(_('Disks in the widget'))}</h4><div class="set-card">
            ${disks().map(d => `<div class="set-row limit-row">${icon(kindIcon(d), 'disk-ico')}
              <div><b>${esc(displayName(settings, d))}</b><small>${esc([deviceName(d), d.capacity ? fmt.bytes(d.capacity) : ''].filter(Boolean).join(' · '))}</small></div>
              <label class="chk"><input type="checkbox" data-fdisk="${esc(d.key)}" ${(s['float-disks'] ?? []).includes(d.key) ? 'checked' : ''}><i></i></label></div>`).join('')}
          </div><p class="set-note">${esc(_('Pick one disk or several. With none picked, the widget shows the default disk.'))}</p></div>` : ''}`],
        ['alerts', 'bell', _('Alerts'), alertsPage(group, row, sel)],
        ['email', 'mail', _('E-mail'), emailPage(group, row, sw, seg)],
        ['temps', 'lh-thermometer-symbolic', _('Temperature limits'), `
          ${group('', row('temp-from-disk', _('Use the limits each disk reports'), sw('temp-from-disk'),
            _('Most disks report the temperatures they are made for (recommended).')))}
          <div class="set-group"><h4>${esc(s['temp-from-disk'] ? _('For disks that report no limits') : _('Limits per disk type'))}</h4><div class="set-card"><div class="thresholds">
            <span></span><span class="th th-warn">${esc(_('Warning'))}</span><span class="th th-crit">${esc(_('Critical'))}</span>
            ${['hdd', 'ssd', 'nvme'].map(k => `<span class="kind">${icon(k)}${esc(fmt.kindLabel({kind: k}))}</span>${num(`temp-warn-${k}`)}${num(`temp-crit-${k}`)}`).join('')}
          </div></div></div>
          ${disks().length ? group(_('Limits in use'), disks().map(d => {
              const [w, c] = fmt.tempThresholds(settings, d);
              const own = s['temp-from-disk'] && fmt.diskTempLimits(d).some(Boolean);
              return `<div class="set-row limit-row">${icon(kindIcon(d), 'disk-ico')}
                <div><b>${esc(displayName(settings, d))}</b><small>${esc(own ? _('Reported by the disk') : _('By disk type'))}</small></div>
                <span class="lim lim-warn">${esc(fmt.temp(w, unit(), true))}</span><span class="lim lim-crit">${esc(fmt.temp(c, unit(), true))}</span></div>`;
          }).join('')) : ''}`],
        ['disks', 'hdd', _('Disks'), disks().length ? group('', disks().map(d => `<div class="set-row disk-row">
              ${icon(kindIcon(d), 'disk-ico')}
              <div><b>${esc(d.model || d.name)}</b><small>${esc([deviceName(d), fmt.bytes(d.capacity), d.serial].filter(Boolean).join(' · '))}</small></div>
              <input type="text" class="text-in" data-alias="${esc(d.key)}" placeholder="${esc(_('Display name'))}" value="${esc(aliases[d.key] ?? '')}">
              <label class="switch" title="${esc(_('Show in panel'))}"><input type="checkbox" data-show="${esc(d.key)}" ${hidden().includes(d.key) ? '' : 'checked'}><i></i></label>
            </div>`).join('')) : `<p class="set-note">${esc(_('Start the collector to see your disks here.'))}</p>`],
        ['updates', 'download', _('Updates'), updatesPage(group, row, sw)],
        ['about', 'info', _('About'), `
          <div class="set-card about-box">
            <span class="brand-mark big">${brandGlyph()}</span>
            <h4>${esc(ABOUT.name)}</h4>
            <p>${esc(_('Version'))} <span class="mono">${esc(platform.version ?? '')}</span> · ${esc(platform.os ?? '')}</p>
            <p class="about-desc">${esc(_(ABOUT_DESCRIPTION))}</p>
          </div>
          ${group('', [
              [_('Created by'), esc(ABOUT.author)],
              [_('Created'), esc(aboutDate(ABOUT.created, getLanguageTag()))],
              [_('Last updated'), esc(aboutDate(ABOUT.updated, getLanguageTag()))],
              [_('Source code'), `<span class="mono sel" dir="ltr">${esc(ABOUT.repo.replace(/^https:\/\//, ''))}</span>`],
          ].map(([k, v]) => `<div class="set-row about-row"><div><b>${esc(k)}</b></div><span>${v}</span></div>`).join(''))}
          ${snap.path ? `<p class="set-note"><span class="mono sel" dir="ltr">${esc(snap.path)}</span></p>` : ''}`],
    ];
    if (!pages.some(p => p[0] === settingsPage))
        settingsPage = 'general';
    const title = pages.find(p => p[0] === settingsPage)[2];

    const keepScroll = dlg.open ? dlg.querySelector('.set-pages')?.scrollTop ?? 0 : 0;
    dlg.innerHTML = `<form method="dialog" class="settings">
      <nav class="set-nav">
        <h2>${esc(_('Settings'))}</h2>
        ${pages.map(([id, ico, t]) => `<button type="button" data-page="${id}" class="${id === settingsPage ? 'on' : ''}">${icon(ico)}<span>${esc(t)}</span></button>`).join('')}
      </nav>
      <div class="set-main">
        <header class="set-head"><h3>${esc(title)}</h3><button class="icon-btn" value="close" title="${esc(_('Close'))}" aria-label="${esc(_('Close'))}">${icon('close')}</button></header>
        <div class="set-pages">${pages.map(([id, , , body]) => `<section class="set-page" data-page-body="${id}" ${id === settingsPage ? '' : 'hidden'}>${body}</section>`).join('')}</div>
      </div></form>`;

    for (const b of dlg.querySelectorAll('[data-page]')) {
        b.addEventListener('click', () => {
            settingsPage = b.dataset.page;
            for (const x of dlg.querySelectorAll('[data-page]'))
                x.classList.toggle('on', x === b);
            for (const x of dlg.querySelectorAll('[data-page-body]'))
                x.hidden = x.dataset.pageBody !== settingsPage;
            dlg.querySelector('.set-head h3').textContent = b.textContent.trim();
            dlg.querySelector('.set-pages').scrollTop = 0;
        });
    }
    for (const el of dlg.querySelectorAll('[data-key]')) {
        el.addEventListener('change', () => {
            const k = el.dataset.key;
            const v = el.type === 'checkbox' ? el.checked : el.type === 'number' || el.type === 'range' ? Number(el.value) : el.value;
            settings.o[k] = v;
            syncSettingsDeps(dlg);
            if (k === 'theme') {
                applyTheme();
                renderNav();
                for (const p of dlg.querySelectorAll('.theme-pick'))
                    p.classList.toggle('on', p.querySelector('input').checked);
            }
            saveSettings({[k]: v});
            // the limits in use follow these
            if (k === 'temp-from-disk' || k.startsWith('temp-warn-') || k.startsWith('temp-crit-'))
                setTimeout(renderSettings, 0);
            if (k.startsWith('email-'))
                syncEmailState(dlg);
        });
    }
    bindAlertSettings(dlg);
    const range = dlg.querySelector('input[type="range"]');
    range?.addEventListener('input', () => {
        range.style.setProperty('--p', `${(range.value - 40) / 60 * 100}%`);
        range.nextElementSibling.textContent = pct(Number(range.value));
    });
    for (const el of dlg.querySelectorAll('[data-alias]')) {
        el.addEventListener('change', () => {
            const a = {...(settings.o['disk-aliases'] ?? {})};
            if (el.value.trim())
                a[el.dataset.alias] = el.value.trim();
            else
                delete a[el.dataset.alias];
            saveSettings({'disk-aliases': a});
        });
    }
    for (const el of dlg.querySelectorAll('[data-show]')) {
        el.addEventListener('change', () => {
            const set = new Set(hidden());
            if (el.checked)
                set.delete(el.dataset.show);
            else
                set.add(el.dataset.show);
            saveSettings({'hidden-disks': [...set]});
        });
    }
    bindUpdatesPage();
    syncSettingsDeps(dlg);
    dlg.querySelector('.set-pages').scrollTop = keepScroll;
}

// ------------------------------------------------------------------ settings: alerts + e-mail

const EVENT_LABEL = {
    'failure': ['Failure expected', 'The disk reports that it is failing'],
    'health-warn': ['Health below', null, 'alert-health-warn'],
    'health-crit': ['Health below', null, 'alert-health-crit'],
    'temp-warn': ['Temperature above the warning limit', null],
    'temp-crit': ['Temperature above the critical limit', null],
    'errors': ['New disk errors', 'More bad sectors, CRC or media errors'],
    'space': ['Free space below', 'Any drive or partition of the disk', 'alert-space'],
    'test': ['Test finished', 'Self-test or read test'],
    'added': ['Disk connected', null],
    'removed': ['Disk disconnected', null],
};
const ACTION_LABEL = {notify: 'Notification', sound: 'Sound', email: 'E-mail'};

function alertsPage(group, row, sel) {
    const s = settings.o;
    const pctIn = key => `<span class="num-in pct-in"><input type="number" min="1" max="99" data-key="${key}" value="${esc(s[key])}"><i>%</i></span>`;
    const lvlDot = ev => (ev.endsWith('-crit') || ev === 'failure' ? 'crit' : ev.endsWith('-warn') ? 'warn' : '');
    const head = ACTIONS.map(a => `<th>${esc(_(ACTION_LABEL[a]))}</th>`).join('');
    const rows = EVENTS.map(([ev]) => {
        const [label, sub, key] = EVENT_LABEL[ev];
        return `<tr><td><div class="ev"><i class="ev-dot ${lvlDot(ev)}"></i><span><b>${esc(_(label))}</b>${key ? pctIn(key) : ''}${sub ? `<small>${esc(_(sub))}</small>` : ''}</span></div></td>
          ${ACTIONS.map(a => `<td><label class="chk" title="${esc(_(ACTION_LABEL[a]))}"><input type="checkbox" data-alert="${ev}:${a}" ${alertOn(settings, ev, a) ? 'checked' : ''}><i></i></label></td>`).join('')}</tr>`;
    }).join('');
    return `
      <div class="set-group"><div class="set-card"><table class="alert-table">
        <thead><tr><th>${esc(_('When'))}</th>${head}</tr></thead><tbody>${rows}</tbody></table></div>
        <p class="set-note" data-email-hint ${emailReady(settings) ? 'hidden' : ''}>${esc(_('E-mails are sent once the e-mail settings are filled in.'))}
          <button type="button" class="link-btn" data-goto="email">${esc(_('E-mail'))}</button></p></div>
      ${group('', `
        ${row('alert-repeat', _('Alert again while it lasts'), sel('alert-repeat', [['0', _('Never')], ['1', _('Every hour')], ['6', _('Every 6 hours')], ['24', _('Every day')]]))}
        <div class="set-row"><div><b>${esc(_('Try it'))}</b><small>${esc(_('Shows a notification or plays the alert sound now.'))}</small></div>
          <div class="btn-row"><button type="button" class="btn btn-pill" data-test="notify">${icon('bell')}${esc(_('Notification'))}</button>
          <button type="button" class="btn btn-pill" data-test="sound">${icon('play')}${esc(_('Sound'))}</button></div></div>`)}`;
}

function emailPage(group, row, sw, seg) {
    const s = settings.o;
    const txt = (key, type = 'text', ph = '') => `<input type="${type}" class="text-in" dir="ltr" spellcheck="false" data-key="${key}" value="${esc(s[key] ?? '')}" placeholder="${esc(ph)}">`;
    return `
      ${group('', row('email-enabled', _('Send e-mail alerts'), sw('email-enabled'), _('Alerts with an e-mail tick in the Alerts table are sent to you.')))}
      ${group(_('Server'), `
        ${row('email-server', _('SMTP server'), txt('email-server', 'text', 'smtp.gmail.com'))}
        ${row('email-port', _('Port'), `<input type="number" class="text-in port-in" dir="ltr" min="1" max="65535" data-key="email-port" value="${esc(s['email-port'] ?? 587)}">`)}
        ${row('email-security', _('Encryption'), seg('email-security', [['starttls', 'STARTTLS'], ['ssl', 'SSL/TLS'], ['none', _('None')]], 'starttls'))}
        ${row('email-user', _('Username'), txt('email-user', 'text', 'name@example.com'), _('Leave empty if the server needs no sign-in.'))}
        ${row('email-password', _('Password'), `<input type="password" class="text-in" dir="ltr" data-secret autocomplete="new-password" placeholder="${emailPwSet ? '••••••••' : ''}">`,
            _('Gmail and Outlook need an app password, not your usual one. It is kept only on this computer.'))}`)}
      ${group(_('Message'), `
        ${row('email-name', _('Sender name'), txt('email-name', 'text', 'Disk Guardian'))}
        ${row('email-from', _('Sender e-mail'), txt('email-from', 'email', 'name@example.com'), _('Empty: the username.'))}
        ${row('email-to', _('Recipient e-mail'), txt('email-to', 'text', 'name@example.com'), _('Separate several addresses with commas.'))}
        ${row('email-cc', _('CC (carbon copy)'), txt('email-cc'))}
        ${row('email-bcc', _('BCC (blind carbon copy)'), txt('email-bcc'))}`)}
      ${group('', `
        ${row('email-daily', _('Daily status e-mail'), sw('email-daily'), _('The health of every disk, once a day.'))}
        ${row('email-daily-time', _('At'), `<input type="time" class="text-in time-in" dir="ltr" data-key="email-daily-time" value="${esc(s['email-daily-time'] || '12:00')}">`)}`)}
      <div class="set-group"><div class="btn-row"><button type="button" class="btn btn-primary btn-pill" data-test="email">${icon('mail')}${esc(_('Send test e-mail'))}</button>
        <span class="mail-result" data-mail-result></span></div></div>`;
}

function syncEmailState(dlg) {
    const hint = dlg.querySelector('[data-email-hint]');
    if (hint)
        hint.hidden = emailReady(settings);
    dlg.querySelector('[data-row="email-daily-time"]')?.classList.toggle('off', !settings.o['email-daily']);
}

function bindAlertSettings(dlg) {
    for (const el of dlg.querySelectorAll('[data-fdisk]')) {
        el.addEventListener('change', () => {
            const keys = [...dlg.querySelectorAll('[data-fdisk]')].filter(c => c.checked).map(c => c.dataset.fdisk);
            settings.o['float-disks'] = keys;
            saveSettings({'float-disks': keys});
        });
    }
    for (const el of dlg.querySelectorAll('[data-alert]')) {
        el.addEventListener('change', () => {
            const [ev, act] = el.dataset.alert.split(':');
            const all = {...(settings.o.alerts ?? {})};
            all[ev] = {...(all[ev] ?? {}), [act]: el.checked};
            settings.o.alerts = all;
            saveSettings({alerts: all});
        });
    }
    dlg.querySelector('[data-secret]')?.addEventListener('change', async e => {
        const el = e.currentTarget;
        try {
            await invoke('set_email_password', {password: el.value});
            emailPwSet = Boolean(el.value);
            el.value = '';
            el.placeholder = emailPwSet ? '••••••••' : '';
            toast(_('Saved'), 'good');
        } catch (err) {
            toast(String(err), 'warn');
        }
    });
    for (const b of dlg.querySelectorAll('[data-goto]'))
        b.addEventListener('click', () => dlg.querySelector(`.set-nav [data-page="${b.dataset.goto}"]`)?.click());
    for (const b of dlg.querySelectorAll('[data-test]')) {
        b.addEventListener('click', async () => {
            const kind = b.dataset.test;
            if (kind !== 'email')
                return testAlert(kind).catch(err => toast(String(err), 'warn'));
            const out = dlg.querySelector('[data-mail-result]');
            b.disabled = true;
            out.className = 'mail-result';
            out.textContent = _('Sending…');
            try {
                await sendTestMail(null);
                out.classList.add('t-good');
                out.textContent = _('Sent. Check the inbox of {to}.', {to: settings.o['email-to']});
            } catch (err) {
                out.classList.add('t-crit');
                out.textContent = `${_('Could not send')}: ${err}`;
            }
            b.disabled = false;
        });
    }
    syncEmailState(dlg);
}

async function openSettings(page = null) {
    if (page)
        settingsPage = page;
    emailPwSet = await invoke('email_password_set').catch(() => false);
    renderSettings();
    const dlg = $('#settings-dlg');
    if (!dlg.open)
        dlg.showModal();
}

const openUpdates = () => openSettings('updates');

/** App mark (same drawing as the app icon); colors come from CSS. */
function brandGlyph() {
    return `<svg viewBox="0 0 256 256" aria-hidden="true"><rect class="bg-body" x="40" y="70" width="176" height="116" rx="26"/>
      <polyline class="bg-pulse" points="62,122 96,122 112,92 134,152 152,104 166,122 194,122"/><polyline class="bg-pulse bg-run" pathLength="1" points="62,122 96,122 112,92 134,152 152,104 166,122 194,122"/><circle class="bg-led" cx="188" cy="160" r="11"/></svg>`;
}

// ------------------------------------------------------------------ window frame (custom title bar)

function bindWindowFrame() {
    const win = currentWindow();
    const bar = $('.topbar');
    const NO_DRAG = 'button, input, select, a, .win-ctl, .nav';
    bar.addEventListener('mousedown', e => {
        if (e.button !== 0 || e.target.closest(NO_DRAG))
            return;
        if (e.detail === 2)
            win.toggleMaximize();
        else
            win.startDragging();
    });
    $('#win-min').addEventListener('click', () => win.minimize());
    $('#win-max').addEventListener('click', () => win.toggleMaximize());
    $('#win-close').addEventListener('click', () => win.close());
    const syncMax = async () => {
        const max = await win.isMaximized().catch(() => false);
        const b = $('#win-max');
        b.querySelector('.ico').style.setProperty('--i', `url(../icons/${max ? 'win-restore' : 'win-max'}.svg)`);
        b.title = _(max ? 'Restore' : 'Maximize');
        document.documentElement.classList.toggle('maximized', max);
    };
    win.onResized(syncMax);
    syncMax();
}

// ------------------------------------------------------------------ wiring

function renderAll() {
    const list = disks();
    if (!list.some(d => d.key === selected))
        selected = (list.find(d => d.key === settings.get_string('default-disk')) ?? list[0])?.key ?? null;
    $('#brand-mark').innerHTML = brandGlyph();
    renderStatus();
    renderBanner();
    if (!document.querySelector('#view select:is([data-erase-method], [data-unlock-set]):focus')) // an open list stays open
        renderView();
    updateSurface();
}

async function refreshState() {
    try {
        snap = await loadState();
    } catch (e) {
        snap = {status: 'error', state: null, error: String(e)};
    }
    checkAlerts(snap);
    // the window is hidden while the app is in the tray: draw it when it is shown
    if (document.visibilityState === 'hidden') {
        staleView = true;
        return;
    }
    renderAll();
}

async function testAll() {
    const list = shownDisks().filter(d => d.smart?.available && !d.smart?.standby && !d.self_test?.running
        && d.raid_member?.source !== 'ssacli' && !d.raid);
    let err = null;
    for (const d of list)
        err = (await sendRequest({action: 'selftest', type: 'short', disk: d.key})) ?? err;
    toast(err ?? _('Request sent'), err ? 'warn' : 'good');
}

function bind() {
    $('#view').addEventListener('change', e => {
        if (e.target.dataset.eraseMethod) {
            chooseMethod(e.target);
            e.target.blur();
            renderView();
        } else if (e.target.dataset.unlockSet) {
            setUnlock(e.target);
            e.target.blur();
            renderView();
        } else if ('benchRuns' in e.target.dataset) {
            setBenchRuns(e.target.value);
            renderView();
        }
    });
    $('#view').addEventListener('click', async e => {
        const t = e.target;
        if (t.closest('[data-more]')) {
            moreOpen = !moreOpen;
            renderView();
            return moreOpen && $('.more-menu button')?.focus();
        }
        moreOpen = false; // a click on one of its entries draws the page again below
        const open = t.closest('[data-open]');
        if (open)
            return openDisk(open.dataset.open);
        const tab = t.closest('[data-tab]');
        if (tab) {
            view = tab.dataset.tab;
            return renderView();
        }
        if (t.closest('[data-home]')) {
            view = 'dashboard';
            return renderView();
        }
        const sw = t.closest('[data-disk]');
        if (sw) {
            selected = sw.dataset.disk;
            return renderView();
        }
        const df = t.closest('[data-dfilter]');
        if (df) {
            dashFilter = df.dataset.dfilter;
            return renderView();
        }
        if (t.closest('[data-feat]')) {
            featOpen = !featOpen;
            return renderView();
        }
        const ff = t.closest('[data-ffilter]');
        if (ff) {
            featFilter = ff.dataset.ffilter;
            return renderView();
        }
        const star = t.closest('[data-star]');
        if (star) {
            saveSettings({'default-disk': star.dataset.star, 'float-enabled': true});
            settings.o['default-disk'] = star.dataset.star;
            return renderView();
        }
        if (t.closest('[data-report]')) {
            const d = disks().find(x => x.key === selected);
            renderView(); // closes the menu
            return openReport(d, {unit: unit(), render: renderView, version: platform.version ?? '', readTest: readTestSummary(d),
                attrStatus: a => [_(ATTR_STATUS[a.status] ?? 'OK'), ATTR_LEVEL[a.status] ?? 'good'],
                groups: [[_('NVMe health log'), nvmeRows(d)], [_('SAS / SCSI counters'), scsiRows(d)]].filter(g => g[1].length)});
        }
        if (t.closest('[data-rename]')) {
            renderView();
            return openSettings('disks');
        }
        if (t.closest('[data-testall]'))
            return testAll();
        const sf = t.closest('[data-surface]');
        if (sf)
            return openSurface(selected, sf.dataset.surface);
        if (t.closest('[data-bench-share]'))
            return shareBench(disks().find(d => d.key === selected), settings);
        const er = t.closest('[data-erase]');
        if (er)
            return er.disabled ? undefined : startErase(settings, disks().find(d => d.key === er.dataset.erase), renderView);
        const un = t.closest('[data-unlock]');
        if (un)
            return un.disabled ? undefined : startUnlock(settings, disks().find(d => d.key === un.dataset.key), un.dataset.unlock === 'keep', renderView);
        const r = t.closest('[data-req]');
        if (r && !r.disabled) {
            if (r.dataset.confirm && !await confirmAsk(r.dataset.confirm, r.dataset.confirmOk, Boolean(r.dataset.confirmDanger)))
                return;
            const err = await sendRequest(JSON.parse(r.dataset.req));
            toast(err ?? _('Request sent'), err ? 'warn' : 'good');
        }
    });
    $('#btn-refresh').addEventListener('click', async e => {
        const b = e.currentTarget;
        b.classList.add('spin');
        const err = await sendRequest({action: 'refresh'});
        toast(err ?? _('Refreshing…'), err ? 'warn' : 'info');
        await refreshState();
        setTimeout(() => b.classList.remove('spin'), 600);
    });
    $('#btn-theme').addEventListener('click', e => {
        const next = effectiveDark() ? 'light' : 'dark';
        themeSwitch(e.currentTarget, () => {
            settings.o.theme = next;
            applyTheme();
            renderNav();
        });
        saveSettings({theme: next});
    });
    $('#btn-settings').addEventListener('click', () => openSettings());
    // click on the dimmed backdrop closes the dialog
    $('#settings-dlg').addEventListener('mousedown', e => {
        if (e.target === e.currentTarget)
            e.currentTarget.close();
    });
    matchMedia('(prefers-color-scheme: dark)').addEventListener('change', renderNav);
    // only the menu goes: drawing the page again would lose the click that closed it
    const closeMore = () => {
        moreOpen = false;
        $('.more-menu')?.remove();
        $('[data-more]')?.setAttribute('aria-expanded', 'false');
    };
    document.addEventListener('pointerdown', e => moreOpen && !e.target.closest('.more') && closeMore());
    window.addEventListener('keydown', e => {
        if (e.key === 'Escape' && moreOpen) {
            closeMore();
            $('[data-more]')?.focus();
        }
        if (e.key === 'F5' || (e.key === 'r' && (e.ctrlKey || e.metaKey))) {
            e.preventDefault();
            $('#btn-refresh').click();
        }
    });
}

async function init() {
    settings = await loadSettings();
    platform = await invoke('platform_info');
    document.documentElement.dataset.os = platform.os;
    applyTheme();
    applyLanguage(settings);
    bindWindowFrame();
    const m = location.hash.match(/disk=([^&]+)/);
    if (m) {
        selected = decodeURIComponent(m[1]);
        view = 'disk';
    }
    const v = location.hash.match(/view=([a-z]+)/);
    if (v && VIEWS.includes(v[1]))
        view = v[1];
    bind();
    initSurface({settings, disks});
    initUpdates({settings, platform, openUpdates});
    initAlerts({settings, platform, disks});
    initHistory();
    startPerf(() => shownDisks().map(perfId), perfTick);
    document.addEventListener('visibilitychange', () => {
        if (document.visibilityState === 'visible' && staleView) {
            staleView = false;
            renderAll();
        }
    });
    await refreshState();
    listen('state-changed', refreshState);
    listen('settings-changed', e => {
        const langBefore = getLanguage();
        settings.o = e.payload;
        applyTheme();
        applyLanguage(settings);
        renderAll();
        refreshUpdates();
        const dlg = $('#settings-dlg');
        if (dlg.open && langBefore !== getLanguage())
            renderSettings();
        else if (dlg.open)
            syncSettingsDeps(dlg);
    });
    listen('select-disk', e => {
        selected = e.payload;
        view = 'disk';
        renderAll();
    });
    setInterval(renderStatus, 5000);
}

init().catch(e => {
    document.body.innerHTML = `<pre class="fatal">${esc(e?.stack ?? e)}</pre>`;
});
