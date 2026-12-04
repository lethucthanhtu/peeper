// Headless screenshots with the Playwright-installed Chromium. Usage: node shots.js <outdir> <dir:a|b|c> <screens,comma> [theme] [accent] [lang] [width] [height]
const { execFileSync } = require('child_process');
const path = require('path');
const os = require('os');
const fs = require('fs');
const [outdir, dir, screens, theme = '', accent = '', lang = 'vi', w = '1360', h = '1010'] = process.argv.slice(2);
const root = path.resolve(__dirname, '..');
const files = { a: 'a-hearth.html', b: 'b-control-room.html', c: 'c-porch.html' };
const base = path.join(os.homedir(), 'AppData/Local/ms-playwright');
const chromeDir = fs.readdirSync(base).filter(x => /^chromium-\d+$/.test(x)).sort().pop();
const chrome = path.join(base, chromeDir, 'chrome-win64', 'chrome.exe');
fs.mkdirSync(path.resolve(outdir), { recursive: true });
for (const s of screens.split(',')) {
  const hash = `screen=${s}${theme ? '&theme=' + theme : ''}${accent ? '&accent=' + accent : ''}&lang=${lang}`;
  const name = `${dir}-${s}${theme ? '-' + theme : ''}${accent ? '-' + accent : ''}${lang !== 'vi' ? '-' + lang : ''}.png`;
  const out = path.resolve(outdir, name);
  const url = 'file:///' + path.join(root, files[dir]).replace(/\\/g, '/') + '#' + hash;
  try {
    execFileSync(chrome, ['--headless=new', '--disable-gpu', '--hide-scrollbars', '--force-device-scale-factor=1', `--window-size=${w},${h}`, '--virtual-time-budget=1500', `--screenshot=${out}`, url], { stdio: 'ignore', timeout: 60000 });
  } catch (e) { /* chrome exits non-zero on noisy shutdown */ }
  console.log(fs.existsSync(out) ? 'ok ' + name : 'MISSING ' + name);
}
