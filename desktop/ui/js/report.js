// Health report of one disk as a PDF or a picture. The pages are drawn on canvases, so every
// script (Persian, Hindi, Chinese, …) looks as it does in the app and nothing has to be installed.
import {_, isRtl, fmt, esc, icon, invoke, toast, lvl} from './common.js';
import {getLanguageTag} from '../lib/i18n.js';
import {finished} from '../lib/normalize.js';
import {lifeTexts, changeTexts} from './history.js';
import {quickText, capacityText} from './flash.js';

/** A4 at 100 dots per inch, drawn at twice that */
const W = 827, H = 1169, M = 48, SCALE = 2, FOOT = 56, IN = W - 2 * M;
const INK = '#16171A', MUTED = '#666973', LINE = '#E3E4E8', SOFT = '#F4F5F7', VOLT = '#D4F25A';
/** level -> [text, background] on paper */
const TONES = {good: ['#3B6B00', '#EAF6C6'], warn: ['#9A5200', '#FFEFD3'], crit: ['#B81D36', '#FDE4E7'], unknown: [MUTED, SOFT]};
const FILLS = {good: '#A5CF1F', warn: '#F5A524', crit: '#F0475F', unknown: '#B9BBC3'};
const tone = level => (level ? lvl(level) : 'unknown') in TONES ? lvl(level) : 'unknown';
const iso = s => `\u2068${s}\u2069`;
const dash = v => v === null || v === undefined || v === '' || v === '—';
const when = ts => new Date(ts * 1000).toLocaleString(getLanguageTag(), {dateStyle: 'medium', timeStyle: 'short'});

// ------------------------------------------------------------------ drawing

/** Text and boxes on a page; x counts from the side where the language starts to read. */
class Pen {
    constructor() {
        this.rtl = isRtl();
        this.family = getComputedStyle(document.body).fontFamily;
        this.page(1, 1);
    }

    page(w, h) {
        this.canvas = Object.assign(document.createElement('canvas'), {width: w * SCALE, height: Math.ceil(h) * SCALE});
        this.g = this.canvas.getContext('2d');
        this.g.scale(SCALE, SCALE);
        this.box(0, 0, w, h, '#fff');
        return this.canvas;
    }

    font(size, weight) {
        this.g.font = `${weight} ${size}px ${this.family}`;
    }

    width(s, size, weight = 400) {
        this.font(size, weight);
        return this.g.measureText(s).width;
    }

    box(x, y, w, h, color, radius = 0) {
        this.g.fillStyle = color;
        this.g.beginPath();
        // roundRect is missing in older WebKitGTK
        const l = this.rtl ? W - x - w : x, r = Math.min(radius, w / 2, h / 2);
        this.g.moveTo(l + r, y);
        this.g.arcTo(l + w, y, l + w, y + h, r);
        this.g.arcTo(l + w, y + h, l, y + h, r);
        this.g.arcTo(l, y + h, l, y, r);
        this.g.arcTo(l, y, l + w, y, r);
        this.g.fill();
    }

    /** One line; `y` is the baseline, `max` the room it has (cut off with "…" beyond that). */
    text(s, x, y, {size = 12, weight = 400, color = INK, align = 'start', max = Infinity} = {}) {
        let t = String(s);
        if (this.width(t, size, weight) > max) {
            const plain = [...t.replace(/[\u2068\u2069]/g, '')];
            while (plain.length && this.width(`${plain.join('')}…`, size, weight) > max)
                plain.pop();
            t = iso(`${plain.join('')}…`);
        }
        this.g.fillStyle = color;
        this.g.direction = this.rtl ? 'rtl' : 'ltr';
        this.g.textAlign = align === 'center' ? 'center' : (align === 'end') === this.rtl ? 'left' : 'right';
        this.g.fillText(t, this.rtl ? W - x : x, y);
    }

    /** Breaks a text into lines; languages without spaces break anywhere. */
    wrap(s, max, size, weight = 400) {
        const lines = [''];
        for (const word of String(s).split(/(?<=\s)/)) {
            if (this.width((lines.at(-1) + word).trimEnd(), size, weight) <= max) {
                lines[lines.length - 1] += word;
            } else if (this.width(word.trimEnd(), size, weight) <= max) {
                lines.push(word);
            } else {
                for (const c of word) {
                    if (this.width(lines.at(-1) + c, size, weight) > max && !/[、。，：；！？」』）,.:;!?)]/.test(c))
                        lines.push('');
                    lines[lines.length - 1] += c;
                }
            }
        }
        return lines.map(l => l.trim()).filter(Boolean);
    }
}

// ------------------------------------------------------------------ parts of the report: {h, draw(y), keep, head}

/** keep = stays on one page with the next part; head = is drawn again when a table goes on on the next page */
const gap = h => ({h, gap: true, draw() {}});

function heading(p, text) {
    return {h: 34, keep: true, draw: y => p.text(text, M, y + 22, {size: 15, weight: 700, max: IN})};
}

function banner(p) {
    return {h: 84, draw(y) {
        p.box(M, y, IN, 72, '#0E0E10', 18);
        p.box(M + 16, y + 16, 40, 40, VOLT, 11);
        const g = p.g, x0 = (p.rtl ? W - M - 56 : M + 16) + 8;
        g.strokeStyle = '#0E0E10';
        g.lineWidth = 3;
        g.lineJoin = g.lineCap = 'round';
        g.beginPath();
        [[0, 20], [6, 20], [10, 11], [15, 29], [18, 20], [24, 20]].forEach(([x, dy], i) => g[i ? 'lineTo' : 'moveTo'](x0 + x, y + 16 + dy));
        g.stroke();
        p.text('Disk Guardian', M + 70, y + 33, {size: 17, weight: 700, color: '#fff'});
        p.text(_('Health report'), M + 70, y + 53, {size: 12.5, color: '#B4B6BE', max: 300});
        p.text(when(Date.now() / 1000), W - M - 18, y + 41, {size: 12.5, color: '#B4B6BE', align: 'end', max: 260});
    }};
}

function title(p, d) {
    const lines = p.wrap(iso(d.model || d.name), IN, 25, 700);
    const sub = [fmt.kindLabel(d), d.capacity ? fmt.bytes(d.capacity) : null].filter(Boolean).map(iso).join('  ·  ');
    return {h: 26 + lines.length * 31, draw(y) {
        lines.forEach((l, i) => p.text(l, M, y + 26 + i * 31, {size: 25, weight: 700}));
        p.text(sub, M, y + 17 + lines.length * 31, {size: 13, color: MUTED, max: IN});
    }};
}

function scoreCard(p, d) {
    const h = d.health ?? {}, score = typeof h.score === 'number' ? Math.max(0, Math.min(100, h.score)) : null;
    const level = tone(h.level), label = fmt.levelLabel(h.level), chipW = p.width(label, 13, 700) + 26;
    const num = score === null ? '—' : fmt.num(score);
    return {h: 100, draw(y) {
        p.box(M, y, IN, 88, SOFT, 18);
        p.text(_('Health score'), M + 20, y + 26, {size: 12, color: MUTED, max: 200});
        p.text(num, M + 20, y + 70, {size: 42, weight: 300});
        const x = M + 34 + p.width(num, 42, 300);
        p.box(x, y + 44, chipW, 26, TONES[level][1], 13);
        p.text(label, x + chipW / 2, y + 61.5, {size: 13, weight: 700, color: TONES[level][0], align: 'center'});
        const bx = M + 300, bw = IN - 320;
        p.box(bx, y + 38, bw, 12, LINE, 6);
        if (score)
            p.box(bx, y + 38, Math.max(12, bw * score / 100), 12, FILLS[level], 6);
        p.text(fmt.num(0), bx, y + 68, {size: 11, color: MUTED});
        p.text(fmt.num(100), bx + bw, y + 68, {size: 11, color: MUTED, align: 'end'});
    }};
}

/** A line with a coloured dot, on as many rows as the text needs. */
function note(p, text, level) {
    const lines = p.wrap(text, IN - 44, 13, 600), [ink, back] = TONES[tone(level)];
    return {h: lines.length * 20 + 20, draw(y) {
        p.box(M, y, IN, lines.length * 20 + 14, back, 12);
        p.box(M + 14, y + 13, 8, 8, ink, 4);
        lines.forEach((l, i) => p.text(l, M + 32, y + 21.5 + i * 20, {size: 13, weight: 600, color: ink}));
    }};
}

const small = (p, text) => {
    const lines = p.wrap(text, IN, 11.5);
    return {h: lines.length * 18 + 4, draw: y => lines.forEach((l, i) => p.text(l, M, y + 14 + i * 18, {size: 11.5, color: MUTED}))};
};

/** The most important figures, three in a row. */
function figures(p, list) {
    const out = [], w = (IN - 24) / 3;
    for (let i = 0; i < list.length; i += 3) {
        out.push({h: 70, draw: y => list.slice(i, i + 3).forEach(([label, value, level], k) => {
            const x = M + k * (w + 12);
            p.box(x, y, w, 60, SOFT, 14);
            p.text(label, x + 14, y + 22, {size: 11.5, color: MUTED, max: w - 28});
            p.text(iso(value), x + 14, y + 45, {size: 16.5, weight: 600, color: level && tone(level) !== 'good' ? TONES[tone(level)][0] : INK, max: w - 28});
        })});
    }
    return out;
}

/** Names and values in two columns; long ones take a row of their own. */
function pairs(p, rows) {
    const half = (IN - 32) / 2, out = [];
    const list = rows.filter(r => !dash(r[1])).map(([k, v, l]) => ({k, v: iso(v), l, wide: p.width(k, 12) + p.width(iso(v), 12, 600) + 16 > half}));
    const cell = (c, x, w, y) => {
        const vw = Math.min(p.width(c.v, 12, 600), w - 12 - Math.min(p.width(c.k, 12), w * 0.3));
        p.text(c.k, x, y + 17, {size: 12, color: MUTED, max: w - vw - 12});
        p.text(c.v, x + w, y + 17, {size: 12, weight: 600, align: 'end', max: vw + 1, color: c.l && tone(c.l) !== 'good' ? TONES[tone(c.l)][0] : INK});
        p.box(x, y + 25, w, 0.75, LINE);
    };
    while (list.length) {
        const a = list.shift(), b = !a.wide && list.length && !list[0].wide ? list.shift() : null;
        out.push({h: 27, draw(y) {
            cell(a, M, a.wide ? IN : half, y);
            if (b)
                cell(b, M + half + 32, half, y);
        }});
    }
    return out;
}

/** cols: [name, align], as wide as their texts, the rest of the room goes to column `grow`; a cell is a text or [text, level] */
function table(p, cols, grow, rows) {
    const bare = c => iso((Array.isArray(c) ? c[0] : c) ?? '—');
    const wide = cols.map((c, i) => Math.max(p.width(iso(c[0]), 11, 600), ...rows.map(r => p.width(bare(r[i]), 11.5, 700))) + 16);
    const over = wide.reduce((a, b) => a + b, 0) - IN, at = [];
    if (over > 0)
        wide[wide.indexOf(Math.max(...wide))] -= over;
    else
        wide[grow] -= over;
    wide.reduce((x, w) => (at.push(x), x + w), M);
    const line = (cells, y, opts) => cells.forEach((c, i) => {
        const [text, level] = Array.isArray(c) ? c : [c], end = cols[i][1] === 'end', w = wide[i] - (end ? 0 : 12);
        p.text(iso(text ?? '—'), at[i] + (end ? w : 0), y, {max: w, align: end ? 'end' : 'start', ...opts,
            ...(level && tone(level) !== 'good' ? {color: TONES[tone(level)][0], weight: 700} : {})});
    });
    const head = {h: 26, keep: true, draw(y) {
        line(cols.map(c => c[0]), y + 16, {size: 11, weight: 600, color: MUTED});
        p.box(M, y + 24, IN, 1, '#C9CBD2');
    }};
    return [head, ...rows.map(r => ({h: 24, head, draw(y) {
        line(r, y + 16, {size: 11.5});
        p.box(M, y + 23, IN, 0.75, LINE);
    }}))];
}

// ------------------------------------------------------------------ what is in it

function parts(p, d, ctx, serial) {
    const {unit, render, groups, attrStatus, readTest} = ctx;
    const h = d.health ?? {}, issues = h.issues ?? [], t = d.temperature ?? {}, life = lifeTexts(d, render);
    const own = issues.filter(i => i.scope !== 'other'), other = issues.filter(i => i.scope === 'other');
    const temp = v => (Number.isFinite(v) ? fmt.temp(v, unit) : null);
    const [smart, , smartLevel] = fmt.smartStatus(d);
    const out = [banner(p), gap(14), title(p, d), gap(14), scoreCard(p, d)];
    if (own.length)
        out.push(...own.map(i => note(p, fmt.issueText(i, unit), i.severity)));
    else if (typeof h.score === 'number')
        out.push(note(p, other.length ? _('The disk itself reports no problems') : _('No problems found'), 'good'));
    if (other.length)
        out.push(gap(8), heading(p, _('Other problems')), ...other.map(i => note(p, fmt.issueText(i, unit), i.severity)));
    const figs = [
        [_('SMART status'), smart, smartLevel],
        [_('Life remaining'), typeof d.life_remaining === 'number' ? fmt.percent(d.life_remaining) : null],
        [_('Estimated time left'), life?.time],
        [_('Can still be written'), life?.bytes],
        [_('Power-on hours'), typeof d.power_on_hours === 'number' ? fmt.hours(d.power_on_hours) : null],
        [_('Power cycles'), typeof d.power_cycles === 'number' ? fmt.num(d.power_cycles) : null],
        [_('Data written'), d.data_written ? fmt.bytes(d.data_written, d.data_approx) : null],
        [_('Data read'), d.data_read ? fmt.bytes(d.data_read, d.data_approx) : null],
        [_('Temperature'), temp(t.current)],
        [`${_('Temperature')} · ${_('Lifetime max')}`, temp(t.lifetime_max)],
    ].filter(f => !dash(f[1]));
    if (figs.length)
        out.push(gap(8), ...figures(p, figs));
    if (life?.time)
        out.push(small(p, life.note));
    const facts = [
        [_('Firmware'), d.firmware], [_('Serial'), serial ? d.serial : null], [_('Interface'), d.link_speed ?? d.protocol],
        [_('Form factor'), d.form_factor], [_('Last SMART reading'), d.smart_updated ? when(d.smart_updated) : null],
    ].filter(r => !dash(r[1]));
    if (facts.length)
        out.push(gap(10), heading(p, _('Information')), ...pairs(p, facts));
    const changes = changeTexts(d);
    if (changes.length)
        out.push(gap(12), heading(p, _('What changed')), ...pairs(p, changes));
    const tests = [];
    const cap = finished(d.flash_tests?.capacity), quick = finished(d.flash_tests?.quick);
    if (d.read_test && !d.read_test.running)
        tests.push([_('Read test'), readTest[0], readTest[2]]);
    if (cap)
        tests.push([_('Capacity test'), ...capacityText(cap)]);
    if (quick)
        tests.push([_('Quick check'), ...quickText(quick)]);
    if (tests.length)
        out.push(gap(12), heading(p, _('Tests')), ...pairs(p, tests));
    if (d.self_tests?.length)
        out.push(gap(12), heading(p, _('Test history')), ...table(p, [[_('Type')], [_('Result')], [_('At hour'), 'end']], 1,
            d.self_tests.slice(0, 5).map(x => [x.type, [x.status, x.passed === false ? 'critical' : null], fmt.num(x.hours)])));
    if (d.attributes?.length)
        out.push(gap(12), heading(p, 'SMART'), ...table(p,
            [[_('ID')], [_('Attribute')], [_('Value'), 'end'], [_('Worst'), 'end'], [_('Threshold'), 'end'], [_('Raw'), 'end'], [_('Status'), 'end']], 1,
            d.attributes.map(a => [fmt.num(a.id), (a.name ?? '—').replace(/_/g, ' '), fmt.num(a.value), fmt.num(a.worst), fmt.num(a.thresh), a.raw ?? '—', attrStatus(a)])));
    for (const [name, rows] of groups)
        out.push(gap(12), heading(p, name), ...pairs(p, rows));
    return out;
}

// ------------------------------------------------------------------ pages

/** Draws the report; paged = A4 pages, otherwise one page as long as it takes. Returns the canvases. */
export async function drawReport(d, ctx, {serial = false, paged = true} = {}) {
    const family = getComputedStyle(document.body).fontFamily;
    // a canvas does not wait for a font that is still loading
    await Promise.all([300, 400, 600, 700].map(w => document.fonts.load(`${w} 16px ${family}`, 'سلامت ۱ A').catch(() => {})));
    const p = new Pen(), list = parts(p, d, ctx, serial), sheets = [[]];
    const bottom = H - FOOT;
    let y = M;
    const put = b => {
        sheets.at(-1).push([b, y]);
        y += b.h;
    };
    list.forEach((b, i) => {
        // a heading needs the parts that follow it
        let need = b.h;
        for (let k = i; list[k].keep && list[k + 1]; k++)
            need += list[k + 1].h;
        if (paged && y + need > bottom && !b.gap) {
            sheets.push([]);
            y = M;
            if (b.head)
                put(b.head);
        }
        if (!(b.gap && y === M))
            put(b);
    });
    const height = paged ? H : y + FOOT;
    return sheets.map((sheet, i) => {
        const canvas = p.page(W, height);
        sheet.forEach(([b, at]) => b.draw(at));
        const count = paged && sheets.length > 1 ? iso(`${fmt.num(i + 1)} / ${fmt.num(sheets.length)}`) : '';
        p.box(M, height - 44, IN, 0.75, LINE);
        p.text(_('The figures are the ones the drive itself reports.'), M, height - 24, {size: 10.5, color: MUTED, max: IN - 190});
        p.text([iso(`Disk Guardian ${ctx.version}`.trim()), count].filter(Boolean).join('  ·  '), W - M, height - 24, {size: 10.5, color: MUTED, align: 'end', max: 180});
        return canvas;
    });
}

const blobOf = async (canvas, type, quality) => new Uint8Array(await (await new Promise(ok => canvas.toBlob(ok, type, quality))).arrayBuffer());

/** A PDF whose pages are JPEG pictures: [{bytes, w, h}], A4. */
export function pdfOf(images, name) {
    const chunks = [], at = [], text = new TextEncoder();
    let size = 0;
    const add = x => {
        const b = typeof x === 'string' ? text.encode(x) : x;
        chunks.push(b);
        size += b.length;
    };
    const object = (n, dict, stream) => {
        at[n] = size;
        add(`${n} 0 obj\n${dict}\n`);
        if (stream) {
            add('stream\n');
            add(stream);
            add('\nendstream\n');
        }
        add('endobj\n');
    };
    const utf16 = [...`\uFEFF${name}`].flatMap(c => c.split('')).map(c => c.charCodeAt(0).toString(16).padStart(4, '0')).join('');
    const [pw, ph] = [595.28, 841.89];
    add('%PDF-1.4\n');
    add(new Uint8Array([0x25, 0xE2, 0xE3, 0xCF, 0xD3, 0x0A]));
    object(1, '<< /Type /Catalog /Pages 2 0 R >>');
    object(2, `<< /Type /Pages /Count ${images.length} /Kids [${images.map((_x, i) => `${4 + i * 3} 0 R`).join(' ')}] >>`);
    object(3, `<< /Title <${utf16}> /Producer (Disk Guardian) >>`);
    images.forEach((im, i) => {
        const n = 4 + i * 3, draw = `q ${pw} 0 0 ${ph} 0 0 cm /P Do Q`;
        object(n, `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 ${pw} ${ph}] /Contents ${n + 1} 0 R /Resources << /XObject << /P ${n + 2} 0 R >> >> >>`);
        object(n + 1, `<< /Length ${draw.length} >>`, draw);
        object(n + 2, `<< /Type /XObject /Subtype /Image /Width ${im.w} /Height ${im.h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length ${im.bytes.length} >>`, im.bytes);
    });
    const start = size;
    add(`xref\n0 ${at.length}\n0000000000 65535 f \n${at.slice(1).map(o => `${String(o).padStart(10, '0')} 00000 n \n`).join('')}`);
    add(`trailer\n<< /Size ${at.length} /Root 1 0 R /Info 3 0 R >>\nstartxref\n${start}\n%%EOF\n`);
    const out = new Uint8Array(size);
    let pos = 0;
    for (const c of chunks) {
        out.set(c, pos);
        pos += c.length;
    }
    return out;
}

async function save(d, ctx, kind, serial) {
    const day = new Date().toLocaleDateString('sv');
    const name = `Disk Guardian health ${d.model || d.name || ''} ${day}`.replace(/\s+/g, ' ');
    const pages = await drawReport(d, ctx, {serial, paged: kind === 'pdf'});
    let data;
    if (kind === 'pdf') {
        const images = [];
        for (const c of pages)
            images.push({bytes: await blobOf(c, 'image/jpeg', 0.92), w: c.width, h: c.height});
        data = pdfOf(images, `${_('Health report')} – ${d.model || d.name || ''}`);
    } else {
        data = await blobOf(pages[0], 'image/png');
    }
    return invoke('save_file', {name, data: Array.from(data)});
}

// ------------------------------------------------------------------ dialog

/** Shows the report with the choice of the serial number, and saves it. ctx: see `parts`. */
export function openReport(d, ctx) {
    const dlg = document.getElementById('report-dlg');
    // for others to see: the serial number only when it is asked for
    let serial = false, turn = 0;
    dlg.innerHTML = `<div class="rep">
        <header class="set-head"><h3>${esc(_('Health report'))}</h3><button class="icon-btn" data-rep-close title="${esc(_('Close'))}" aria-label="${esc(_('Close'))}">${icon('close')}</button></header>
        <div class="rep-paper" tabindex="0" role="img" aria-label="${esc(_('Health report'))}"></div>
        <footer class="rep-foot">
          ${d.serial ? `<label class="rep-serial"><span class="switch"><input type="checkbox"><i></i></span><span>${esc(_('Show the serial number'))}</span></label>` : ''}
          <div class="rep-actions"><button class="btn btn-pill" data-rep="png">${icon('download')}${esc(_('Save as picture'))}</button>
          <button class="btn btn-pill btn-primary" data-rep="pdf">${icon('download')}${esc(_('Save as PDF'))}</button></div>
        </footer></div>`;
    const paint = async () => {
        const mine = ++turn, pages = await drawReport(d, ctx, {serial, paged: false});
        if (mine === turn)
            dlg.querySelector('.rep-paper')?.replaceChildren(...pages);
    };
    dlg.onchange = e => {
        serial = e.target.checked;
        paint();
    };
    dlg.onclick = async e => {
        if (e.target === dlg || e.target.closest('[data-rep-close]'))
            return dlg.close();
        const b = e.target.closest('[data-rep]');
        if (!b)
            return;
        const all = dlg.querySelectorAll('[data-rep]');
        all.forEach(x => { x.disabled = true; });
        try {
            const path = await save(d, ctx, b.dataset.rep, serial);
            dlg.close();
            toast(_('Saved: {path}', {path: iso(String(path).replace(/-/g, '\u2011').replace(/[\\/]/g, '$&\u200b'))}), 'good');
        } catch (err) {
            // a toast would be behind the dialog
            dlg.close();
            toast(String(err), 'warn');
        }
    };
    dlg.onclose = () => dlg.replaceChildren();
    paint();
    dlg.showModal();
}
