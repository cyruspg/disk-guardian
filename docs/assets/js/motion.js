/* Animations of the page, with GSAP (assets/js/vendor, https://gsap.com/standard-license).
 * Everything here is an extra: without it, or with "reduce motion" set, the page is complete and still. */
(() => {
'use strict';
const root = document.documentElement, show = () => root.classList.remove('anim');
if (!window.gsap || !window.ScrollTrigger || !window.SplitText || !window.DrawSVGPlugin || !root.classList.contains('anim'))
    return show();
gsap.registerPlugin(ScrollTrigger, SplitText, DrawSVGPlugin);
gsap.defaults({ease: 'expo.out', duration: 1});
ScrollTrigger.config({ignoreMobileResize: true});

const $ = (s, el = document) => el.querySelector(s), $$ = (s, el = document) => [...el.querySelectorAll(s)];
const svg = (tag, attrs) => {
    const e = document.createElementNS('http://www.w3.org/2000/svg', tag);
    for (const [k, v] of Object.entries(attrs))
        e.setAttribute(k, v);
    return e;
};
// opacity, not visibility: what is still to come must stay reachable with the Tab key
const mm = gsap.matchMedia();
const P = window.DGPlatter;
const {t, digits, latin} = window.DGSite;
const LANG = root.lang.slice(0, 2), RTL = root.dir === 'rtl', DIR = RTL ? -1 : 1;

// ------------------------------------------------------------------ opening: the drive spins up

function opening() {
    const h1 = $('h1'), lines = $$('.ln, .hl', h1);
    // read as one sentence, not letter by letter
    h1.setAttribute('aria-label', h1.textContent.replace(/\s+/g, ' ').trim());
    lines.forEach(l => l.setAttribute('aria-hidden', 'true'));
    // Persian letters are joined: there whole words come in
    const split = SplitText.create(lines, {type: LANG === 'fa' ? 'words' : 'words,chars', aria: 'none'}), pieces = LANG === 'fa' ? split.words : split.chars;
    lines.forEach(l => l.classList.add('chars'));

    const tl = gsap.timeline({onComplete: () => lines.forEach(l => l.classList.remove('chars'))});
    if (P) {
        Object.assign(P, {speed: 16, build: 0, arm: 0, glow: 0, busy: true});
        tl.to(P, {build: 1, duration: 1.7, ease: 'power2.out'}, 0)
            .to(P, {speed: 1, duration: 3, ease: 'power3.out'}, 0.1)
            .to(P, {arm: 1, duration: 1.3, ease: 'back.out(1.5)'}, 0.75)
            .to(P, {glow: 1, duration: 1.6, ease: 'power2.inOut'}, 1.15)
            .set(P, {busy: false});
    }
    tl.from('.nav', {yPercent: -170, duration: 1.1}, 0.15)
        .from(pieces, {yPercent: 125, rotation: 7 * DIR, transformOrigin: RTL ? '100% 100%' : '0 100%', duration: 1.15, stagger: LANG === 'fa' ? 0.09 : LANG === 'zh' ? 0.05 : 0.02}, 0.3)
        .fromTo('h1 .hl', {'--mark': '0%'}, {'--mark': '100%', duration: 0.9, ease: 'power3.inOut'}, 1.1)
        .from('.news', {y: 26, opacity: 0}, 0.55)
        .from('.tagline, .hero .lede', {y: 30, opacity: 0, stagger: 0.09}, 0.85)
        .from('.hero .cta .btn', {y: 26, scale: 0.94, opacity: 0, stagger: 0.07}, 1.05)
        .from('.dl-note, .ticks li', {y: 14, opacity: 0, stagger: 0.06}, 1.3)
        .from('.shot', {y: 140, opacity: 0, duration: 1.4}, 0.95)
        .from('.toast', {x: 70 * DIR, scale: 0.86, opacity: 0, ease: 'back.out(1.7)', duration: 0.8}, 1.9)
        .from('.shot-widget', {x: -60 * DIR, scale: 0.86, opacity: 0, ease: 'back.out(1.5)', duration: 0.9}, 2.05);
    show();
}

function hero() {
    // the window lies back and rises as it is scrolled into view
    const tilt = gsap.fromTo('.shot-window', {rotationX: 26, scale: 0.92, transformPerspective: 1500, transformOrigin: '50% 0%'},
        {rotationX: 0, scale: 1, ease: 'none', scrollTrigger: {trigger: '.shot', start: 'top 96%', end: 'top 22%', scrub: 0.8}});
    gsap.fromTo('.shot-widget', {yPercent: 22}, {yPercent: -12, ease: 'none', scrollTrigger: {trigger: '.shot', start: 'top bottom', end: 'bottom top', scrub: 1}});
    gsap.fromTo('.toast', {yPercent: 60}, {yPercent: -50, ease: 'none', scrollTrigger: {trigger: '.shot', start: 'top bottom', end: 'bottom top', scrub: 1.4}});
    // the live demo is used, not looked at
    $('[data-demo]').addEventListener('click', e => {
        if (!e.defaultPrevented)
            return;
        tilt.scrollTrigger.kill();
        tilt.kill();
        gsap.set('.shot-window', {clearProps: 'all'});
    });
    if (!P)
        return;
    const calm = gsap.quickTo(P, 'boost', {duration: 1.1, ease: 'power2.out'});
    ScrollTrigger.create({trigger: '.hero', start: 'top top', end: 'bottom top', onUpdate: s => {
        P.boost = Math.max(P.boost, Math.min(9, Math.abs(s.getVelocity()) / 330));
        calm(0);
    }});
    gsap.to(P, {scale: 1.16, ease: 'none', scrollTrigger: {trigger: '.hero', start: 'top top', end: '+=800', scrub: 0.6}});
    gsap.to('#platter', {yPercent: 16, ease: 'none', scrollTrigger: {trigger: '.hero', start: 'top top', end: '+=800', scrub: true}});
    mm.add('(hover: hover) and (min-width: 860px)', () => {
        const x = gsap.quickTo(P, 'x', {duration: 1.4, ease: 'power3.out'}), y = gsap.quickTo(P, 'y', {duration: 1.4, ease: 'power3.out'});
        const move = e => { x((0.5 - e.clientX / innerWidth) * 34); y((0.5 - e.clientY / innerHeight) * 24); };
        $('.hero').addEventListener('pointermove', move);
        return () => $('.hero').removeEventListener('pointermove', move);
    });
}

// ------------------------------------------------------------------ headings and simple entrances

// clamp: near the end of the page the usual start may be out of reach on a tall screen
const enter = (trigger, start = 'top 82%') => ({trigger, start: `clamp(${start})`, once: true});

function headings() {
    for (const el of $$('.section h2').flatMap(h => (h.querySelector('.ln') ? $$('.ln, .dim', h) : [h]))) {
        SplitText.create(el, {type: 'lines', mask: 'lines', linesClass: 'line', autoSplit: true, aria: 'none',
            onSplit: s => gsap.from(s.lines, {yPercent: 118, duration: 1.15, stagger: 0.1, scrollTrigger: enter(el, 'top 88%')})});
    }
}

function numbers() {
    gsap.from('.stats > div', {y: 44, opacity: 0, stagger: 0.09, scrollTrigger: enter('.stats')});
    for (const [i, box] of $$('.stats b').entries()) {
        const el = box.querySelector('span') ?? box, text = el.textContent;
        const [, head, n, tail] = latin(text).match(/^(.*?)([\d.]+)(\D*)$/) ?? [], places = (n?.split('.')[1] ?? '').length;
        if (!Number(n))
            continue; // no ads from the first moment on
        const v = {n: 0};
        gsap.to(v, {n: Number(n), duration: 1.7, delay: 0.15 + i * 0.09, ease: 'power3.out', scrollTrigger: enter('.stats'),
            onStart: () => el.setAttribute('aria-label', text),
            onUpdate: () => { el.textContent = digits(head) + digits(v.n.toFixed(places)) + tail; },
            onComplete: () => { el.textContent = el.dataset.now ?? text; el.removeAttribute('aria-label'); }});
    }
}

function rows() {
    for (const row of $$('.row')) {
        const side = (row.classList.contains('flip') ? -1 : 1) * DIR, text = $('.row-text', row), art = $('.row-art > *', row);
        gsap.from([...text.children].filter(e => !e.matches('.list')).concat($$('li', text)),
            {y: 38, opacity: 0, stagger: 0.075, scrollTrigger: enter(text, 'top 80%')});
        gsap.from(art, {x: 90 * side, rotationY: -14 * side, transformPerspective: 1400, opacity: 0, duration: 1.4, scrollTrigger: enter(row, 'top 72%'), clearProps: 'transform'});
        if (!row.matches('#history') && $('img', art))
            gsap.from($$('img', art), {scale: 1.1, duration: 1.8, scrollTrigger: enter(row, 'top 72%'), clearProps: 'transform'});
    }
}

function lists() {
    gsap.set('.card', {opacity: 0, y: 64});
    ScrollTrigger.batch('.card', {start: 'clamp(top 88%)', once: true, onEnter: b => gsap.to(b, {opacity: 1, y: 0, stagger: 0.09, clearProps: 'transform'})});
    gsap.from('.langs a', {scale: 0.5, opacity: 0, duration: 0.7, ease: 'back.out(2)', stagger: {each: 0.025, from: 'random'}, scrollTrigger: enter('.langs', 'top 90%'), clearProps: 'all'});

    const t = gsap.timeline({scrollTrigger: enter('.table-wrap')});
    t.from('.table-wrap', {y: 50, opacity: 0}, 0)
        .from('.table-wrap tbody tr', {x: -34 * DIR, opacity: 0, stagger: 0.07, duration: 0.8}, 0.15)
        .from('.table-wrap .yes svg', {scale: 0, rotation: -90, duration: 0.6, ease: 'back.out(2.6)', stagger: 0.045}, 0.45);

    gsap.from('.dl-card', {y: 90, rotationX: -16, transformPerspective: 1200, transformOrigin: '50% 0%', opacity: 0, duration: 1.2, stagger: 0.11, scrollTrigger: enter('.dl'), clearProps: 'transform'});
    gsap.from('.dl-item', {y: 20, opacity: 0, duration: 0.8, stagger: 0.05, delay: 0.3, scrollTrigger: enter('.dl')});
    gsap.from('.verify', {y: 50, opacity: 0, scrollTrigger: enter('.verify', 'top 90%')});
    gsap.from('.guide-head .tabs', {x: 50 * DIR, opacity: 0, scrollTrigger: enter('.guide-head')});
    gsap.from('.panel:not([hidden])', {y: 60, opacity: 0, scrollTrigger: enter('.guide-head', 'top 70%'), clearProps: 'transform'});
    gsap.from('.acc-list details', {y: 26, opacity: 0, duration: 0.8, stagger: 0.05, scrollTrigger: enter('.acc-list')});
}

// ------------------------------------------------------------------ the failing drive, a year in one scroll

function history() {
    const row = $('#history'), frame = $('.frame', row), plot = document.createElement('div');
    plot.className = 'plot';
    plot.setAttribute('aria-hidden', 'true');
    plot.innerHTML = '<i class="plot-curtain"></i><div class="plot-head"><i class="plot-dot"></i><span class="plot-tag"><span></span><b></b></span></div>';
    // the numbers of the picture follow along; the columns are as wide as their titles, so each language has its own places
    const COLUMNS = {en: [32, 126, 242], fa: [1242, 1138, 1029], ru: [32, 151, 300], zh: [32, 124, 217]}[LANG];
    const now = svg('svg', {viewBox: '0 0 1281 797', class: 'readout', 'aria-hidden': 'true'}), figures = [];
    for (const x of COLUMNS) {
        now.append(svg('rect', {x: RTL ? x - 76 : x - 4, y: 240, width: 80, height: 48, class: 'live-card'}));
        figures.push(now.appendChild(svg('text', {x, y: RTL ? 272 : 278, class: 'live-figure'})));
    }
    frame.append(now, plot);
    const [curtain, head, dot, tag] = ['.plot-curtain', '.plot-head', '.plot-dot', '.plot-tag'].map(s => $(s, plot));
    const value = $('b', tag), month = $('span', tag), START = LANG === 'en' ? Date.UTC(2025, 11, 30) : Date.UTC(2026, 0, 1), YEAR = 364 * 864e5;
    const name = new Intl.DateTimeFormat(root.lang, {month: 'short', year: 'numeric', timeZone: 'UTC'});
    // where the score falls in the picture: [part of the year, score after it]
    const STEPS = [[0, 100], [0.368, 89], [0.549, 70], [0.735, 63], [0.839, 55], [0.938, 50], [0.982, 30]];
    const top = s => `${2.7 + (100 - s) * 0.968}%`; // 100 and 0 of the axis inside the plot
    const color = s => (s > 90 ? '#D4F25A' : s > 30 ? '#FFB72B' : '#FF6B78');
    let at = 0;
    gsap.set(dot, {top: top(100)});
    const st = {p: 0}, n = {v: 100};
    const write = () => {
        const v = Math.round(n.v);
        value.textContent = figures[0].textContent = figures[1].textContent = digits(v);
        figures[2].textContent = v === 100 ? digits(0) : `${RTL ? '-' : '−'}${digits(100 - v)}`;
    };
    const draw = () => {
        const p = st.p;
        gsap.set(curtain, {scaleX: 1 - p});
        gsap.set(head, {x: (RTL ? 1 - p : p) * plot.clientWidth});
        // the tag stays inside the frame
        gsap.set(tag, {xPercent: RTL ? -92 + 84 * p : -8 - 84 * p});
        const m = name.format(START + p * YEAR);
        if (month.textContent !== m)
            month.textContent = m;
        const i = STEPS.findLastIndex(([x]) => x <= p + 1e-4);
        if (i === at)
            return;
        const down = i > at, score = STEPS[i][1];
        at = i;
        gsap.to(dot, {top: top(score), duration: 0.35, ease: 'power3.out', overwrite: 'auto'});
        gsap.to(plot, {'--level': color(score), duration: 0.3, ease: 'none'});
        gsap.to(n, {v: score, duration: 0.4, ease: 'power2.out', overwrite: true, onUpdate: write});
        if (down)
            gsap.fromTo(tag, {scale: 1.22}, {scale: 1, duration: 0.6, ease: 'elastic.out(1, .45)', overwrite: 'auto'});
    };
    gsap.set(tag, {x: 0});
    write();
    draw();
    const drawing = trigger => gsap.fromTo(st, {p: 0}, {p: 1, ease: 'none', onUpdate: draw, scrollTrigger: trigger});
    mm.add({pin: '(min-width: 981px) and (min-height: 640px)', flow: '(max-width: 980px), (max-height: 639px)'}, c => {
        drawing(c.conditions.pin
            ? {trigger: row, start: 'center center', end: '+=130%', pin: true, scrub: 0.5, anticipatePin: 1}
            : {trigger: frame, start: 'top 75%', end: 'top 15%', scrub: 0.5});
    });
    addEventListener('resize', draw);
}

// ------------------------------------------------------------------ the surface test runs once

function surface() {
    const art = $$('.row .frame').find(f => $('img[src*="surface"]', f));
    // the grid of blocks in the picture (1330 x 1190): 53 in a row, 545 of them read
    const X = 61, Y = LANG === 'fa' ? 637.7 : 632.5, W = 22.77, H = 22.8, COLS = 53, READ = 545;
    const s = svg('svg', {viewBox: '0 0 1330 1190', class: 'scan', 'aria-hidden': 'true'});
    const defs = svg('defs', {}), pat = svg('pattern', {id: 'scan-cells', x: X, y: Y, width: W, height: H, patternUnits: 'userSpaceOnUse'});
    pat.append(svg('rect', {x: 1, y: 1.5, width: 19.5, height: 19.5, rx: 5, class: 'scan-cell'}));
    defs.append(pat);
    const bg = svg('path', {class: 'scan-bg'}), cells = svg('path', {fill: 'url(#scan-cells)'});
    const head = svg('rect', {class: 'scan-head', width: 21, height: 21, rx: 6});
    // progress, as the app shows it while it reads
    const bar = svg('rect', {y: LANG === 'fa' ? 391 : 390.5, height: LANG === 'fa' ? 16 : 14, class: 'live-track'}), title = svg('text', {x: RTL ? 1264 : 66, y: 367, class: 'live-title'}), info = svg('text', {x: RTL ? 1264 : 66, y: 446, class: 'live-info'});
    const cover = (y, w, h) => svg('rect', {x: RTL ? 1270 - w : 60, y, width: w, height: h, class: 'live-window'});
    s.append(cover(342, 420, 38), cover(422, 1000, 38), bar, title, info);
    const BAD = [250, 498, 500]; // the red blocks
    s.append(defs, bg, cells, head);
    art.classList.add('scan-frame');
    art.append(s);
    const rect = (c, r, n, rows = 1) => (n > 0 && rows > 0 ? `M${X + c * W} ${Y + r * H}h${n * W}v${rows * H}h${-n * W}z` : '');
    const lastRow = Math.floor(READ / COLS), lastCol = READ % COLS;
    const draw = k => {
        const r = Math.floor(k / COLS), c = k % COLS;
        const d = r === lastRow ? rect(c, r, lastCol - c) : rect(c, r, COLS - c) + rect(0, r + 1, COLS, lastRow - r - 1) + rect(0, lastRow, lastCol);
        bg.setAttribute('d', d);
        cells.setAttribute('d', d);
        head.setAttribute('x', X + Math.min(c, COLS - 1) * W);
        head.setAttribute('y', Y + r * H + 0.7);
        const f = k / READ * 0.68, left = Math.round((1 - f) * 222), bad = BAD.filter(b => b < k).length;
        bar.setAttribute('x', RTL ? 1262 - 1197 * 0.68 : 66 + 1197 * f);
        bar.setAttribute('width', 1197 * (0.68 - f) + (RTL ? 3 : 1));
        title.textContent = t('Reading… {p}%', {p: digits((f * 100).toFixed(1))});
        const time = t('{h} h {m} min', {h: digits(Math.floor(left / 60)), m: digits(left % 60)});
        // each part keeps its own direction in a right-to-left line
        info.textContent = [`${digits((f * 2).toFixed(2))} TB / ${digits('2.00')} TB`, `${digits('160.0')} ${t('MB/s')}`, t('{t} left', {t: time}), bad && t('{n} unreadable areas', {n: digits(bad)})]
            .filter(Boolean).map(x => (RTL ? `\u2068${x}\u2069` : x)).join(' · ');
    };
    draw(0);
    const v = {k: 0};
    gsap.to(v, {k: READ, duration: 4.2, delay: 0.5, ease: 'power1.inOut', scrollTrigger: enter(art, 'top 60%'), onUpdate: () => draw(Math.floor(v.k)), onComplete: () => s.remove()});
}

// ------------------------------------------------------------------ score: a healthy drive gets worse, then it is the visitor's turn

function score() {
    const lab = $('#score-lab');
    const set = v => {
        const i = $(`input[name="realloc"][value="${v}"]`, lab);
        i.checked = true;
        i.dispatchEvent(new Event('change', {bubbles: true}));
    };
    set(0);
    const play = gsap.timeline({scrollTrigger: enter(lab, 'top 55%')}).call(set, [4], 1).call(set, [48], 2.2);
    // a person's own click ends the show; ours are not trusted events
    const stop = e => e.isTrusted && play.kill();
    lab.addEventListener('pointerdown', stop);
    lab.addEventListener('keydown', stop);
}

/** One pill that slides to the chosen button. */
function pills() {
    for (const host of $$('.seg > div, .tabs')) {
        const pill = document.createElement('i');
        pill.className = 'pill';
        host.classList.add('pill-host');
        host.prepend(pill);
        const place = instant => {
            const on = $('input:checked', host)?.parentElement ?? $('[aria-selected="true"]', host);
            gsap.to(pill, {x: on.offsetLeft, y: on.offsetTop, width: on.offsetWidth, height: on.offsetHeight, duration: instant === true ? 0 : 0.5, ease: 'power4.out', overwrite: true});
        };
        host.addEventListener('change', place);
        new MutationObserver(place).observe(host, {subtree: true, attributeFilter: ['aria-selected']});
        new ResizeObserver(() => place(true)).observe(host);
        place(true);
    }
    for (const t of $$('.tabs button')) {
        t.addEventListener('click', () => {
            const panel = $(`#${t.getAttribute('aria-controls')}`);
            gsap.set(panel, {opacity: 1, y: 0});
            gsap.fromTo($$('.steps li, .mock', panel), {y: 24, opacity: 0}, {y: 0, opacity: 1, duration: 0.7, stagger: 0.06, overwrite: true, clearProps: 'all'});
        });
    }
}

// ------------------------------------------------------------------ support, questions, end

function closing() {
    gsap.fromTo('.give-card', {clipPath: 'inset(9% 4% 9% 4% round 64px)'}, {clipPath: 'inset(0% 0% 0% 0% round 32px)', ease: 'none', scrollTrigger: {trigger: '.give-card', start: 'top 92%', end: 'clamp(top 38%)', scrub: 0.7}});
    gsap.from('.give-text > p, .give-text li', {y: 26, opacity: 0, stagger: 0.07, scrollTrigger: enter('.give-card', 'top 60%')});
    if ($('.give'))
        gsap.from('.give', {x: 60 * DIR, opacity: 0, stagger: 0.08, scrollTrigger: enter('.give-card', 'top 60%'), clearProps: 'transform'});

    const end = gsap.timeline({scrollTrigger: enter('.final', 'top 62%')});
    const words = SplitText.create('#cta-title', {type: 'words', aria: 'none'});
    end.from('.beat', {scale: 0.4, opacity: 0, transformOrigin: '50% 50%', ease: 'back.out(1.8)'}, 0)
        .from('.beat polyline', {drawSVG: '0%', duration: 1.1, ease: 'power2.inOut'}, 0.25)
        .from('.beat circle', {scale: 0, transformOrigin: '50% 50%', duration: 0.5, ease: 'back.out(3)'}, 1.1)
        .from(words.words, {y: 50, opacity: 0, stagger: 0.07}, 0.35)
        .fromTo('#cta-title .hl', {'--mark': '0%'}, {'--mark': '100%', duration: 0.9, ease: 'power3.inOut'}, 0.9)
        .from('.final .btn', {y: 26, opacity: 0, stagger: 0.08}, 0.8);
    // a resting pulse while it is on screen
    gsap.timeline({repeat: -1, repeatDelay: 1.3, scrollTrigger: {trigger: '.final', start: 'top bottom', end: 'bottom top', toggleActions: 'play pause resume pause'}})
        .to('.beat polyline', {strokeWidth: 25, duration: 0.13, ease: 'power2.out'}, 2)
        .to('.beat polyline', {strokeWidth: 18, duration: 0.2, ease: 'power2.in'})
        .to('.beat polyline', {strokeWidth: 23, duration: 0.12, ease: 'power2.out'})
        .to('.beat polyline', {strokeWidth: 18, duration: 0.45, ease: 'power2.out'});

    for (const d of $$('.acc-list details')) {
        const body = $('.acc', d);
        $('summary', d).addEventListener('click', e => {
            e.preventDefault();
            const open = d.open && !d.dataset.closing;
            gsap.killTweensOf(body);
            if (open) {
                d.dataset.closing = '1';
                gsap.to(body, {height: 0, paddingBottom: 0, autoAlpha: 0, overflow: 'hidden', duration: 0.4, ease: 'power3.inOut', onComplete: () => {
                    d.open = false;
                    delete d.dataset.closing;
                    gsap.set(body, {clearProps: 'all'});
                }});
                return;
            }
            const from = d.dataset.closing ? {} : {height: 0, paddingBottom: 0, autoAlpha: 0};
            delete d.dataset.closing;
            d.open = true;
            gsap.set(body, {overflow: 'hidden', ...from});
            gsap.to(body, {height: 'auto', paddingBottom: 24, autoAlpha: 1, duration: 0.55, ease: 'power3.out', clearProps: 'all'});
        });
    }
}

/** The main buttons lean towards the pointer. */
function magnets() {
    mm.add('(hover: hover) and (pointer: fine)', () => {
        const off = new AbortController();
        for (const b of $$('.btn-primary.btn-xl')) {
            const x = gsap.quickTo(b, 'x', {duration: 0.6, ease: 'power3.out'}), y = gsap.quickTo(b, 'y', {duration: 0.6, ease: 'power3.out'});
            b.addEventListener('pointermove', e => {
                const r = b.getBoundingClientRect();
                x((e.clientX - r.left - r.width / 2) * 0.22);
                y((e.clientY - r.top - r.height / 2) * 0.34);
            }, {signal: off.signal});
            b.addEventListener('pointerleave', () => { x(0); y(0); }, {signal: off.signal});
        }
        return () => off.abort();
    });
}

// ------------------------------------------------------------------ start

/** The pinned row makes the page longer after the browser went to its place, so go there again. */
function place() {
    const KEY = 'dg-scroll', type = performance.getEntriesByType('navigation')[0]?.type;
    let y = null;
    try {
        y = type === 'reload' || type === 'back_forward' ? sessionStorage.getItem(KEY) : null;
        addEventListener('pagehide', () => sessionStorage.setItem(KEY, scrollY));
    } catch {} // storage may be blocked
    const target = location.hash.length > 1 && document.getElementById(location.hash.slice(1));
    if (y !== null)
        scrollTo({top: Number(y), behavior: 'instant'});
    else if (target)
        target.scrollIntoView({behavior: 'instant'});
}

function start() {
    // the browser takes the pinned row and moving parts for a changed page and would jump to make up for it
    root.style.overflowAnchor = 'none';
    opening();
    hero();
    numbers();
    headings();
    // in the order of the page: the pinned row moves everything below it
    rows();
    history();
    surface();
    score();
    pills();
    lists();
    closing();
    magnets();
    ScrollTrigger.sort();
    ScrollTrigger.refresh();
    place();
    // open answers, tabs and the live demo change the height of the page
    let height = document.body.scrollHeight, timer = 0;
    new ResizeObserver(() => {
        clearTimeout(timer);
        timer = setTimeout(() => {
            if (Math.abs(document.body.scrollHeight - height) < 2)
                return;
            ScrollTrigger.refresh();
            height = document.body.scrollHeight;
        }, 250);
    }).observe(document.body);
}

const fonts = Promise.race([document.fonts.ready, new Promise(r => setTimeout(r, 1200))]);
fonts.then(() => {
    try {
        start();
    } catch (e) {
        // never leave a page with hidden parts behind
        gsap.globalTimeline.clear();
        ScrollTrigger.killAll();
        gsap.set('body *', {clearProps: 'opacity,visibility,transform,clipPath'});
        show();
        console.error(e);
    }
});
})();
