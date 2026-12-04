// Shared helpers for the three Peeper redesign mockups: i18n spans, icons, placeholder scenes, small components.
// Everything here emits plain HTML strings. No real camera imagery: scenes are flat vector placeholders.

const escText = s => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;');
const escAttr = s => escText(s).replace(/"/g, '&quot;');
/** Bilingual text: Vietnamese is the default and the source of truth, English is swapped in by the language toggle. */
const T = (vi, en) => `<span class="t" data-vi="${escAttr(vi)}" data-en="${escAttr(en ?? vi)}">${escText(vi)}</span>`;
const A = (vi, en) => `data-vi-label="${escAttr(vi)}" data-en-label="${escAttr(en ?? vi)}" aria-label="${escAttr(vi)}"`;

// ---- icons: 24px grid, 1.75 stroke, round caps. One family, drawn once, referenced by <use>.
const ICONS = {
  plus: 'M12 5v14M5 12h14',
  close: 'M6 6l12 12M18 6L6 18',
  check: 'M5 12.5l4.5 4.5L19 7.5',
  'chev-r': 'M9 6l6 6-6 6', 'chev-l': 'M15 6l-6 6 6 6', 'chev-d': 'M6 9l6 6 6-6', 'chev-u': 'M6 15l6-6 6 6',
  sliders: 'M4 7h9M17 7h3M4 17h3M11 17h9M15 5v4M9 15v4',
  bell: 'M6 16v-5a6 6 0 1112 0v5l1.5 2h-15zM10 20.5a2 2 0 004 0',
  grid: 'M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z',
  search: 'M11 4a7 7 0 100 14 7 7 0 000-14zM20 20l-4-4',
  play: 'M8 5.5l10 6.5-10 6.5z', pause: 'M8 5v14M16 5v14',
  rec: 'M12 7a5 5 0 100 10 5 5 0 000-10z',
  snap: 'M4 8h3l2-3h6l2 3h3v11H4zM12 10.5a3.5 3.5 0 100 7 3.5 3.5 0 000-7z',
  video: 'M3 7.5h12v9H3zM15 11l6-3v8l-6-3',
  mic: 'M12 3a3 3 0 00-3 3v5a3 3 0 006 0V6a3 3 0 00-3-3zM5.5 11a6.5 6.5 0 0013 0M12 17.5V21',
  volume: 'M4 10v4h4l5 4V6l-5 4zM16.5 9a4 4 0 010 6',
  expand: 'M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5', shrink: 'M9 4v5H4M15 4v5h5M9 20v-5H4M15 20v-5h5',
  'a-up': 'M12 19V6M6.5 11.5L12 6l5.5 5.5', 'a-down': 'M12 5v13M6.5 12.5L12 18l5.5-5.5',
  'a-left': 'M19 12H6M11.5 6.5L6 12l5.5 5.5', 'a-right': 'M5 12h13M12.5 6.5L18 12l-5.5 5.5',
  home: 'M4 11l8-7 8 7v9H4zM10 20v-5h4v5',
  clock: 'M12 4a8 8 0 100 16 8 8 0 000-16zM12 8v4.2l3 1.8',
  calendar: 'M5 5h14a1 1 0 011 1v13a1 1 0 01-1 1H5a1 1 0 01-1-1V6a1 1 0 011-1zM4 10h16M8 3v4M16 3v4',
  trash: 'M5 7h14M10 7V4.5h4V7M7 7l1 13h8l1-13',
  download: 'M12 4v11M7 11l5 5 5-5M5 20h14',
  alert: 'M12 4l9 16H3zM12 10v4.5M12 17.3v.4',
  wifi: 'M3 9.5a14 14 0 0118 0M6 13a9 9 0 0112 0M9 16.5a4.5 4.5 0 016 0M12 19.5v.2',
  battery: 'M4 8h13a1 1 0 011 1v6a1 1 0 01-1 1H4a1 1 0 01-1-1V9a1 1 0 011-1zM21 11v2',
  moon: 'M20 14.5A8 8 0 019.5 4 8 8 0 1020 14.5z',
  sun: 'M12 8a4 4 0 100 8 4 4 0 000-8zM12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4',
  user: 'M12 4.5a3.5 3.5 0 100 7 3.5 3.5 0 000-7zM5 20a7 7 0 0114 0',
  shield: 'M12 3l7.5 3v5.5c0 4.5-3 7.8-7.5 9.5-4.5-1.7-7.5-5-7.5-9.5V6z',
  eye: 'M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12zM12 9.5a2.5 2.5 0 100 5 2.5 2.5 0 000-5z',
  motion: 'M3 12h4l3-7 4 14 3-7h4',
  folder: 'M3.5 6.5h6l2 2h9v10.5h-17z',
  disk: 'M3.5 14h17v5.5h-17zM3.5 14l3-8.5h11l3 8.5M7 16.8h.1',
  gamepad: 'M8 8h8a4.5 4.5 0 014.4 3.6l.8 4.2a2.4 2.4 0 01-4.1 2L15 15.8H9L6.9 17.8a2.4 2.4 0 01-4.1-2l.8-4.2A4.5 4.5 0 018 8zM8 11v3M6.5 12.5h3M16 11.6h.1M18 13.4h.1',
  cpu: 'M7.5 7.5h9v9h-9zM10 4v3.5M14 4v3.5M10 16.5V20M14 16.5V20M4 10h3.5M4 14h3.5M16.5 10H20M16.5 14H20',
  info: 'M12 4a8 8 0 100 16 8 8 0 000-16zM12 11v5.2M12 7.8v.2',
  refresh: 'M19.5 12A7.5 7.5 0 006.2 7.2L4.5 9M4.5 4.5V9H9M4.5 12a7.5 7.5 0 0013.3 4.8L19.5 15M19.5 19.5V15H15',
  more: 'M6 12h.1M12 12h.1M18 12h.1',
  lock: 'M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 017 0v3',
  'zoom-in': 'M11 4a7 7 0 100 14 7 7 0 000-14zM20 20l-4-4M8.5 11h5M11 8.5v5',
  'zoom-out': 'M11 4a7 7 0 100 14 7 7 0 000-14zM20 20l-4-4M8.5 11h5',
  edit: 'M4 20l1-4.5L16 4.5l3.5 3.5L8.5 19zM14 6.5l3.5 3.5',
  power: 'M12 3.5v8M7 6.6a7.5 7.5 0 1010 0',
  bolt: 'M13 3L5.5 13.5H11L10 21l7.5-10.5H12z',
  repeat: 'M17 3.5l3 3-3 3M4 11.5v-2a3 3 0 013-3h13M7 20.5l-3-3 3-3M20 12.5v2a3 3 0 01-3 3H4',
  link: 'M10 14a4 4 0 005.7 0l3-3a4 4 0 00-5.7-5.7l-1 1M14 10a4 4 0 00-5.7 0l-3 3a4 4 0 005.7 5.7l1-1',
  scan: 'M4 8V5a1 1 0 011-1h3M16 4h3a1 1 0 011 1v3M20 16v3a1 1 0 01-1 1h-3M8 20H5a1 1 0 01-1-1v-3M7 12h10',
  keyboard: 'M3.5 7h17v10h-17zM7 10.5h.1M10 10.5h.1M13 10.5h.1M16 10.5h.1M8 14h8',
  box: 'M4 8l8-4 8 4v8l-8 4-8-4zM4 8l8 4 8-4M12 12v8',
  dnd: 'M20 14.5A8 8 0 019.5 4 8 8 0 1020 14.5zM9 12h6',
  scissors: 'M7.5 7.5a2.5 2.5 0 100-5 2.5 2.5 0 000 5zM7.5 21.5a2.5 2.5 0 100-5 2.5 2.5 0 000 5zM9.5 6l10 12M9.5 18l10-12',
  up: 'M12 19V5M5.5 11.5L12 5l6.5 6.5',
  list: 'M8 6.5h12M8 12h12M8 17.5h12M4 6.5h.1M4 12h.1M4 17.5h.1',
  mobile: 'M8 3.5h8a1 1 0 011 1v15a1 1 0 01-1 1H8a1 1 0 01-1-1v-15a1 1 0 011-1zM11 18h2',
  window: 'M4 5.5h16v13H4zM4 9h16',
  heart: 'M12 20s-7.5-4.6-7.5-10A4.3 4.3 0 0112 7.6 4.3 4.3 0 0119.5 10c0 5.4-7.5 10-7.5 10z',
  min: 'M6 12h12', max: 'M6.5 6.5h11v11h-11z',
};
// sprite() is defined after SCENES (it also carries the scene groups so tiles reference them with <use>).
const I = (n, c = '') => `<svg class="i ${c}" aria-hidden="true"><use href="#i-${n}"/></svg>`;

// The Peeper mark idea (house, speech-bubble tail, amber window), inlined so each file stands alone.
const MARK = (px = 24) => `<svg class="mark" width="${px}" height="${px}" viewBox="0 0 32 32" aria-hidden="true"><rect x="1" y="1" width="30" height="30" rx="9" class="mk-bg"/><path d="M8 15.5L16 8.5l8 7V23a1.5 1.5 0 01-1.5 1.5H17l-3.2 3v-3H9.5A1.5 1.5 0 018 23z" fill="#FFF8E8"/><rect x="13" y="15.5" width="6" height="5" rx="1.2" fill="#FFB938"/></svg>`;

// ---- placeholder camera scenes: flat vector rooms, never photographs.
const rect = (x, y, w, h, f, o = 1, r = 0) => `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${r}" fill="${f}" opacity="${o}"/>`;
const SCENES = {
  living: () => rect(0, 0, 160, 90, '#C9B79B') + rect(0, 58, 160, 32, '#8F7456') + rect(14, 10, 46, 34, '#F4E3B8', 1, 2) + rect(14, 10, 46, 34, '#fff', .18, 2) + rect(28, 36, 82, 24, '#5E6B7C', 1, 6) + rect(28, 30, 82, 12, '#6E7C8E', 1, 6) + rect(120, 24, 22, 36, '#3E4A3A', 1, 3) + rect(112, 62, 40, 6, '#000', .18, 3),
  garden: () => rect(0, 0, 160, 90, '#9CC3DE') + rect(0, 40, 160, 50, '#5E8F4F') + rect(0, 46, 160, 10, '#4A7A3E') + rect(52, 56, 56, 34, '#B9A47E', 1) + rect(8, 28, 26, 26, '#356A3A', 1, 13) + rect(130, 24, 22, 30, '#2F5F36', 1, 11) + rect(70, 10, 20, 6, '#fff', .55, 3),
  porch: () => rect(0, 0, 160, 90, '#B8A58C') + rect(0, 64, 160, 26, '#6F6759') + rect(56, 10, 48, 58, '#4D5A66', 1, 3) + rect(62, 16, 36, 46, '#5F6E7B', 1, 2) + rect(92, 38, 4, 4, '#F3C969', 1, 2) + rect(54, 66, 52, 6, '#8A3E36', 1, 2) + rect(118, 18, 8, 10, '#F7DE9A', 1, 2) + rect(10, 22, 22, 42, '#586B4B', 1, 4),
  nursery: () => rect(0, 0, 160, 90, '#E9D7DD') + rect(0, 62, 160, 28, '#C9B3B9') + rect(30, 26, 70, 40, '#F6EEF0', 1, 4) + rect(34, 22, 62, 6, '#fff', 1, 3) + rect(110, 12, 30, 40, '#BFD6E4', 1, 3) + rect(36, 30, 2, 36, '#C8B1B6') + rect(48, 30, 2, 36, '#C8B1B6') + rect(60, 30, 2, 36, '#C8B1B6') + rect(72, 30, 2, 36, '#C8B1B6') + rect(84, 30, 2, 36, '#C8B1B6'),
  garage: () => rect(0, 0, 160, 90, '#8B9199') + rect(0, 60, 160, 30, '#5B6068') + rect(30, 38, 100, 26, '#2F3A4A', 1, 8) + rect(44, 28, 68, 18, '#3E4C60', 1, 7) + rect(40, 58, 18, 10, '#16191E', 1, 5) + rect(102, 58, 18, 10, '#16191E', 1, 5) + rect(8, 12, 30, 24, '#A0A6AE', 1, 2),
  kitchen: () => rect(0, 0, 160, 90, '#D8D2C2') + rect(0, 54, 160, 36, '#A8957A') + rect(10, 10, 140, 18, '#F3EFE6', 1, 3) + rect(18, 44, 124, 12, '#6D8C8A', 1, 3) + rect(60, 34, 14, 10, '#C84F3A', 1, 5) + rect(86, 32, 12, 12, '#E1B94A', 1, 6),
  balcony: () => rect(0, 0, 160, 90, '#8FB4D8') + rect(0, 52, 160, 38, '#8A8478') + rect(0, 48, 160, 8, '#5D5A52') + rect(14, 18, 36, 24, '#A3C98F', 1, 4) + rect(100, 20, 40, 22, '#C7DFF0', 1, 3) + rect(0, 54, 160, 3, '#fff', .4),
  office: () => rect(0, 0, 160, 90, '#B9C2CC') + rect(0, 56, 160, 34, '#7B8794') + rect(34, 34, 92, 20, '#4A3F36', 1, 3) + rect(62, 14, 36, 22, '#202A38', 1, 3) + rect(64, 16, 32, 18, '#5E8FC9', .7, 2) + rect(130, 12, 20, 48, '#5C7A57', 1, 3),
  night: () => rect(0, 0, 160, 90, '#17301F') + rect(0, 46, 160, 44, '#244A2D') + rect(52, 52, 56, 38, '#3E6A44', 1) + rect(8, 26, 26, 28, '#0E2214', 1, 13) + rect(130, 22, 22, 32, '#0E2214', 1, 11) + rect(0, 0, 160, 90, '#7CFF9A', .06),
};
const sprite = () => `<svg width="0" height="0" style="position:absolute" aria-hidden="true"><defs>${
  Object.entries(ICONS).map(([k, d]) => `<symbol id="i-${k}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="${d}"/></symbol>`).join('')
}${Object.keys(SCENES).map(k => `<g id="sc-${k}">${SCENES[k]()}</g>`).join('')}</defs></svg>`;
const scene = (k, cls = '') => `<svg class="scene ${cls}" viewBox="0 0 160 90" preserveAspectRatio="xMidYMid slice" aria-hidden="true"><use href="#sc-${k}"/></svg>`;
// a stylised person silhouette for detection placeholders
const person = (x, y, s = 1, f = '#26303C') => `<g transform="translate(${x} ${y}) scale(${s})" fill="${f}"><circle cx="0" cy="-17" r="4.2"/><rect x="-5" y="-12" width="10" height="20" rx="4"/><rect x="-5" y="6" width="4" height="14" rx="1.5"/><rect x="1" y="6" width="4" height="14" rx="1.5"/></g>`;
const sceneWithPerson = (k, x, y, s = 1) => `<svg class="scene" viewBox="0 0 160 90" preserveAspectRatio="xMidYMid slice" aria-hidden="true"><use href="#sc-${k}"/>${person(x, y, s)}</svg>`;

// ---- cameras (placeholders)
const CAMS = [
  { id: 1, name: 'Phòng khách', en: 'Living room', scene: 'living', state: 'live', grp: 'in', rec: true, res: '1080p', fps: 15, kbps: 1840 },
  { id: 2, name: 'Sân trước', en: 'Front yard', scene: 'garden', state: 'detect', grp: 'out', rec: true, res: '2K', fps: 15, kbps: 2410 },
  { id: 3, name: 'Cửa chính', en: 'Front door', scene: 'porch', state: 'alarm', grp: 'out', rec: true, res: '1080p', fps: 15, kbps: 1720 },
  { id: 4, name: 'Phòng bé', en: 'Nursery', scene: 'nursery', state: 'waking', grp: 'in', battery: 41, res: '1080p' },
  { id: 5, name: 'Gara', en: 'Garage', scene: 'garage', state: 'connecting', grp: 'out', res: '1080p' },
  { id: 6, name: 'Bếp', en: 'Kitchen', scene: 'kitchen', state: 'failed', grp: 'in', res: '720p' },
  { id: 7, name: 'Sân sau', en: 'Back yard', scene: 'night', state: 'live', grp: 'out', rec: true, res: '2K', fps: 12, kbps: 1260, night: true },
  { id: 8, name: 'Ban công', en: 'Balcony', scene: 'balcony', state: 'live', grp: 'out', res: '1080p', fps: 15, kbps: 1500 },
  { id: 9, name: 'Phòng làm việc', en: 'Study', scene: 'office', state: 'live', grp: 'in', res: '1080p', fps: 15, kbps: 1610 },
];
const cam = id => CAMS.find(c => c.id === id);
const camName = c => T(c.name, c.en);

// state vocabulary shared by all directions (copy follows i18n/vi.rs where the string exists)
const STATE = {
  live: { vi: 'Trực tiếp', en: 'Live' },
  detect: { vi: 'Trực tiếp', en: 'Live' },
  alarm: { vi: 'Phát hiện người', en: 'Person detected' },
  connecting: { vi: 'Đang kết nối', en: 'Connecting' },
  waking: { vi: 'Đang đánh thức camera', en: 'Waking the camera' },
  failed: { vi: 'Không kết nối được', en: 'Cannot connect' },
  offline: { vi: 'Ngoại tuyến', en: 'Offline' },
};
const dotCls = s => ({ live: 'ok', detect: 'ok', alarm: 'bad', connecting: 'warn', waking: 'warn', failed: 'bad', offline: 'off' }[s] || 'off');

// ---- tile: one markup, three directions style it. States: live, detect (boxes), alarm, connecting, waking, failed.
function tile(c, o = {}) {
  const st = c.state;
  const cls = ['tile', 's-' + st, o.sel ? 'sel' : '', o.hov ? 'hov' : '', o.cls || ''].filter(Boolean).join(' ');
  const boxes = st === 'detect'
    ? `<div class="box" style="left:36%;top:30%;width:15%;height:52%"><span>${T('Người', 'Person')} 94%</span></div><div class="box car" style="left:60%;top:48%;width:24%;height:34%"><span>${T('Xe', 'Car')} 81%</span></div>`
    : st === 'alarm'
      ? `<div class="box hot" style="left:40%;top:22%;width:18%;height:62%"><span>${T('Người', 'Person')} 97%</span></div>` : '';
  const vid = st === 'alarm' ? sceneWithPerson(c.scene, 80, 48, 1.25) : st === 'detect' ? sceneWithPerson(c.scene, 52, 48, 1.1) : scene(c.scene);
  const wake = st === 'waking' ? `<div class="stov"><div class="stic">${I('moon')}</div><div class="sttx">${T('Đang đánh thức camera', 'Waking the camera')}</div><div class="stsub">${T('Camera pin, mất 5 đến 10 giây', 'Battery camera, takes 5 to 10 seconds')}</div><div class="bar ind"><i></i></div><div class="stfoot">${I('battery')} ${c.battery}%</div></div>`
    : st === 'connecting' ? `<div class="stov"><div class="spin"></div><div class="sttx">${T('Đang kết nối', 'Connecting')}</div><div class="stsub">${T('Lần thử 2', 'Attempt 2')}</div></div>`
      : st === 'failed' ? `<div class="stov"><div class="stic bad">${I('alert')}</div><div class="sttx">${T('Không kết nối được', 'Cannot connect')}</div><div class="stsub">${T('Kiểm tra nguồn và Wi-Fi của camera', 'Check the camera power and Wi-Fi')}</div><button class="btn sm ghost">${I('refresh')}${T('Thử lại', 'Retry')}</button></div>` : '';
  const live = st === 'live' || st === 'detect' || st === 'alarm';
  return `<div class="${cls}" tabindex="0" ${A(c.name)}>
    <div class="vid ${st === 'waking' ? 'dim' : ''} ${st === 'connecting' || st === 'failed' ? 'dimmer' : ''}">${vid}${c.night ? '<div class="nv"></div>' : ''}</div>
    ${boxes}${wake}
    <div class="hd"><span class="dot ${dotCls(st)}"></span><span class="nm">${camName(c)}</span>
      <span class="meta">${c.rec && live ? `<span class="rec"><i></i>REC</span>` : ''}${c.battery ? `<span class="bt">${I('battery')}${c.battery}%</span>` : ''}${live ? `<span class="res">${c.res}</span>` : ''}${st === 'alarm' ? `<span class="alarm-pill">${I('user')}${T('Người', 'Person')}</span>` : ''}</span></div>
    <div class="ft">${live ? `<button class="ib" ${A('Chụp ảnh', 'Snapshot')}>${I('snap')}</button><button class="ib" ${A('Ghi hình', 'Record')}>${I('rec')}</button><button class="ib" ${A('Nói chuyện', 'Talk')}>${I('mic')}</button><button class="ib" ${A('Điều khiển PTZ', 'PTZ')}>${I('a-right')}</button><span class="sp"></span><button class="ib" ${A('Toàn màn hình', 'Fullscreen')}>${I('expand')}</button>` : ''}</div>
  </div>`;
}

// ---- PTZ: round D-pad (as today), centre = home preset, zoom pair, preset chips
const ptz = (o = {}) => `<div class="ptz ${o.cls || ''}">
  <div class="pad"><button class="pb u" ${A('Lên', 'Up')}>${I('a-up')}</button><button class="pb l" ${A('Trái', 'Left')}>${I('a-left')}</button><button class="pb c" ${A('Về vị trí 1', 'Go to position 1')}>${I('home')}</button><button class="pb r" ${A('Phải', 'Right')}>${I('a-right')}</button><button class="pb d" ${A('Xuống', 'Down')}>${I('a-down')}</button></div>
  <div class="zm"><button class="ib" ${A('Phóng to', 'Zoom in')}>${I('zoom-in')}</button><button class="ib" ${A('Thu nhỏ', 'Zoom out')}>${I('zoom-out')}</button></div>
  <div class="presets"><button class="chip on">1 ${T('Cổng', 'Gate')}</button><button class="chip">2 ${T('Sân', 'Yard')}</button><button class="chip">3 ${T('Đường', 'Street')}</button><button class="chip add">${I('plus')}${T('Lưu vị trí', 'Save position')}</button></div>
</div>`;

// ---- form atoms
const sw = (on = false, label = '') => `<button class="sw ${on ? 'on' : ''}" role="switch" aria-checked="${on}" ${label ? A(label) : A('Bật tắt', 'Toggle')}><i></i></button>`;
const seg = (opts, active = 0, cls = '') => `<div class="seg ${cls}" role="radiogroup">${opts.map((o, i) => `<button class="${i === active ? 'on' : ''}" role="radio" aria-checked="${i === active}">${o}</button>`).join('')}</div>`;
const btn = (label, kind = 'sec', icon = '', extra = '') => `<button class="btn ${kind} ${extra}">${icon ? I(icon) : ''}${label}</button>`;
const slider = (pct, label = '') => `<div class="sl" role="slider" aria-valuenow="${pct}" aria-valuemin="0" aria-valuemax="100" ${label ? A(label) : ''} tabindex="0"><i style="width:${pct}%"></i><b style="left:${pct}%"></b></div>`;
const row = (title, desc, ctl, cls = '') => `<div class="rw ${cls}"><div class="rt"><div class="r1">${title}</div>${desc ? `<div class="r2">${desc}</div>` : ''}</div><div class="rc">${ctl}</div></div>`;
const field = (label, val, o = {}) => `<label class="fld ${o.cls || ''}"><span class="fl">${label}</span><span class="fi ${o.mono ? 'mono' : ''}">${o.icon ? I(o.icon) : ''}<span>${val}</span>${o.trail || ''}</span>${o.hint ? `<span class="fh">${o.hint}</span>` : ''}</label>`;

const ACCENTS = [
  ['blue', 'Xanh Peeper', 'Peeper blue'], ['teal', 'Xanh ngọc', 'Teal'], ['violet', 'Tím', 'Violet'],
  ['coral', 'San hô', 'Coral'], ['amber', 'Hổ phách', 'Amber'], ['rose', 'Hồng', 'Rose'],
];
const accentPicker = (o = {}) => `<div class="accpick ${o.cls || ''}" role="radiogroup" ${A('Màu nhấn', 'Accent colour')}>${ACCENTS.map(([k, vi, en]) => `<button class="swatch" data-accent-set="${k}" role="radio" aria-checked="false" title="${en}" ${A(vi, en)}><i></i>${o.labels ? `<span>${T(vi, en)}</span>` : ''}</button>`).join('')}</div>`;

module.exports = { T, A, I, MARK, sprite, scene, sceneWithPerson, person, CAMS, cam, camName, STATE, dotCls, tile, ptz, sw, seg, btn, slider, row, field, ACCENTS, accentPicker, escText, escAttr };
