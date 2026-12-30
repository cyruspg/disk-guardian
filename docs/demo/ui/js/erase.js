// The Erase page: secure erase of NVMe SSDs, overwriting for every other drive (the surface
// test "reinit", surface.js). The secure erase itself is in erase.rs, started through the administrator prompt (start_write_test in app.rs).
import {_, getLanguage, fmt, esc, icon, kv, lvl, invoke, toast, displayName, deviceId} from './common.js';
import {confirmAsk, took} from './flash.js';
import {eraseScene, sceneCard} from './art.js';

const METHODS = {
    block: {label: () => _('Erase all memory blocks (sanitize)'),
        desc: () => _('The SSD erases every memory block, including the spare areas. The most thorough method.')},
    crypto: {label: () => _('Delete the encryption key (sanitize)'),
        desc: () => _('The SSD always stores its data encrypted. It throws its key away, so everything on it becomes unreadable. Takes seconds.')},
    format: {label: () => _('Format with data erase'),
        desc: () => _('The older command. The spare areas may not be included.')},
    format_crypto: {label: () => _('Format with a new encryption key'),
        desc: () => _('The older command. The spare areas may not be included.')},
};
const chosen = new Map(); // disk key -> method
const starting = new Set();

const methodOf = d => (d.erase.methods.includes(chosen.get(d.key)) ? chosen.get(d.key) : d.erase.methods[0]);

function blockedText(why) {
    switch (why) {
    case 'system': return document.documentElement.dataset.os === 'windows'
        ? _('Windows is on this drive. To protect it, erasing is turned off here.')
        : _('The operating system uses this drive. To protect it, erasing is turned off here.');
    case 'boot': return _('The computer needs this drive to start. To protect it, erasing is turned off here.');
    case 'readonly': return _('The drive is write-protected.');
    case 'password': return _('This drive is locked with a password');
    case 'windows': return _('Secure erase needs Windows 10 version 1903 or later.');
    default: return _('This SSD offers no secure erase that the app can start.');
    }
}

function errorText(e) {
    switch (e) {
    case 'busy': return _('The drive is in use. Close the files and programs that use it (on Linux, unmount it), then try again.');
    case 'boot': return blockedText('boot');
    case 'unsupported': return blockedText('unsupported');
    case 'no_identify':
    case 'another_drive':
    case 'namespaces': return _('The drive could not be identified for certain. Nothing was erased.');
    case 'already_running': return _('The SSD is already erasing itself.');
    case 'locked': return _('The SSD refused the command. It may be locked by a password or by the BIOS.');
    case 'erase_failed': return _('The erase failed. The SSD may refuse to work until it is erased again.');
    case 'service_ended': return _('The collector service ended. The SSD finishes the erase by itself.');
    case 'no_answer': return _('The drive stopped answering. Check its cable or port.');
    default: return String(e).startsWith('refused ') ? `${_('The SSD or the system refused the command. Nothing was erased.')} (${String(e).slice(8)})` : e;
    }
}

/** Text and level of a finished erase (also of its short entry in the test history). */
export function eraseText(e) {
    if (e.error)
        return [errorText(e.error), 'warning'];
    if (e.aborted)
        return [_('Stopped'), 'warning'];
    switch (e.verdict) {
    case 'erased': return e.checked > 0
        ? [_('SSD erased. The old data is gone at all {n} places that were checked.', {n: fmt.num(e.checked)}), 'good']
        : [_('The SSD reports that it is erased. It held no data at the places that were checked, so this could not be confirmed.'), 'good'];
    case 'not_erased': return [_('The SSD reports success, but old data can still be read. Do not rely on this erase.'), 'critical'];
    default: return [_('The SSD reports that it is erased, but it cannot be read now. Restart the computer and run a read test.'), 'warning'];
    }
}

function body(d) {
    const e = d.flash_tests?.erase;
    if (e?.running) {
        const text = e.phase === 'check' ? _('Checking that the old data is gone…') : _('Erasing…');
        return `<div class="running"><b>${esc(text)}${e.progress > 0 ? ` ${esc(fmt.num(e.progress, 1))}${getLanguage() === 'fa' ? '٪' : '%'}` : ''}</b>
            <span class="bar"><i class="fill-good" style="inline-size:${Number(e.progress) || 0}%"></i></span>
            <span class="muted">${esc(_('This cannot be stopped. Do not switch the computer off.'))}</span></div>`;
    }
    const done = e?.finished ? eraseText(e) : null;
    const last = done ? `<div class="issue issue-${lvl(done[1])}">${icon(done[1] === 'good' ? 'ok' : done[1] === 'critical' ? 'error' : 'warning')}<span>${esc(done[0])}</span></div>
        <div class="kv-grid">${kv(_('Erase method'), METHODS[e.method]?.label())}${kv(_('Last run'), fmt.ago(e.finished))}${kv(_('Duration'), took(e.finished - e.started))}</div>` : '';
    // the drive the computer runs from: nothing is wrong with it, so no warning
    if (['system', 'boot'].includes(d.erase.blocked))
        return `<div class="issue issue-unknown">${icon('shield')}<span><b>${esc(blockedText(d.erase.blocked))}</b><br>
            <span class="muted">${esc(_('To erase the whole SSD, use Secure Erase in the BIOS/UEFI setup (if it has one), or install the SSD in another computer.'))}</span></span></div>${last}`;
    if (d.erase.blocked)
        return `<div class="issue issue-${lvl('warning')}">${icon('warning')}<span>${esc(blockedText(d.erase.blocked))}</span></div>${last}`;
    const m = methodOf(d);
    const busy = starting.has(d.key) || d.read_test?.running || Object.values(d.flash_tests ?? {}).some(t => t?.running);
    return `<div class="sf-form">
          <span class="sf-label">${esc(_('Erase method'))}</span>
          <div class="sf-field"><span class="select"><select data-erase-method="${esc(d.key)}" aria-label="${esc(_('Erase method'))}">${d.erase.methods.map(k =>
              `<option value="${esc(k)}" ${k === m ? 'selected' : ''}>${esc(METHODS[k]?.label() ?? k)}</option>`).join('')}</select></span></div></div>
        <p class="muted small">${esc(METHODS[m]?.desc() ?? '')} ${esc(_('A drive password (BIOS, Opal) is not removed.'))}</p>
        ${d.windows ? `<p class="t-warn small">${esc(_('Experimental on Windows: not yet tried on a real SSD. The result is checked after the erase.'))}</p>` : ''}
        <div class="btn-row"><button type="button" class="btn btn-danger btn-pill" data-erase="${esc(d.key)}" ${busy ? 'disabled' : ''}>${esc(starting.has(d.key) ? _('Waiting…') : _('Erase this SSD'))}<span class="btn-dot">${icon('play')}</span></button></div>${last}`;
}

/** Why everything on this drive cannot be deleted, or null. */
export const eraseBlocked = d => (d.erase && !['unsupported', 'windows'].includes(d.erase.blocked) ? d.erase.blocked : d.repair?.wipe_blocked) ?? null;

export const canErase = d => Boolean(d.erase || d.flash_tests?.erase || (d.read_test_supported && d.repair && eraseBlocked(d) !== 'unsupported'));

const protectedNote = why => `<div class="issue issue-unknown">${icon('shield')}<span><b>${esc(blockedText(why))}</b></span></div>`;

/** Every drive that cannot erase itself: the whole surface is overwritten. */
function overwritePanel(d) {
    const why = eraseBlocked(d);
    const busy = d.read_test?.running || Object.values(d.flash_tests ?? {}).some(t => t?.running);
    return sceneCard(eraseScene(d, why), `<header class="chart-head"><h3>${esc(_('Erase the whole drive'))}</h3></header>
        <p class="muted">${esc(_('Overwrites everything on the drive, the last time with zeros. Afterwards it is empty and unpartitioned. This can take hours, and it cannot be undone.'))}</p>
        ${why ? protectedNote(why) : `<div class="btn-row"><button type="button" class="btn btn-danger btn-pill" data-surface="reinit" ${busy ? 'disabled' : ''}>${esc(_('Continue'))}<span class="btn-dot">${icon('next')}</span></button></div>`}`);
}

/** Overwriting wears an SSD, so it is offered only where the drive cannot erase itself. */
export function erasePage(d) {
    const own = d.erase && !['unsupported', 'windows'].includes(d.erase.blocked);
    return `${erasePanel(d)}${own || !d.read_test_supported || !d.repair || eraseBlocked(d) === 'unsupported' ? '' : overwritePanel(d)}`;
}

function erasePanel(d) {
    if (!d.erase)
        return '';
    return sceneCard(eraseScene(d, d.erase.blocked), `<header class="chart-head"><h3>${esc(_('Secure erase'))}</h3></header>
        <p class="muted">${esc(_('The SSD erases its own memory. This is usually much faster than overwriting it and wears it less. All data is lost, and it cannot be undone.'))}</p>
        ${body(d)}`);
}

export function chooseMethod(select) {
    chosen.set(select.dataset.eraseMethod, select.value);
}

/** `render`: draws the tab again. */
export async function startErase(settings, d, render) {
    if (!d?.erase || d.erase.blocked || starting.has(d.key))
        return;
    const method = methodOf(d);
    const line = [`[${Number.isInteger(d.disk_number) ? d.disk_number : deviceId(d)}]`, d.capacity ? fmt.bytes(d.capacity) : null,
        d.drive_letters?.join(' ') || null, displayName(settings, d), d.serial ? `[${d.serial}]` : null].filter(Boolean).join('  ');
    if (!await confirmAsk(`${_('ALL DATA on these drives is deleted for good. This cannot be undone:')}\n\u2066${line}\u2069\n${METHODS[method].label()}`,
        _('Delete everything'), true, {title: _('Erase this SSD?'), word: 'DELETE'}))
        return;
    starting.add(d.key);
    render();
    let err = null;
    try {
        await invoke('start_write_test', {req: {action: 'surface', mode: 'secure_erase', disks: [{key: d.key, size: d.erase.size ?? 0}], options: {method}}});
    } catch (e) {
        err = String(e) === 'not-running' ? _('Collector service is not running') : String(e) === 'cancelled' ? _('Not started: administrator approval was not given.') : String(e);
    }
    starting.delete(d.key);
    toast(err ?? _('Request sent'), err ? 'warn' : 'good');
    render();
}
