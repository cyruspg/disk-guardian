(() => {
'use strict';
const REPO = 'cyruspg/disk-guardian';
const $ = (s, el = document) => el.querySelector(s), $$ = (s, el = document) => [...el.querySelectorAll(s)];
const root = document.documentElement;

// Texts of the scripts in the language of the page: #words, written by desktop/scripts/build-site.mjs.
const WORDS = JSON.parse($('#words')?.textContent ?? '{}');
const t = (text, params = {}) => Object.entries(params).reduce((s, [k, v]) => s.replaceAll(`{${k}}`, v), WORDS[text] ?? text);
const FA = '۰۱۲۳۴۵۶۷۸۹';
/** Persian digits on the Persian page, with the decimal mark of the app ("۴/۲"); a version keeps its dots. */
const digits = s => (root.lang === 'fa' ? String(s).replace(/^([^.]*\d)\.(\d[^.]*)$/, '$1/$2').replace(/\d/g, d => FA[d]).replace(/%/g, '٪') : String(s));
const latin = s => s.replace(/[۰-۹]/g, d => FA.indexOf(d)).replace(/(\d)\/(?=\d)/g, '$1.');
window.DGSite = {t, digits, latin};

// ------------------------------------------------------------------ theme

const demoFrame = () => $('.shot iframe');
function setTheme(theme) {
    root.dataset.theme = theme;
    $('.theme-toggle').setAttribute('aria-label', theme === 'light' ? t('Switch to dark theme') : t('Switch to light theme'));
    demoFrame()?.contentWindow.postMessage({theme}, location.origin);
}
$('.theme-toggle').addEventListener('click', () => {
    const theme = root.dataset.theme === 'light' ? 'dark' : 'light';
    setTheme(theme);
    try {
        localStorage.setItem('dg-theme', theme);
    } catch {}
});
setTheme(root.dataset.theme);

// ------------------------------------------------------------------ navigation

const menu = $('.nav-menu'), links = $('#nav-links');
const closeMenu = () => { menu.setAttribute('aria-expanded', 'false'); links.classList.remove('open'); };
menu.addEventListener('click', () => {
    const open = menu.getAttribute('aria-expanded') !== 'true';
    menu.setAttribute('aria-expanded', String(open));
    links.classList.toggle('open', open);
});
links.addEventListener('click', e => e.target.closest('a') && closeMenu());
const langs = $('.lang-menu');
document.addEventListener('keydown', e => {
    if (e.key !== 'Escape')
        return;
    closeMenu();
    if (langs.open) {
        langs.open = false;
        $('summary', langs).focus();
    }
});
document.addEventListener('click', e => {
    if (!e.target.closest('.nav'))
        closeMenu();
    if (!e.target.closest('.lang-menu'))
        langs.open = false;
});

const spy = new IntersectionObserver(list => {
    for (const e of list) {
        const a = $(`#nav-links a[href="#${e.target.id}"]`);
        if (e.isIntersecting)
            a?.setAttribute('aria-current', 'true');
        else
            a?.removeAttribute('aria-current');
    }
}, {rootMargin: '-45% 0px -54% 0px'});
$$('main section[id]').forEach(s => spy.observe(s));

// ------------------------------------------------------------------ which system

async function system() {
    const ua = navigator.userAgent, d = navigator.userAgentData;
    if (/Android|iPhone|iPad|Mobile/i.test(ua))
        return null;
    let arm = /aarch64|arm64/i.test(ua);
    try {
        arm ||= (await d?.getHighEntropyValues(['architecture']))?.architecture === 'arm';
    } catch {}
    if (/Windows/i.test(ua))
        return {os: 'windows', name: 'Windows', file: arm ? 'Windows-Setup-arm64.exe' : 'Windows-Setup-x64.exe', note: arm ? 'Installer for Windows 10 and 11, ARM64' : 'Installer for Windows 10 and 11, 64-bit'};
    // browsers do not tell which processor a Mac has: the choice stays on the page
    if (/Macintosh|Mac OS X/i.test(ua))
        return {os: 'mac', name: 'macOS', file: null, note: 'macOS 10.15 or later, Apple silicon and Intel'};
    if (/Linux|X11/i.test(ua))
        return {os: 'linux', name: 'Linux', file: null, note: '.deb, .rpm and AppImage, x86-64 and ARM64'};
    return null;
}

const tabs = $$('[role="tab"]');
function pickTab(tab, focus) {
    for (const b of tabs) {
        const on = b === tab;
        b.setAttribute('aria-selected', String(on));
        b.tabIndex = on ? 0 : -1;
        $(`#${b.getAttribute('aria-controls')}`).hidden = !on;
    }
    if (focus)
        tab.focus();
}
tabs.forEach((b, i) => {
    const next = root.dir === 'rtl' ? -1 : 1;
    b.addEventListener('click', () => pickTab(b));
    b.addEventListener('keydown', e => {
        const to = {ArrowRight: i + next, ArrowLeft: i - next, Home: 0, End: tabs.length - 1}[e.key];
        if (to !== undefined) {
            e.preventDefault();
            pickTab(tabs[(to + tabs.length) % tabs.length], true);
        }
    });
});

let mine = null;
system().then(s => {
    mine = s;
    if (!s)
        return;
    $(`.dl-card[data-os="${s.os}"]`)?.classList.add('mine');
    pickTab($(`#tab-${s.os}`));
    for (const a of $$('[data-dl]')) {
        $('span', a).textContent = t('Download for {name}', {name: t(s.name)});
        if (s.file)
            a.href = `https://github.com/${REPO}/releases/latest/download/Disk-Guardian-${s.file}`;
    }
    if (s.os === 'windows' && /arm64/.test(s.file)) {
        $$('.dl-card[data-os="windows"] .dl-main').forEach(a => {
            const other = $$('a', a.parentElement).find(x => /arm64/.test(x.href));
            if (other)
                other.classList.add('hint');
        });
    }
    note();
});

// ------------------------------------------------------------------ the latest release, from GitHub

let version = latin($('[data-version]').textContent);
const mb = n => `${digits((n / 1e6).toFixed(n < 1e7 ? 1 : 0))} MB`;
function note() {
    if (mine)
        $('[data-dl-note]').textContent = `${t('v{version}', {version: digits(version)})} · ${t(mine.note)}`;
}
async function cached(key, url) {
    try {
        const c = JSON.parse(sessionStorage.getItem(key));
        if (c)
            return c;
    } catch {}
    const r = await fetch(url, {headers: {accept: 'application/vnd.github+json'}});
    if (!r.ok)
        throw new Error(r.status);
    const v = await r.json();
    const small = v.assets ? {tag_name: v.tag_name, assets: v.assets.map(a => ({name: a.name, size: a.size}))} : {stars: v.stargazers_count};
    try {
        sessionStorage.setItem(key, JSON.stringify(small));
    } catch {}
    return small;
}
// without an answer the page keeps the values it was written with; the links always lead to the latest files
cached('dg-release', `https://api.github.com/repos/${REPO}/releases/latest`).then(r => {
    version = r.tag_name.replace(/^v/, '');
    $$('[data-version]').forEach(e => { e.textContent = digits(version); });
    const size = new Map(r.assets.map(a => [a.name, a.size]));
    for (const e of $$('[data-size]')) {
        const n = size.get(`Disk-Guardian-${e.dataset.size}`);
        if (n)
            e.textContent = e.dataset.now = mb(n);
    }
    note();
}).catch(() => {});
cached('dg-repo', `https://api.github.com/repos/${REPO}`).then(r => {
    if (r.stars >= 50) {
        for (const e of $$('[data-stars]')) {
            e.textContent = digits(r.stars < 1000 ? r.stars : `${(r.stars / 1000).toFixed(1)}k`);
            e.hidden = false;
        }
    }
}).catch(() => {});

// ------------------------------------------------------------------ live demo in place of the picture

$('[data-demo]').addEventListener('click', e => {
    if (innerWidth < 1000 || e.ctrlKey || e.metaKey || e.shiftKey)
        return; // the demo's own page
    e.preventDefault();
    const shot = $('.shot'), f = document.createElement('iframe');
    f.title = t('Live demo of Disk Guardian with sample drives');
    f.src = `${new URL('ui/app/', e.currentTarget.href)}?lang=${root.lang.slice(0, 2)}&theme=${root.dataset.theme}`;
    f.addEventListener('load', () => shot.classList.add('live'), {once: true});
    $('.shot-window').append(f);
    shot.classList.add('loading');
    f.focus();
});

// ------------------------------------------------------------------ copy buttons

async function copy(btn, text) {
    try {
        await navigator.clipboard.writeText(text);
    } catch {
        return;
    }
    const label = btn.getAttribute('aria-label');
    btn.classList.add('done');
    btn.setAttribute('aria-label', t('Copied'));
    setTimeout(() => { btn.classList.remove('done'); btn.setAttribute('aria-label', label); }, 1600);
}
const useIcon = id => `<svg aria-hidden="true"><use href="#${id}"/></svg>`;
for (const code of $$('.code')) {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'copy';
    b.setAttribute('aria-label', t('Copy command'));
    b.innerHTML = useIcon('i-copy') + useIcon('i-check');
    b.addEventListener('click', () => copy(b, $('pre', code).textContent.trim()));
    code.append(b);
}

// ------------------------------------------------------------------ donations (support.js)

(() => {
    const box = $('#donate'), {links: pages = [], wallets = []} = window.DG_SUPPORT ?? {};
    const local = ['localhost', '127.0.0.1', '[::1]'].includes(location.hostname);
    const items = [...pages.map(x => ({...x, to: x.url})), ...wallets.map(x => ({...x, to: x.address, wallet: true}))].filter(x => x.to || local);
    if (!items.length)
        return;
    for (const x of items) {
        const ok = x.wallet ? Boolean(x.to) : /^https:\/\//.test(x.to);
        const el = document.createElement(ok && !x.wallet ? 'a' : 'div');
        el.className = `give${ok ? '' : ' give-empty'}`;
        const text = document.createElement('span'), name = document.createElement('b'), sub = document.createElement('small');
        name.textContent = x.name;
        sub.textContent = ok ? t(x.note ?? '') : 'Not set yet: add it in assets/js/support.js';
        text.append(name, sub);
        el.append(text);
        if (ok && x.wallet) {
            const addr = document.createElement('code'), b = document.createElement('button');
            addr.textContent = x.to;
            text.append(addr);
            b.type = 'button';
            b.className = 'copy';
            b.setAttribute('aria-label', t('Copy the {name} address', {name: x.name}));
            b.innerHTML = useIcon('i-copy') + useIcon('i-check');
            b.addEventListener('click', () => copy(b, x.to));
            el.append(b);
        } else if (ok) {
            el.href = x.to;
            el.target = '_blank';
            el.rel = 'noopener';
            el.insertAdjacentHTML('beforeend', useIcon('i-arrow'));
        }
        box.append(el);
    }
    box.hidden = false;
})();

// ------------------------------------------------------------------ marker of the headings: where a line wraps, only as wide as the words

function markers() {
    for (const el of document.querySelectorAll('.hl')) {
        el.style.width = '';
        const range = document.createRange();
        range.selectNodeContents(el);
        const r = [...range.getClientRects()].filter(x => x.width > 1);
        if (r.length && el.offsetHeight > 1.6 * parseFloat(getComputedStyle(el).lineHeight))
            el.style.width = `${Math.ceil(Math.max(...r.map(x => x.right)) - Math.min(...r.map(x => x.left))) + 2}px`;
    }
}
markers();
document.fonts?.ready.then(markers);
addEventListener('resize', markers);
})();
