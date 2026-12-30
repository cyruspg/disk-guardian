// Writes the translated pages of the website and the manual:
//
//   node desktop/scripts/build-site.mjs
//
//   docs/{fa,ru,zh}/index.html          from docs/index.html (English, edited by hand) and site/home.txt
//   docs/manual/[{fa,ru,zh}/]index.html from site/manual/<language>.txt
//
// site/home.txt and site/words.txt (texts of the scripts) have one block per text: English, Persian, Russian,
// Chinese. An English text must be in docs/index.html exactly as in the block, with its tags. The script stops when
// a block is no longer used, and lists what is left in English.
//
// site/manual/*.txt have the same lines in every language: "=== part", "# id | systems | chapter", "## id | section",
// "@ picture | caption | size", "@@ two | pictures | caption", "> tip", "! warning", "!! danger", "?? question" with
// its answer on the next line, "- " and "1. " lists, "| tables |", ``` commands, **bold**, `code`, [links](#id) and
// [[Name]] for a name in the interface: the English key of ui/lib/locales, written in the language of the page.
import {existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync} from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url)), DOCS = path.resolve(HERE, '../../docs'), URL_ = 'https://cyruspg.github.io/disk-guardian/';
const read = f => readFileSync(f, 'utf8').replaceAll('\r\n', '\n');
const save = (f, text) => {
    mkdirSync(path.dirname(path.join(DOCS, f)), {recursive: true});
    writeFileSync(path.join(DOCS, f), text);
};
const fail = text => {
    console.error(`build-site: ${text}`);
    process.exit(1);
};
const esc = s => s.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;');

/** [code, tag for html[lang], name, locale of og:locale] */
const LANGS = [['en', 'en', 'English', 'en_US'], ['fa', 'fa', 'فارسی', 'fa_IR'], ['ru', 'ru', 'Русский', 'ru_RU'], ['zh', 'zh-CN', '简体中文', 'zh_CN']];
const LOCALES = {en: {}};
for (const [l] of LANGS.slice(1))
    LOCALES[l] = (await import(`../ui/lib/locales/${l}.js`)).default;
/** Not in the locale files: the menu of the tray icon (TRAY_TEXTS in src-tauri/src/app.rs). */
const TRAY = {Quit: {fa: 'خروج', ru: 'Выход', zh: '退出'}};

const folder = l => (l === 'en' ? '' : `${l}/`);
/** The menu of languages; `base`: where the English page is, seen from this one. */
const menu = (lang, base, label) => `<details class="lang-menu"><summary class="icon-btn" aria-label="${label}"><svg aria-hidden="true"><use href="#i-lang"/></svg></summary><ul>${
    LANGS.map(([l, tag, name]) => `<li><a href="${l === lang ? './' : base + folder(l) || './'}" lang="${tag}" hreflang="${tag}"${l === lang ? ' aria-current="true"' : ''}>${name}</a></li>`).join('')}</ul></details>`;
const alternates = dir => [...LANGS.map(([l, tag]) => [tag, l]), ['x-default', 'en']].map(([tag, l]) => `<link rel="alternate" hreflang="${tag}" href="${URL_}${dir}${folder(l)}">`).join('\n');

/** Width and height of a webp picture. */
function size(file) {
    const b = readFileSync(file), kind = b.toString('latin1', 12, 16);
    if (kind === 'VP8X')
        return [b.readUIntLE(24, 3) + 1, b.readUIntLE(27, 3) + 1];
    if (kind === 'VP8L')
        return [(b.readUInt32LE(21) & 0x3fff) + 1, (b.readUInt32LE(21) >> 14 & 0x3fff) + 1];
    return [b.readUInt16LE(26) & 0x3fff, b.readUInt16LE(28) & 0x3fff];
}

// ------------------------------------------------------------------ home page

/** [{en, fa, ru, zh}] */
function table(file) {
    return read(path.join(HERE, 'site', file)).trim().split(/\n\n+/).map(block => {
        const lines = block.split('\n');
        if (lines.length !== LANGS.length)
            fail(`${file}: ${lines.length} lines instead of ${LANGS.length} at "${lines[0]}"`);
        return Object.fromEntries(LANGS.map(([l], i) => [l, lines[i]]));
    });
}
const FA = '۰۱۲۳۴۵۶۷۸۹';
const persian = s => s.replace(/^([^.]*\d)\.(\d[^.]*)$/, '$1/$2').replace(/\d/g, d => FA[d]).replaceAll('%', '٪');
const HOME = table('home.txt').sort((a, b) => b.en.length - a.en.length), WORDS = table('words.txt');
/** Texts that the animations draw over pictures of the app: the app's own words. */
const FROM_APP = ['Reading… {p}%', '{n} unreadable areas', '{t} left', '{h} h {m} min', 'MB/s'];

function home([lang, tag, , locale]) {
    let s = read(path.join(DOCS, 'index.html'));
    const swap = (a, b) => {
        if (!s.includes(a))
            fail(`docs/index.html: not found: ${a}`);
        s = s.replaceAll(a, () => b);
    };
    // the texts, longest first; what is done is set aside, so that no text is translated twice
    const done = [];
    for (const row of HOME) {
        const whole = /^\w[\w-]*="/.test(row.en), text = row.en.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
        const find = new RegExp(whole ? text : `(?<=[>"\uE001]\\s*)${text}(?=\\s*[<"\uE000])`, 'g');
        let n = 0;
        s = s.replace(find, () => { n++; return `\uE000${done.push(row[lang]) - 1}\uE001`; });
        if (!n)
            fail(`site/home.txt: not in docs/index.html: ${row.en}`);
    }
    s = s.replace(/\uE000(\d+)\uE001/g, (_, i) => done[i]);

    swap('<html lang="en"', `<html lang="${tag}"${lang === 'fa' ? ' dir="rtl"' : ''}`);
    swap(`<link rel="canonical" href="${URL_}">`, `<link rel="canonical" href="${URL_}${lang}/">`);
    swap(`<meta property="og:url" content="${URL_}">`, `<meta property="og:url" content="${URL_}${lang}/">\n<meta property="og:locale" content="${locale}">`);
    s = s.replace(/<link rel="preload" href="assets\/fonts\/Vazirmatn-latin-(\w+)[^\n]*\n/g, (m, w) => (lang === 'fa' ? m.replace(`latin-${w}`, w) : '')); // the other fonts are the system's
    s = s.replace(/<details class="lang-menu">.*?<\/details>/s, () => menu(lang, '../', LANGUAGE[lang]));
    // addresses: one folder deeper, and the pages and pictures of this language
    const [head, rest] = [s.slice(0, s.indexOf('<details class="lang-menu">')), s.slice(s.indexOf('</details>'))];
    const own = s.slice(head.length, s.length - rest.length);
    const move = t => t.replace(/ (href|src)="(?!https?:|#|data:)([^"]*)"/g, (_, a, to) => ` ${a}="../${
        to === 'manual/' ? `manual/${lang}/` : to === 'demo/' ? `demo/?lang=${lang}` : to.replace('assets/img/', `assets/img/${lang}/`)}"`);
    s = move(head) + own + move(rest);
    s = s.replace(/src="\.\.\/(assets\/img\/[^"]+)" width="\d+" height="\d+"/g, (_, f) => { const [w, h] = size(path.join(DOCS, f)); return `src="../${f}" width="${w}" height="${h}"`; });
    if (lang === 'fa') {
        const at = s.indexOf('<main');
        s = s.slice(0, at) + s.slice(at).replace(/>(\s*[\d.–]+(?:%| MB)?\s*)</g, (_, n) => `>${persian(n)}<`)
            .replaceAll('<div class="code">', '<div class="code" dir="ltr">').replaceAll('<code>', '<code dir="ltr">').replace('class="mock mock-win"', 'class="mock mock-win" dir="ltr"');
    }
    // the same questions for search engines
    s = s.replace(/(<script type="application\/ld\+json">\n)(.*?)(\n<\/script>)/s, (_, a, json, z) => {
        const data = JSON.parse(json), [app, faq] = data['@graph'];
        app.url += `${lang}/`;
        app.inLanguage = faq.inLanguage = tag;
        const strip = t => t.replace(/<svg.*?<\/svg>/gs, '').replace(/<\/(p|li|div)>/g, ' ').replace(/<[^>]+>/g, '').replace(/\s+/g, ' ').replaceAll('&amp;', '&').trim();
        faq.mainEntity = [...s.matchAll(/<details(?: open)?><summary>(.*?)<\/summary><div class="acc">(.*?)<\/div><\/details>/gs)]
            .map(([, q, answer]) => ({'@type': 'Question', name: strip(q), acceptedAnswer: {'@type': 'Answer', text: strip(answer)}}));
        return a + JSON.stringify(data, null, 1) + z;
    });
    const words = Object.fromEntries([...WORDS.map(r => [r.en, r[lang]]), ...FROM_APP.map(k => [k, LOCALES[lang][k] ?? fail(`${lang}: no "${k}" in the app`)])]);
    swap('</script>\n</head>', `</script>\n<script type="application/json" id="words">${JSON.stringify(words).replaceAll('<', '\\u003c')}</script>\n</head>`);
    swap('<!doctype html>\n', '<!doctype html>\n<!-- Written by desktop/scripts/build-site.mjs: edit docs/index.html or desktop/scripts/site/home.txt instead -->\n');
    save(`${lang}/index.html`, s);

    // what is still in English
    const parts = t => [...t.replace(/<(script|pre|svg|style)\b.*?<\/\1>/gs, '').matchAll(/>([^<>]*[A-Za-z]{2}[^<>]*)<|(?:alt|title|aria-label|content)="([^"]*[A-Za-z]{2}[^"]*)"/g)].map(m => (m[1] ?? m[2]).trim());
    const same = new Set(HOME.flatMap(r => [r[lang]]).join('\n').match(/[^<>\n]+/g).map(x => x.trim())), before = new Set(parts(read(path.join(DOCS, 'index.html'))));
    return [...new Set(parts(s).filter(p => before.has(p) && !same.has(p)))];
}
const LANGUAGE = {en: 'Language', fa: 'زبان', ru: 'Язык', zh: '语言'};
const left = {};
for (const lang of LANGS.slice(1)) {
    for (const p of home(lang))
        (left[p] ??= []).push(lang[0]);
}
console.log('home: left as in English:', Object.keys(left).join(' | '));

// ------------------------------------------------------------------ manual

const ISSUES = 'https://github.com/cyruspg/disk-guardian/issues';
const T = {
    en: {title: 'Disk Guardian manual', h1: 'Manual', lede: 'Everything Disk Guardian can do, with pictures of every page. For version 1.10.',
        desc: 'The complete illustrated manual of Disk Guardian: health score, temperature, SMART, surface tests, benchmark, fake flash drives, secure erase, RAID, alerts and settings.',
        skip: 'Skip to the text', contents: 'Contents', filter: 'Search the manual', none: 'Nothing found', zoom: 'Enlarge the picture', close: 'Close', copy: 'Copy', copied: 'Copied',
        home: 'Home', demo: 'Live demo', dl: 'Download', theme: 'Switch between light and dark', link: 'Link to this section', yes: 'yes', no: 'no',
        foot: 'The drives in the pictures are samples. Product names belong to their owners.', bug: `Something wrong or missing here? <a href="${ISSUES}">Tell us on GitHub</a>.`},
    fa: {title: 'راهنمای کامل Disk Guardian', h1: 'راهنمای کامل', lede: 'هر کاری که Disk Guardian می‌کند، با عکس همه‌ی صفحه‌ها. برای نسخه‌ی ۱.۱۰.',
        desc: 'راهنمای تصویری Disk Guardian: امتیاز سلامت، دما، SMART، تست سطح دیسک، بنچمارک، فلش تقلبی، پاک‌سازی امن، RAID، هشدارها و تنظیمات.',
        skip: 'رفتن به متن', contents: 'فهرست', filter: 'جست‌وجو در راهنما', none: 'چیزی پیدا نشد', zoom: 'بزرگ کردن عکس', close: 'بستن', copy: 'کپی', copied: 'کپی شد',
        home: 'صفحه‌ی اصلی', demo: 'نسخه‌ی نمایشی', dl: 'دانلود', theme: 'پوسته‌ی روشن یا تیره', link: 'پیوند به این بخش', yes: 'دارد', no: 'ندارد',
        foot: 'دیسک‌های این عکس‌ها نمونه‌اند. نام محصولات متعلق به صاحبانشان است.', bug: `چیزی اشتباه است یا جا افتاده؟ <a href="${ISSUES}">در گیت‌هاب بگویید</a>.`},
    ru: {title: 'Руководство Disk Guardian', h1: 'Руководство', lede: 'Всё, что умеет Disk Guardian, с картинками каждой страницы. Для версии 1.10.',
        desc: 'Полное иллюстрированное руководство Disk Guardian: оценка здоровья, температура, SMART, тесты поверхности, бенчмарк, поддельные флешки, безопасное стирание, RAID, оповещения и настройки.',
        skip: 'Перейти к тексту', contents: 'Содержание', filter: 'Поиск по руководству', none: 'Ничего не найдено', zoom: 'Увеличить картинку', close: 'Закрыть', copy: 'Скопировать', copied: 'Скопировано',
        home: 'Главная', demo: 'Демоверсия', dl: 'Скачать', theme: 'Светлая или тёмная тема', link: 'Ссылка на этот раздел', yes: 'есть', no: 'нет',
        foot: 'Диски на картинках вымышлены. Названия продуктов принадлежат их владельцам.', bug: `Что-то неверно или чего-то не хватает? <a href="${ISSUES}">Напишите нам на GitHub</a>.`},
    zh: {title: 'Disk Guardian 使用手册', h1: '使用手册', lede: 'Disk Guardian 的全部功能，每个页面都有图片。适用于 1.10 版本。',
        desc: 'Disk Guardian 完整图文手册：健康评分、温度、SMART、表面测试、基准测试、假 U 盘、安全擦除、RAID、警报和设置。',
        skip: '跳到正文', contents: '目录', filter: '搜索手册', none: '没有找到', zoom: '放大图片', close: '关闭', copy: '复制', copied: '已复制',
        home: '首页', demo: '在线演示', dl: '下载', theme: '切换浅色或深色主题', link: '本节链接', yes: '支持', no: '不支持',
        foot: '图片中的硬盘均为示例。产品名称归其所有者所有。', bug: `这里有错误或遗漏吗？<a href="${ISSUES}">在 GitHub 上告诉我们</a>。`},
};
const SYSTEMS = {en: {win: 'Windows', mac: 'macOS', lin: 'Linux'}, fa: {win: 'ویندوز', mac: 'مک', lin: 'لینوکس'}};
const SYMBOLS = ['mark', 'i-check', 'i-copy', 'i-alert', 'i-sun', 'i-moon', 'i-menu', 'i-lang', 'i-down', 'i-gh'].map(id => read(path.join(DOCS, 'index.html')).match(new RegExp(`<symbol id="${id}".*?</symbol>`, 's'))[0]).join('\n');

function manual([lang, tag]) {
    const t = T[lang], up = lang === 'en' ? '../' : '../../', img = lang === 'en' ? 'img/en/' : `../img/${lang}/`, me = `${URL_}manual/${folder(lang)}`;
    const toc = [], out = [], used = new Set(), ids = new Set();
    let first = true, chapter = false, section = false;
    const ui = key => `<b class="ui">${esc(lang === 'en' ? key : TRAY[key]?.[lang] ?? LOCALES[lang][key] ?? fail(`manual ${lang}: no "${key}" in the app`))}</b>`;
    const inline = s => esc(s).replace(/&lt;(\/?kbd)&gt;/g, '<$1>')
        .replace(/\[\[(.+?)\]\]/g, (_, k) => ui(k.replaceAll('&amp;', '&')))
        .replace(/\[([^\]]+)\]\(([^)]+)\)/g, '<a href="$2">$1</a>')
        .replace(/\*\*(.+?)\*\*/g, '<b>$1</b>')
        .replace(/`(.+?)`/g, '<code dir="ltr">$1</code>');
    const plain = s => esc(inline(s).replace(/<[^>]+>/g, '')).replaceAll('&amp;amp;', '&amp;');
    const cells = s => s.split('|').map(x => x.trim());
    const picture = (name, alt) => {
        used.add(name);
        const file = theme => path.join(DOCS, `manual/img/${lang}/${name}-${theme}.webp`), both = existsSync(file('light'));
        const imgs = (both ? ['dark', 'light'] : ['dark']).map(theme => {
            const [w, h] = size(file(theme));
            return `<img${both ? ` class="only-${theme}"` : ''} src="${img}${name}-${theme}.webp" width="${w}" height="${h}" alt="${alt}"${first ? '' : ' loading="lazy"'} decoding="async">`;
        });
        first = false;
        return `<button class="zoom" type="button" aria-label="${t.zoom}: ${alt}">${imgs.join('')}</button>`;
    };
    const heading = (tagName, id, text) => `<${tagName} id="${id}-t">${text}<a class="self" href="#${id}" aria-label="${t.link}: ${text}">#</a></${tagName}>`;
    const id = x => (ids.has(x) ? fail(`manual ${lang}: two sections "${x}"`) : ids.add(x) && x);
    const close = () => {
        if (section)
            out.push('</section>');
        if (chapter)
            out.push('</section>\n');
        section = chapter = false;
    };
    const lines = read(path.join(HERE, `site/manual/${lang}.txt`)).split('\n');
    for (let i = 0; i < lines.length;) {
        const s = lines[i++];
        let m;
        if (!s.trim())
            continue;
        if (s.startsWith('=== ')) {
            close();
            toc.push({part: s.slice(4)});
        } else if (s.startsWith('# ')) {
            close();
            const [a, systems, title] = cells(s.slice(2));
            const chips = systems.split(' ').filter(Boolean).map(x => `<li>${(SYSTEMS[lang] ?? SYSTEMS.en)[x]}</li>`).join('');
            toc.push({id: id(a), title, inner: []});
            chapter = true;
            out.push(`<section class="ch" id="${a}" aria-labelledby="${a}-t">\n${heading('h2', a, title)}${chips ? `\n<ul class="only-on">${chips}</ul>` : ''}`);
        } else if (s.startsWith('## ')) {
            if (section)
                out.push('</section>');
            const [a, title] = cells(s.slice(3));
            toc.at(-1).inner.push({id: id(a), title});
            section = true;
            out.push(`<section class="sub-ch" id="${a}" aria-labelledby="${a}-t">\n${heading('h3', a, title)}`);
        } else if (s.startsWith('@@ ')) {
            const [a, b, caption] = cells(s.slice(3));
            out.push(`<figure class="duo"><div>${picture(a, plain(caption))}${picture(b, plain(caption))}</div><figcaption>${inline(caption)}</figcaption></figure>`);
        } else if (s.startsWith('@ ')) {
            const [a, caption, cls] = cells(s.slice(2));
            out.push(`<figure${cls ? ` class="${cls}"` : ''}>${picture(a, plain(caption))}<figcaption>${inline(caption)}</figcaption></figure>`);
        } else if (s.startsWith('```')) {
            const code = [];
            while (!lines[i].startsWith('```'))
                code.push(lines[i++]);
            i++;
            out.push(`<div class="code" dir="ltr"><pre tabindex="0"><code>${esc(code.join('\n'))}</code></pre></div>`);
        } else if ((m = s.match(/^(!!|!|>) (.*)/))) {
            const kind = {'!!': 'danger', '!': 'warn', '>': 'tip'}[m[1]];
            out.push(`<p class="note ${kind}"><svg aria-hidden="true"><use href="#${kind === 'tip' ? 'i-check' : 'i-alert'}"/></svg><span>${inline(m[2])}</span></p>`);
        } else if (s.startsWith('?? ')) {
            out.push(`<details class="qa"><summary>${inline(s.slice(3))}</summary><p>${inline(lines[i++])}</p></details>`);
        } else if (s.startsWith('|')) {
            const rows = [];
            for (i--; lines[i]?.startsWith('|'); i++)
                rows.push(cells(lines[i].trim().slice(1, -1)));
            if (rows.some(r => r.length !== rows[0].length))
                fail(`manual ${lang}: uneven table "${lines[i - 1]}"`);
            const ticks = rows.some(r => r.includes('✓'));
            const cell = (c, j) => {
                if (!j)
                    return `<th scope="row">${inline(c)}</th>`;
                if (!ticks)
                    return `<td>${inline(c)}</td>`;
                return c === '✓' ? `<td class="y"><svg role="img" aria-label="${t.yes}"><use href="#i-check"/></svg></td>` : c ? `<td class="y">${inline(c)}</td>` : `<td class="n"><span aria-label="${t.no}" role="img">–</span></td>`;
            };
            out.push(`<div class="tbl${ticks ? ' ticks' : ''}" tabindex="0" role="region" aria-label="${plain(rows[0][0]) || t.title}"><table><thead><tr>${rows[0].map(c => (c ? `<th scope="col">${inline(c)}</th>` : '<td></td>')).join('')}</tr></thead><tbody>\n${
                rows.slice(1).map(r => `<tr>${r.map(cell).join('')}</tr>`).join('\n')}\n</tbody></table></div>`);
        } else if ((m = s.match(/^(- |\d+\. )/))) {
            const rx = m[1] === '- ' ? /^- / : /^\d+\. /, items = [], list = m[1] === '- ' ? 'ul' : 'ol';
            for (i--; rx.test(lines[i] ?? ''); i++)
                items.push(`<li>${inline(lines[i].replace(rx, ''))}</li>`);
            out.push(`<${list}>${items.join('\n')}</${list}>`);
        } else {
            out.push(`<p>${inline(s)}</p>`);
        }
    }
    close();
    const body = out.join('\n');
    for (const [, to] of body.matchAll(/href="#([^"]+)"/g)) {
        if (!ids.has(to) && !to.startsWith('i-'))
            fail(`manual ${lang}: no section "${to}"`);
    }
    let nav = '';
    for (const x of toc) {
        nav += x.part ? `${nav && '</ul>'}<p>${x.part}</p><ul>`
            : `<li><a href="#${x.id}">${x.title}</a>${x.inner.length ? `<ul>${x.inner.map(y => `<li><a href="#${y.id}">${y.title}</a></li>`).join('')}</ul>` : ''}</li>`;
    }
    nav += '</ul>';
    const fonts = {en: ['latin-ExtraBold', 'latin-Regular'], fa: ['Regular', 'ExtraBold']}[lang] ?? [];
    save(`manual/${folder(lang)}index.html`, `<!doctype html>
<!-- Written by desktop/scripts/build-site.mjs: edit desktop/scripts/site/manual/${lang}.txt instead -->
<html lang="${tag}" dir="${lang === 'fa' ? 'rtl' : 'ltr'}" data-theme="dark">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<title>${t.title}</title>
<meta name="description" content="${t.desc}">
<link rel="canonical" href="${me}">
${alternates('manual/')}
<meta name="theme-color" content="#0B0B0D" media="(prefers-color-scheme: dark)">
<meta name="theme-color" content="#ECEDEF" media="(prefers-color-scheme: light)">
<meta property="og:type" content="article">
<meta property="og:site_name" content="Disk Guardian">
<meta property="og:title" content="${t.title}">
<meta property="og:description" content="${t.desc}">
<meta property="og:url" content="${me}">
<meta property="og:image" content="${URL_}og.png">
<link rel="icon" href="${up}favicon.ico" sizes="48x48">
<link rel="icon" href="${up}favicon.svg" type="image/svg+xml">
<link rel="apple-touch-icon" href="${up}apple-touch-icon.png">
${fonts.map(f => `<link rel="preload" href="${up}assets/fonts/Vazirmatn-${f}.woff2" as="font" type="font/woff2" crossorigin>\n`).join('')}<script>
  /* Theme before the first paint: saved choice, else the system's. */
  (function () {
    var t;
    try { t = localStorage.getItem("dg-theme"); } catch (e) {}
    if (t !== "light" && t !== "dark") t = matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark";
    document.documentElement.setAttribute("data-theme", t);
  })();
</script>
<link rel="stylesheet" href="${up}assets/css/site.css">
<link rel="stylesheet" href="${up}assets/css/manual.css">
<script src="${up}assets/js/manual.js" defer></script>
</head>
<body class="man">
<svg width="0" height="0" style="position:absolute" aria-hidden="true">
${SYMBOLS}
</svg>
<a class="skip" href="#text">${t.skip}</a>
<header class="top"><div class="nav">
  <a class="brand" href="${up}${folder(lang)}"><svg aria-hidden="true"><use href="#mark"/></svg><span dir="ltr">Disk Guardian</span></a>
  <nav class="nav-links" aria-label="Disk Guardian"><a href="${up}${folder(lang)}">${t.home}</a><a href="${up}demo/${lang === 'en' ? '' : `?lang=${lang}`}">${t.demo}</a></nav>
  <div class="nav-end">
    ${menu(lang, lang === 'en' ? '' : '../', LANGUAGE[lang])}
    <button class="icon-btn theme-toggle" type="button" aria-label="${t.theme}"><svg aria-hidden="true"><use href="#i-sun"/></svg><svg aria-hidden="true"><use href="#i-moon"/></svg></button>
    <a class="btn btn-primary btn-sm man-dl" href="${up}${folder(lang)}#download"><svg aria-hidden="true"><use href="#i-down"/></svg><span>${t.dl}</span></a>
    <button class="icon-btn man-menu" type="button" aria-controls="contents" aria-expanded="false" aria-label="${t.contents}"><svg aria-hidden="true"><use href="#i-menu"/></svg></button>
  </div>
</div></header>
<div class="man-grid">
<nav class="man-nav" id="contents" aria-label="${t.contents}">
<input type="search" id="find" placeholder="${t.filter}" aria-label="${t.filter}" autocomplete="off">
<p class="man-none" role="status" hidden>${t.none}</p>
${nav}
</nav>
<main id="text">
<header class="man-head"><h1>${t.h1}</h1><p>${t.lede}</p></header>
${body}
<p class="man-bug">${t.bug}</p>
</main>
</div>
<footer class="man-foot"><span dir="ltr">© 2026 Reza Ardi</span><span>${t.foot}</span></footer>
<dialog class="man-zoom" aria-label="${t.zoom}"><button class="btn btn-sm" type="button">${t.close}</button><div tabindex="0"></div></dialog>
<script type="application/json" id="man-words">${JSON.stringify({copy: t.copy, copied: t.copied})}</script>
</body>
</html>
`);
    const unused = new Set(readdirSync(path.join(DOCS, `manual/img/${lang}`)).map(f => f.replace(/-(dark|light)\.webp$/, '')).filter(n => !used.has(n)));
    console.log(`manual ${lang}: ${ids.size} sections, ${used.size} pictures${unused.size ? `, not used: ${[...unused].join(', ')}` : ''}`);
    return [...ids].join(' ');
}
const sections = LANGS.map(manual);
if (new Set(sections).size > 1)
    fail('the manuals have different sections');
