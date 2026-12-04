// Computes the 6 accent colours so every pair passes WCAG 2.2 AA. Run: node accents.js
const hex2rgb = h => [1, 3, 5].map(i => parseInt(h.slice(i, i + 2), 16));
const rgb2hex = c => '#' + c.map(v => Math.round(Math.max(0, Math.min(255, v))).toString(16).padStart(2, '0')).join('').toUpperCase();
const lin = v => { v /= 255; return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); };
const lum = c => 0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2]);
const cr = (a, b) => { const x = lum(hex2rgb(a)), y = lum(hex2rgb(b)); return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05); };
const mix = (a, b, t) => { const A = hex2rgb(a), B = hex2rgb(b); return rgb2hex(A.map((v, i) => v * t + B[i] * (1 - t))); };
function hsl2hex(h, s, l) {
  s /= 100; l /= 100;
  const k = n => (n + h / 30) % 12, a = s * Math.min(l, 1 - l);
  const f = n => l - a * Math.max(-1, Math.min(k(n) - 3, Math.min(9 - k(n), 1)));
  return rgb2hex([f(0) * 255, f(8) * 255, f(4) * 255]);
}

// neutral surfaces of the three directions (light + dark) the accent must hold up on
const { surfaces } = require('./tokens');
const SURF = { light: surfaces('light'), dark: surfaces('dark') };
const INK = '#0B0D10';
const HUES = { blue: [219, 72], teal: [177, 80], violet: [262, 62], coral: [10, 78], amber: [30, 100], rose: [336, 70] };

// Light theme: `fill` = button/selection surface carrying `on` text. `text` = the accent used as text/icon on
// neutral surfaces (equal to fill unless fill is too light for that). Dark theme: fill = text, `on` = ink.
const LIGHT_ON_INK = new Set(['amber', 'coral']); // bright fills that take dark ink instead of white
function pick(name, [h, s]) {
  const lightOn = LIGHT_ON_INK.has(name) ? INK : '#FFFFFF';
  let lightFill = null;
  for (let L = LIGHT_ON_INK.has(name) ? 66 : 56; L >= 18; L--) {
    const c = hsl2hex(h, s, L);
    if (cr(c, lightOn) >= 4.6) { lightFill = c; break; }
  }
  let lightText = null;
  for (let L = 58; L >= 14; L--) {
    const c = hsl2hex(h, s, L);
    const ok = SURF.light.every(b => cr(c, b) >= 4.5) && SURF.light.every(b => cr(c, mix(c, b, 0.12)) >= 4.5);
    if (ok) { lightText = c; break; }
  }
  let dark = null;
  for (let L = 42; L <= 88; L++) {
    const c = hsl2hex(h, Math.min(s, 92), L);
    const ok = cr(c, INK) >= 4.5 && SURF.dark.every(b => cr(c, b) >= 4.5) &&
      SURF.dark.every(b => cr(c, mix(c, b, 0.16)) >= 4.5);
    if (ok) { dark = c; break; }
  }
  return { name, lightFill, lightOn, lightText, dark, darkOn: INK };
}
const ACC = Object.fromEntries(Object.entries(HUES).map(([n, v]) => [n, pick(n, v)]));
module.exports = { ACC, SURF, cr, mix, INK };

if (require.main === module) {
  for (const a of Object.values(ACC)) {
    console.log(a.name.padEnd(7), 'L fill', a.lightFill, 'on', a.lightOn, cr(a.lightFill, a.lightOn).toFixed(2),
      '| L text', a.lightText, 'min', Math.min(...SURF.light.map(b => cr(a.lightText, b))).toFixed(2),
      '| D', a.dark, 'ink', cr(a.dark, INK).toFixed(2),
      'min vs dark surf', Math.min(...SURF.dark.map(b => cr(a.dark, b))).toFixed(2));
  }
}
