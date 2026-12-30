// Builds the live demo of the website (docs/demo/ui/) from the app's own interface:
//   node desktop/scripts/build-demo.mjs
// The pages are the real ones from desktop/ui; docs/demo/mock.js stands in for the Tauri backend and
// gives them sample drives. Run it after changing the interface, before publishing the site.
//
// The website is served from a subfolder (/disk-guardian/), so the root-relative URLs of the app
// (/icons/…, /fonts/…) become relative ones. The pages sit one level down (ui/app/) so that
// "../icons/" means the same folder for the pages and for ui/css/style.css.
import {cpSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync} from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import './sync-shared.mjs';

const desktop = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const src = path.join(desktop, 'ui');
const out = path.resolve(desktop, '..', 'docs', 'demo', 'ui');

rmSync(out, {recursive: true, force: true});
mkdirSync(path.join(out, 'app'), {recursive: true});
for (const dir of ['css', 'js', 'lib', 'icons'])
    cpSync(path.join(src, dir), path.join(out, dir), {recursive: true});

const edit = (file, fn) => writeFileSync(file, fn(readFileSync(file, 'utf8')));
const icons = t => t.replaceAll('url(/icons/', 'url(../icons/');

edit(path.join(out, 'css', 'style.css'), t => icons(t)
    .replace(/url\("\/fonts\/(Vazirmatn-\w+)\.ttf"\) format\("truetype"\)/g, 'url("../../../assets/fonts/$1.woff2") format("woff2")'));
for (const f of readdirSync(path.join(out, 'js')))
    edit(path.join(out, 'js', f), icons);
for (const page of ['index.html', 'widget.html']) {
    const html = icons(readFileSync(path.join(src, page), 'utf8'))
        .replace('href="css/', 'href="../css/')
        .replace('<script type="module" src="js/', '<script src="../../mock.js"></script>\n  <script type="module" src="../js/')
        .replace('<meta charset="utf-8">', '<meta charset="utf-8">\n  <meta name="robots" content="noindex">');
    writeFileSync(path.join(out, 'app', page), html);
}

const left = ['css', 'js', 'app'].flatMap(d => readdirSync(path.join(out, d)).map(f => path.join(out, d, f)))
    .filter(f => /url\(["']?\/|(?:src|href)="\//.test(readFileSync(f, 'utf8')));
if (left.length) {
    console.error('build-demo: root-relative URLs left in', left.join(', '));
    process.exit(1);
}
console.log('build-demo: docs/demo/ui is up to date');
