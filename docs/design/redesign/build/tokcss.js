// Generates the CSS custom properties for one direction: fixed scale, light + dark neutrals, six accents x two themes.
const { DIR, common } = require('./tokens');
const { ACC } = require('./accents');

const SCALE = {
  a: { ff: '"Segoe UI","Segoe UI Variable",system-ui,"Noto Sans",sans-serif', fs: [11.5, 12.5, 14, 16, 20, 26], r: [6, 10, 16, 12, 14], pop: '0 14px 44px rgba(20,18,14,.26)' },
  b: { ff: '"Segoe UI","Segoe UI Variable",system-ui,"Noto Sans",sans-serif', fs: [10.5, 12, 13, 14.5, 17, 22], r: [3, 5, 8, 3, 8], pop: '0 12px 34px rgba(0,0,0,.62)' },
  c: { ff: '"Segoe UI","Segoe UI Variable",system-ui,"Noto Sans",sans-serif', fs: [12, 13.5, 15, 17, 22, 30], r: [8, 12, 24, 20, 22], pop: '0 22px 54px rgba(36,28,20,.3)' },
};
const neutral = (n, st) => `--bg:${n.bg};--s1:${n.s1};--s2:${n.s2};--s3:${n.s3};--line:${n.line};--ls:${n.lineStrong};--text:${n.text};--text2:${n.text2};--text3:${n.text3};--ok:${st.ok};--warn:${st.warn};--bad:${st.bad};--off:${st.off};`;

function tokensCss(id) {
  const d = DIR[id], s = SCALE[id];
  let css = `:root{--ff:${s.ff};--fm:"Cascadia Mono",Consolas,"Courier New",monospace;` +
    s.fs.map((v, i) => `--fs${i}:${v}px;`).join('') +
    `--r1:${s.r[0]}px;--r2:${s.r[1]}px;--r3:${s.r[2]}px;--rt:${s.r[3]}px;--rw:${s.r[4]}px;--pop:${s.pop};--stagebg:#17191D;--stagetext:#B9BEC8;}\n`;
  css += `html[data-theme=light]{${neutral(d.light, common.light)}color-scheme:light}\n`;
  css += `html[data-theme=dark]{${neutral(d.dark, common.dark)}color-scheme:dark}\n`;
  for (const a of Object.values(ACC)) {
    css += `html[data-theme=light][data-accent=${a.name}]{--acc:${a.lightFill};--acc-on:${a.lightOn};--acc-t:${a.lightText};--acc-soft:color-mix(in srgb,${a.lightText} 12%,transparent);--sw:${a.lightFill}}\n`;
    css += `html[data-theme=dark][data-accent=${a.name}]{--acc:${a.dark};--acc-on:${a.darkOn};--acc-t:${a.dark};--acc-soft:color-mix(in srgb,${a.dark} 16%,transparent);--sw:${a.dark}}\n`;
    css += `html[data-theme=light] [data-accent-set=${a.name}]{--sw:${a.lightFill}}html[data-theme=dark] [data-accent-set=${a.name}]{--sw:${a.dark}}\n`;
  }
  return css;
}
module.exports = { tokensCss, SCALE };
