// Emits the three standalone direction files and the side-by-side index. Run: node build.js (from this folder).
const fs = require('fs');
const path = require('path');
const L = require('./lib');
const { screens, SCREENS } = require('./screens');
const { tokensCss } = require('./tokcss');
const { DIR } = require('./tokens');
const { T, A, I, sprite, ACCENTS } = L;

const read = f => fs.readFileSync(path.join(__dirname, f), 'utf8');
const OUT = path.join(__dirname, '..');
const META = {
  a: { file: 'a-hearth.html', name: 'A Hearth', vi: 'Hearth: êm, ấm, giống Beeper', en: 'Hearth: calm, warm, Beeper-like', css: 'a.css' },
  b: { file: 'b-control-room.html', name: 'B Control Room', vi: 'Control Room: tối trước, dày thông tin', en: 'Control Room: dark-first, dense', css: 'b.css' },
  c: { file: 'c-porch.html', name: 'C Porch', vi: 'Porch: ấm, lớn, thân thiện', en: 'Porch: warm, big, friendly', css: 'c.css' },
};

const STAGE_CSS = `
:root{--s:1}
.stagebar .sw6 button{background:var(--sw)}
.stagebar .tab,.stagebar .tg{cursor:pointer}
.stagebar .dirs a{padding:4px 10px;border-radius:6px;border:1px solid #3A404A;color:#E9EBEF}
.stagebar .dirs a.cur{background:#E9EBEF;color:#0E1013;font-weight:700;border-color:#E9EBEF}
.stagebar .tabs{flex-wrap:wrap}
.stagewrap{flex-direction:column;align-items:center}
.screen.on{display:block}
.screen .cap{width:calc(1280px*var(--s));max-width:none;padding:0;margin:6px auto 10px}
.screen .canvas{width:calc(1280px*var(--s));height:calc(760px*var(--s));margin:0 auto}
.screen .canvas>.win{transform:scale(var(--s));transform-origin:0 0}
html.embed .stagebar,html.embed .cap{display:none}
html.embed .stagewrap{padding:0}
html.embed .screen .canvas{margin:0}
html.embed body{background:transparent}
`;

function stagebar(id) {
  const dirs = Object.entries(META).map(([k, m]) => `<a class="dir ${k === id ? 'cur' : ''}" data-file="${m.file}" href="${m.file}" ${k === id ? 'aria-current="page"' : ''}>${m.name}</a>`).join('');
  const tabs = SCREENS.map(([k, vi, en]) => `<button class="tab" data-tab="${k}">${T(vi, en)}</button>`).join('');
  const sw = ACCENTS.map(([k, vi, en]) => `<button data-accent-set="${k}" aria-pressed="false" title="${en}" ${A(vi, en)}></button>`).join('');
  return `<header class="stagebar"><div class="grp"><a class="ttl" href="index.html">Peeper redesign</a><span class="grp dirs">${dirs}</span></div>
  <nav class="grp tabs" aria-label="Screens">${tabs}</nav>
  <div class="grp"><button class="tg" data-theme-set="light">${T('Sáng', 'Light')}</button><button class="tg" data-theme-set="dark">${T('Tối', 'Dark')}</button></div>
  <div class="grp"><button class="tg" data-lang-set="vi">VI</button><button class="tg" data-lang-set="en">EN</button></div>
  <div class="grp sw6" role="group" ${A('Màu nhấn', 'Accent colour')}>${sw}</div></header>`;
}

function page(id) {
  const m = META[id], d = DIR[id];
  const css = [tokensCss(id), read('base.css'), read('layout.css'), read('shell.css'), read(m.css), STAGE_CSS].join('\n');
  return `<!doctype html>
<html lang="vi" data-theme="${d.defTheme}" data-accent="${d.defAccent}" data-def-theme="${d.defTheme}" data-def-accent="${d.defAccent}" data-dir-name="${m.name}">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Peeper redesign - ${m.name}</title>
<style>${css}</style></head>
<body>${sprite()}
${stagebar(id)}
<main class="stagewrap">
${screens(id)}
</main>
<script>${read('app.js')}</script>
</body></html>
`;
}

for (const id of Object.keys(META)) fs.writeFileSync(path.join(OUT, META[id].file), page(id));

const card = (id, blurb, pick) => {
  const m = META[id];
  return `<article class="card"><a class="shot" href="${m.file}#screen=grid" aria-label="${m.name}"><iframe src="${m.file}#screen=grid&embed=1" title="${m.name}" tabindex="-1" loading="lazy"></iframe></a>
  <h2>${m.name}</h2><p class="sub">${blurb[0]}</p><ul>${blurb[1].map(x => `<li>${x}</li>`).join('')}</ul>
  <p class="links"><a href="${m.file}#screen=grid">Open</a> <a href="${m.file}#screen=notif&theme=dark">Notifications, dark</a> <a href="${m.file}#screen=mobile">Mobile</a></p></article>`;
};
const indexHtml = `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Peeper redesign - three directions</title>
<style>
*{box-sizing:border-box;margin:0}body{font:15px/1.5 "Segoe UI",system-ui,sans-serif;background:#0E1013;color:#E9EBEF;padding:32px 24px 56px}
h1{font-size:28px;letter-spacing:-.01em}.lead{color:#B9BEC8;max-width:70ch;margin:8px 0 28px}
.cards{display:grid;grid-template-columns:repeat(auto-fit,minmax(340px,1fr));gap:20px;max-width:1500px}
.card{background:#171A1F;border:1px solid #262A31;border-radius:14px;padding:16px;display:flex;flex-direction:column;gap:8px}
.shot{display:block;position:relative;width:100%;aspect-ratio:1280/760;border-radius:10px;overflow:hidden;background:#000;container-type:inline-size}
.shot iframe{position:absolute;left:0;top:0;width:1280px;height:760px;border:0;transform-origin:0 0;transform:scale(calc(100cqw/1280px));pointer-events:none}
.card h2{font-size:20px;margin-top:6px}.sub{color:#D4D8DF;font-weight:600}.card ul{color:#B9BEC8;padding-left:18px;font-size:14px}
.links{display:flex;gap:14px;flex-wrap:wrap;margin-top:auto;padding-top:8px}a{color:#9FC0FF}
.rec{margin-top:28px;max-width:70ch;color:#B9BEC8}
</style></head><body>
<h1>Peeper redesign: three directions</h1>
<p class="lead">Standalone mockups. Every file has light and dark, Vietnamese and English, six accent colours, and 13 screens including mobile. Pick one direction; nothing is implemented yet. Screens are switched with the tab bar at the top of each file.</p>
<div class="cards">
${card('a', ['Calm, Beeper-like neutral with one accent', ['Icon rail plus camera list, warm cream canvas', 'Notifications as a right-side window of picture cards', 'Lowest risk to build in egui']])}
${card('b', ['Dark-first control room', ['Toolbar, device tree, inspector, status bar', 'PTZ and stats always visible for the selected camera', 'Densest; most layout work in egui']])}
${card('c', ['Bold: grid first, no sidebar', ['Floating dock and camera drawer, big radii', 'Notifications as a photo feed in two columns', 'Needs custom dock painting; friendliest for non-technical users']])}
</div>
<p class="rec">Design details, tokens and egui feasibility notes are in README.md next to this file.</p>
</body></html>
`;
fs.writeFileSync(path.join(OUT, 'index.html'), indexHtml);
console.log('written', Object.values(META).map(m => m.file).concat('index.html').join(', '));
