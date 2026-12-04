// Asserts WCAG 2.2 AA for every text/icon pair the mockups use. Run: node contrast-check.js  (exit 1 on failure)
const { ACC, cr, mix, INK } = require('./accents');
const { DIR, common } = require('./tokens');
let fail = 0, n = 0;
const rows = [];
function chk(label, fg, bg, min) {
  const r = cr(fg, bg); n++;
  if (r < min) { fail++; console.log('FAIL', label, fg, bg, r.toFixed(2), '<', min); }
  return r;
}
for (const d of Object.values(DIR)) {
  for (const th of ['light', 'dark']) {
    const t = d[th], st = common[th];
    for (const s of ['bg', 's1', 's2', 's3']) {
      chk(`${d.id}/${th} text on ${s}`, t.text, t[s], 7);
      chk(`${d.id}/${th} text2 on ${s}`, t.text2, t[s], 4.5);
      chk(`${d.id}/${th} text3 on ${s}`, t.text3, t[s], 4.5);
      chk(`${d.id}/${th} lineStrong (UI boundary) on ${s}`, t.lineStrong, t[s], 3);
      for (const k of ['ok', 'warn', 'bad', 'off']) chk(`${d.id}/${th} ${k} text on ${s}`, st[k], t[s], 4.5);
      for (const a of Object.values(ACC)) {
        const text = th === 'light' ? a.lightText : a.dark;
        chk(`${d.id}/${th}/${a.name} accent text on ${s}`, text, t[s], 4.5);
        chk(`${d.id}/${th}/${a.name} accent text on soft tint over ${s}`, text, mix(text, t[s], th === 'light' ? 0.12 : 0.16), 4.5);
      }
    }
  }
}
for (const a of Object.values(ACC)) {
  const lr = chk(`${a.name} light fill/on`, a.lightFill, a.lightOn, 4.5);
  const dr = chk(`${a.name} dark fill/on`, a.dark, a.darkOn, 4.5);
  rows.push(`| ${a.name} | ${a.lightFill} | ${a.lightOn} | ${lr.toFixed(2)} | ${a.lightText} | ${a.dark} | ${a.darkOn} | ${dr.toFixed(2)} |`);
}
console.log(`${n} pairs checked, ${fail} failed`);
if (process.argv.includes('--table')) console.log(['| accent | light fill | on | ratio | light text | dark fill+text | on | ratio |', '|---|---|---|---|---|---|---|---|', ...rows].join('\n'));
process.exit(fail ? 1 : 0);
