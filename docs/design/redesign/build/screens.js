// Screen markup for the three directions. Shared pieces live here; direction differences are small `if (d === ...)` branches
// plus CSS (a.css / b.css / c.css). Every screen is a 1280x760 window (or a phone trio) wrapped in <section class="screen">.
const L = require('./lib');
const D = require('./dialogs');
const { T, A, I, MARK, scene, sceneWithPerson, CAMS, cam, camName, STATE, dotCls, tile, ptz, sw, seg, btn, slider, row, field, accentPicker } = L;

const SCREENS = [
  ['grid', 'Lưới chính', 'Main grid'], ['hover', 'Di chuột + PTZ', 'Hover + PTZ'], ['states', 'Trạng thái ô', 'Tile states'],
  ['full', 'Toàn màn hình', 'Fullscreen'], ['notif', 'Thông báo', 'Notifications'], ['lightbox', 'Ảnh lớn', 'Picture preview'],
  ['playback', 'Phát lại', 'Playback'], ['add', 'Thêm camera', 'Add camera'], ['settings', 'Cài đặt', 'Settings'],
  ['schedule', 'Lịch preset', 'Preset schedule'], ['about', 'Giới thiệu', 'About'], ['update', 'Cập nhật', 'Update'], ['mobile', 'Điện thoại', 'Mobile'],
];

const statusText = c => ({ live: ['Trực tiếp', 'Live', ''], detect: ['Phát hiện người, xe', 'Person, car', 'ok'], alarm: ['Phát hiện người', 'Person detected', 'bad'], waking: ['Đang đánh thức', 'Waking', 'warn'], connecting: ['Đang kết nối', 'Connecting', 'warn'], failed: ['Không kết nối được', 'Cannot connect', 'bad'] }[c.state]);
function camItem(c, o = {}) {
  const [vi, en, k] = statusText(c);
  return `<button class="cl-it ${o.sel === c.id ? 'sel' : ''}"><span class="dot ${dotCls(c.state)}"></span>${o.thumb ? `<span class="cth">${scene(c.scene)}</span>` : ''}<span class="cn"><b>${camName(c)}</b><span class="s-${k || 'ok'}">${T(vi, en)}</span></span>${c.battery ? `<span class="bt">${I('battery', 'sm')}${c.battery}%</span>` : ''}${c.state === 'alarm' ? `<span class="badge bad">1</span>` : ''}</button>`;
}
function camList(o = {}) {
  const grp = (k, vi, en) => { const cs = CAMS.filter(c => c.grp === k); return `<div class="cl-grp">${I('chev-d', 'sm')}${T(vi, en)} <span class="num">${cs.length}</span></div>${cs.map(c => camItem(c, o)).join('')}`; };
  return grp('in', 'Trong nhà', 'Indoors') + grp('out', 'Ngoài trời', 'Outdoors');
}
const gridOf = (cams, cls, o = {}) => `<div class="grid ${cls}">${cams.map(c => tile(c, { sel: o.sel === c.id, hov: o.hov === c.id })).join('')}</div>`;
const layoutSeg = (n = 9) => `<div class="seg" role="radiogroup" ${A('Số ô trên lưới', 'Tiles in the grid')}>${[1, 4, 9, 16].map(v => `<button class="${v === n ? 'on' : ''}" role="radio" aria-checked="${v === n}">${v}</button>`).join('')}</div>`;
const closeBtn = `<button class="x" data-go="grid" ${A('Đóng (Esc)', 'Close (Esc)')}>${I('close')}</button>`;

// ---------------------------------------------------------------- main window shells
function shell(d, o = {}) {
  const cams = o.cams || CAMS, n = o.layout || 9, sel = o.sel || 3;
  const gcls = n === 4 ? 'g2' : 'g3';
  const g = gridOf(cams, gcls, { sel, hov: o.hov });
  const ptzov = o.ptzov ? `<div class="ptzov ${o.ptzovCls || ''}">${ptz()}</div>` : '';
  if (d === 'a') return `<div class="win a-win">
    <aside class="rail" ${A('Điều hướng', 'Navigation')}>
      <div class="rl">${MARK(34)}</div>
      <button class="on" ${A('Camera', 'Cameras')}>${I('grid', 'lg')}</button>
      <button data-go="notif" ${A('Thông báo', 'Notifications')}>${I('bell', 'lg')}<span class="badge">2</span></button>
      <button data-go="schedule" ${A('Lịch preset', 'Preset schedule')}>${I('calendar', 'lg')}</button>
      <button data-go="add" ${A('Thêm camera', 'Add camera')}>${I('plus', 'lg')}</button>
      <span class="sp"></span>
      <button data-go="settings" ${A('Cài đặt', 'Settings')}>${I('sliders', 'lg')}</button>
      <button data-go="about" ${A('Giới thiệu', 'About')}>${I('info', 'lg')}</button>
    </aside>
    <aside class="side"><div class="sh"><h2>${T('Nhà bạn', 'Your home')}</h2><span class="hint">${T('6 trên 9 đang xem', '6 of 9 watching')}</span></div>
      <label class="search">${I('search')}<span>${T('Tìm camera', 'Find a camera')}</span><kbd>Ctrl K</kbd></label>
      <div class="cl">${camList({ sel })}</div>
      <div class="sf"><button class="btn sec" data-go="add">${I('plus')}${T('Thêm camera', 'Add camera')}</button></div></aside>
    <main class="content"><header class="top"><div class="crumb"><b>${T('Tất cả camera', 'All cameras')}</b><span class="hint">${T('Lưới ' + (n === 4 ? '2×2' : '3×3'), (n === 4 ? '2×2' : '3×3') + ' grid')}</span></div><span class="sp"></span>${layoutSeg(n)}<button class="ib ibs" ${A('Luân phiên camera', 'Cycle cameras')}>${I('repeat')}</button><button class="ib ibs" data-go="full" ${A('Toàn màn hình', 'Fullscreen')}>${I('expand')}</button></header>${g}${ptzov}</main>
    ${o.after || ''}</div>`;
  if (d === 'b') return `<div class="win b-win">
    <header class="tbar"><span class="bl">${MARK(24)}<b>PEEPER</b></span><nav class="tn"><button class="on">${I('grid')}${T('Lưới', 'Grid')}</button><button data-go="playback">${I('play')}${T('Phát lại', 'Playback')}</button><button data-go="schedule">${I('calendar')}${T('Lịch preset', 'Schedule')}</button></nav>${layoutSeg(n)}<span class="sp"></span><label class="search">${I('search')}<span>${T('Tìm camera', 'Find a camera')}</span><kbd>Ctrl K</kbd></label><span class="clock mono">14:32:08</span><button class="ib ibs" data-go="notif" ${A('Thông báo', 'Notifications')}>${I('bell')}<span class="badge">2</span></button><button class="ib ibs" data-go="add" ${A('Thêm camera', 'Add camera')}>${I('plus')}</button><button class="ib ibs" data-go="settings" ${A('Cài đặt', 'Settings')}>${I('sliders')}</button></header>
    <div class="bmid"><aside class="side"><div class="flt"><span class="chip on">${T('Tất cả', 'All')} 9</span><span class="chip"><span class="dot ok"></span>6</span><span class="chip"><span class="dot warn"></span>2</span><span class="chip"><span class="dot bad"></span>1</span></div><div class="cl">${camList({ sel, thumb: true })}</div></aside>
    <main class="content">${g}</main>
    <aside class="insp"><div class="ih"><span class="dot bad"></span><b>${camName(cam(sel))}</b><span class="sp"></span><span class="chip">CAM 0${sel}</span></div>
      <div class="ithumb"><div class="pic">${sceneWithPerson('porch', 80, 48, 1.25)}<div class="box hot" style="left:40%;top:22%;width:18%;height:62%"></div><span class="tm">LIVE</span></div></div>
      ${ptz()}
      <dl class="stats"><div><dt>${T('Độ phân giải', 'Resolution')}</dt><dd class="mono">1080p · 15 fps</dd></div><div><dt>${T('Băng thông', 'Bandwidth')}</dt><dd class="mono">1,72 Mb/s</dd></div><div><dt>${T('Độ trễ', 'Latency')}</dt><dd class="mono">320 ms</dd></div><div><dt>${T('Ghi hình', 'Recording')}</dt><dd><span class="dot ok"></span> ${T('Đang ghi', 'Recording')}</dd></div></dl>
      <div class="ihb"><button class="btn sec sm" data-go="playback">${I('play')}${T('Phát lại', 'Playback')}</button><button class="btn sec sm" data-go="schedule">${I('calendar')}${T('Lịch preset', 'Schedule')}</button></div></aside></div>
    <footer class="sbar"><span><span class="dot ok"></span>${T('6 trực tiếp', '6 live')}</span><span><span class="dot warn"></span>${T('1 đang kết nối, 1 đang đánh thức', '1 connecting, 1 waking')}</span><span><span class="dot bad"></span>${T('1 lỗi', '1 failed')}</span><span class="sp"></span><span class="mono">${I('wifi', 'sm')} 14,8 Mb/s</span><span class="mono">${I('disk', 'sm')} 16,4 / 120 GB</span><span class="mono">${I('cpu', 'sm')} 11%</span><span class="mono">v0.2.0</span></footer>
    ${ptzov}${o.after || ''}</div>`;
  return `<div class="win c-win">
    <header class="ctop"><span class="cb">${MARK(34)}<b>Peeper</b></span><div class="cgreet"><h1>${T('Nhà bạn', 'Your home')}</h1><span>${T('6 camera đang xem, 1 vừa phát hiện người', '6 cameras live, 1 just saw a person')}</span></div><span class="sp"></span><button class="ib bell" data-go="notif" ${A('Thông báo', 'Notifications')}>${I('bell', 'lg')}<span class="badge">2</span></button></header>
    <div class="cmid">${o.drawer ? `<aside class="drawer"><div class="dh"><b>${T('Camera của bạn', 'Your cameras')}</b><button class="ib ibs" ${A('Đóng', 'Close')}>${I('chev-l')}</button></div><label class="search">${I('search')}<span>${T('Tìm camera', 'Find a camera')}</span></label><div class="cl">${camList({ sel, thumb: true })}</div><button class="btn pri" data-go="add">${I('plus')}${T('Thêm camera', 'Add camera')}</button></aside>` : ''}<main class="content">${g}${ptzov}</main></div>
    <nav class="dock" ${A('Thanh công cụ', 'Toolbar')}><button class="${o.drawer ? 'on' : ''}">${I('list')}<span>${T('Camera', 'Cameras')}</span></button>${layoutSeg(n)}<i class="vr"></i><button data-go="playback">${I('play')}<span>${T('Phát lại', 'Playback')}</span></button><button data-go="schedule">${I('calendar')}<span>${T('Lịch', 'Schedule')}</span></button><button data-go="add">${I('plus')}<span>${T('Thêm', 'Add')}</span></button><button data-go="settings">${I('sliders')}<span>${T('Cài đặt', 'Settings')}</span></button></nav>
    ${o.after || ''}</div>`;
}

// ---------------------------------------------------------------- popups
function popup(d, o) {
  const st = `left:${o.x}px;top:${o.y}px;width:${o.w}px;height:${o.h}px`;
  return `<div class="scrim" data-go="grid"></div><div class="pop ${o.cls || ''}" role="dialog" aria-modal="true" ${A(o.vi, o.en)} style="${st}" ${o.attrs || ''}>
    <div class="ph">${o.icon ? `<span class="pico">${I(o.icon)}</span>` : ''}<span class="pt">${T(o.vi, o.en)}</span>${o.headx || ''}${closeBtn}</div>
    <div class="pbd">${o.body}</div>${o.foot ? `<div class="pf">${o.foot}</div>` : ''}</div>`;
}
const center = (w, h) => ({ x: Math.round((1280 - w) / 2), y: Math.round((760 - h) / 2), w, h });
const strip = h => h.replace(/ id="lb"/, '');

function settingsPop(d) {
  const secs = D.settingsSections();
  const nav = `<nav class="snav" role="tablist" ${A('Mục cài đặt', 'Settings sections')}>${secs.map((s, i) => `<button role="tab" class="${i === 0 ? 'on' : ''}" data-sec-btn="${s.k}">${I(s.icon)}${T(s.vi, s.en)}</button>`).join('')}</nav>`;
  const pane = `<div class="spane">${secs.map((s, i) => `<section data-sec="${s.k}" class="${i === 0 ? 'on' : ''}">${s.html}</section>`).join('')}</div>`;
  const g = d === 'b' ? center(1000, 660) : d === 'c' ? center(980, 690) : center(940, 680);
  return popup(d, { ...g, vi: 'Cài đặt', en: 'Settings', icon: 'sliders', cls: 'p-settings', body: `<div class="set">${nav}${pane}</div>` });
}
function notifPop(d, lb) {
  const list = D.notifList();
  if (d === 'a') return popup(d, { x: 796, y: 24, w: 460, h: 712, vi: 'Thông báo', en: 'Notifications', icon: 'bell', cls: 'p-notif', headx: `<button class="btn ghost sm">${T('Đánh dấu đã đọc', 'Mark all read')}</button>`, body: `<div class="nscroll">${D.notifFilters()}${list}</div>` });
  if (d === 'b') {
    const e = D.EVENTS[0];
    const detail = `<div class="ndetail"><div class="pic" data-lb="0" role="button" tabindex="0" ${A('Xem ảnh lớn', 'View large picture')}>${sceneWithPerson('porch', 80, 48, 1.25)}<div class="box hot" style="left:40%;top:22%;width:18%;height:62%"></div><span class="tm">14:30:12</span><span class="zoomhint">${I('expand')}</span></div>
      <div class="dm"><div><div class="lt1">${camName(cam(3))}</div><div class="hint">${T('Phát hiện người · 2 phút trước · độ tin cậy 97%', 'Person detected · 2 min ago · confidence 97%')}</div></div><span class="sp"></span><button class="btn sec">${I('download')}${T('Lưu ảnh', 'Save picture')}</button><button class="btn pri" data-go="playback">${I('play')}${T('Xem lại', 'Play back')}</button></div>
      <div class="dsub">${T('Cùng camera hôm nay', 'Same camera today')}</div><div class="dthumbs">${[0, 1, 2, 3].map(i => `<div class="pic" ${i === 0 ? 'data-sel' : ''}>${i === 3 ? scene('porch') : sceneWithPerson('porch', 40 + i * 14, 50, 1.2)}<span class="tm">${['14:30', '12:48', '09:15', '07:02'][i]}</span></div>`).join('')}</div></div>`;
    return popup(d, { ...center(1100, 660), vi: 'Trung tâm thông báo', en: 'Notification Center', icon: 'bell', cls: 'p-notif', headx: `<button class="btn ghost sm">${T('Đánh dấu đã đọc', 'Mark all read')}</button>`, body: `<div class="nsplit"><div class="nscroll">${D.notifFilters()}${list}</div>${detail}</div>` });
  }
  return popup(d, { ...center(900, 700), vi: 'Thông báo', en: 'Notifications', icon: 'bell', cls: 'p-notif', headx: `<button class="btn ghost sm">${T('Đánh dấu đã đọc', 'Mark all read')}</button>`, body: `<div class="nscroll">${D.notifFilters()}${list}</div>` });
}
function addPop(d) {
  const g = center(d === 'b' ? 620 : 660, 612);
  const panels = [1, 2, 3].map(n => `<div class="addp ${n === 1 ? 'on' : ''}" data-step="${n}">${D.addStep(n)}</div>`).join('');
  const foots = [1, 2, 3].map(n => `<div class="addf ${n === 1 ? 'on' : ''}" data-step="${n}">${D.addFoot(n)}</div>`).join('');
  const body = `<div class="addwrap">${D.stepper(1)}<div class="addbody">${panels}</div></div>`;
  return popup(d, { ...g, vi: 'Thêm camera', en: 'Add camera', icon: 'plus', cls: 'p-add', attrs: 'data-add data-step="1"', body, foot: foots });
}
function playPop(d) {
  return popup(d, { ...center(d === 'c' ? 1060 : 1120, 660), vi: 'Phát lại · Cửa chính · hôm nay', en: 'Playback · Front door · today', icon: 'play', cls: 'p-play', headx: `<button class="btn sec sm">${I('calendar')}${T('Hôm nay', 'Today')}</button>`, body: D.playbackBody() });
}
function schedPop(d) {
  return popup(d, { ...center(1000, d === 'c' ? 724 : 640), vi: 'Lịch đặt vị trí PTZ', en: 'PTZ position schedule', icon: 'calendar', cls: 'p-sched', headx: `<span class="chip">${I('bolt')}${T('Mới', 'New')}</span>`, body: D.scheduleBody(), foot: `<span class="hint">${I('info', 'sm')} ${T('Thay đổi được lưu ngay khi bạn chỉnh.', 'Changes are saved as you edit.')}</span><span class="sp"></span>${btn(T('Xong', 'Done'), 'pri')}` });
}
function aboutPop(d) {
  return popup(d, { ...center(440, 580), vi: 'Giới thiệu Peeper', en: 'About Peeper', icon: 'info', cls: 'p-about', body: D.aboutBody() });
}
function updatePop(d) {
  const g = center(500, 430);
  const body = `<div class="updp on" data-state="ready">${D.updateBody('ready')}</div><div class="updp" data-state="down">${D.updateBody('down')}</div>`;
  const foot = `<div class="updf on" data-state="ready">${D.updFoot('ready').replace('<button class="btn pri">', '<button class="btn pri" data-upd-start>')}</div><div class="updf" data-state="down">${D.updFoot('down')}</div>`;
  return popup(d, { ...g, vi: 'Cập nhật Peeper', en: 'Update Peeper', icon: 'download', cls: 'p-update', attrs: 'data-upd', body, foot });
}

// ---------------------------------------------------------------- fullscreen
function fullScreen(d) {
  const c = cam(3);
  const thumbs = CAMS.filter(x => x.id !== 3).map(x => `<button class="fth ${x.state}" ${A(x.name, x.en)}><span class="th">${scene(x.scene)}</span><span class="fn">${camName(x)}</span><span class="dot ${dotCls(x.state)}"></span></button>`).join('');
  return `<div class="win fs-win ${d}-fs">
    ${tile(c, { cls: 'fsv' })}
    <div class="fs-top"><button class="btn sec sm" data-go="grid">${I('chev-l')}${T('Về lưới', 'Back to grid')}</button><div class="fsn"><b>${camName(c)}</b><span class="chip"><span class="dot bad"></span>${T('Phát hiện người', 'Person detected')}</span><span class="chip mono">1080p · 15 fps</span><span class="chip"><span class="dot bad"></span>REC 00:42:18</span></div><span class="sp"></span><span class="mono clock">14:32:08</span><button class="ib" ${A('Thu nhỏ (Esc)', 'Exit (Esc)')} data-go="grid">${I('shrink')}</button></div>
    <div class="ptzov fs-ptz">${ptz()}</div>
    <div class="fs-bar"><div class="fsb"><button class="ib" ${A('Chụp ảnh', 'Snapshot')}>${I('snap', 'lg')}</button><button class="ib on" ${A('Ghi hình', 'Record')}>${I('rec', 'lg')}</button><button class="ib" ${A('Nói chuyện', 'Talk')}>${I('mic', 'lg')}</button><button class="ib" ${A('Âm thanh', 'Sound')}>${I('volume', 'lg')}</button><i class="vr"></i><button class="ib" data-go="playback" ${A('Phát lại', 'Playback')}>${I('play', 'lg')}</button><button class="ib" data-go="schedule" ${A('Lịch preset', 'Preset schedule')}>${I('calendar', 'lg')}</button></div><div class="fstrip" ${A('Camera khác', 'Other cameras')}>${thumbs}</div></div>
  </div>`;
}

// ---------------------------------------------------------------- tile states + component sheet
function statesBoard(d) {
  const cams = [[1, 'Trực tiếp', 'Live', 'Hình ảnh sạch, chấm xanh, độ phân giải ở góc.', 'Clean image, green dot, resolution in the corner.'],
    [2, 'Có nhận diện', 'Detection', 'Khung vàng cho người, xanh cho xe, kèm độ tin cậy.', 'Yellow box for people, blue for cars, with confidence.'],
    [3, 'Báo động', 'Alarm', 'Viền đỏ 3 px, nhãn "Người" và đỏ cũng có chữ, không chỉ màu.', '3 px red outline plus a "Person" label, never colour alone.'],
    [4, 'Đang đánh thức (mới)', 'Waking (new)', 'Camera pin: mặt trăng, thanh tiến trình, % pin, ước lượng giây.', 'Battery camera: moon, progress bar, battery %, seconds estimate.'],
    [5, 'Đang kết nối', 'Connecting', 'Vòng quay và số lần thử. Tắt quay khi giảm chuyển động.', 'Spinner and attempt count. Stops when motion is reduced.'],
    [6, 'Không kết nối được', 'Failed', 'Một lý do ngắn, một nút Thử lại ngay trên ô.', 'One short reason, one Retry button on the tile.']];
  const tiles = cams.map(([id, vi, en, dvi, den]) => `<figure class="sbt"><div class="sbtt">${tile(cam(id), { hov: id === 1 })}</div><figcaption><b>${T(vi, en)}</b><span>${T(dvi, den)}</span></figcaption></figure>`).join('');
  const comps = `<div class="sbc"><h3>${T('Thành phần', 'Components')}</h3>
    <div class="cr"><button class="btn pri">${T('Nút chính', 'Primary')}</button><button class="btn sec">${T('Nút phụ', 'Secondary')}</button><button class="btn ghost">${T('Nút chữ', 'Text')}</button><button class="btn dng">${I('trash')}${T('Xoá', 'Delete')}</button><button class="btn sec dis">${T('Vô hiệu', 'Disabled')}</button>
      <span class="chip on">${I('check')}${T('Đã chọn', 'Selected')}</span><span class="chip">${I('user')}${T('Người', 'People')}</span>${sw(true)}${sw(false)}${seg(['1', '4', '9', '16'], 2)}<div style="width:160px">${slider(55)}</div></div>
    <div class="cr"><div style="width:240px">${field(T('Tên camera', 'Camera name'), 'Cửa chính', { icon: 'video' })}</div><div style="width:240px"><label class="fld"><span class="fl">${T('Địa chỉ IP', 'IP address')}</span><span class="fi err mono"><span>192.168.1.</span></span><span class="fh tx-bad">${I('alert', 'sm')} ${T('Địa chỉ chưa đầy đủ', 'Address is incomplete')}</span></label></div>
      <div class="toast">${I('check', 'lg')}<div><b>${T('Đã lưu ảnh', 'Picture saved')}</b><span>${T('Cửa chính, 14:30', 'Front door, 14:30')}</span></div><button class="btn ghost sm">${T('Mở thư mục', 'Open folder')}</button></div>
      <div class="toast warn">${I('alert', 'lg')}<div><b>${T('Pin camera Phòng bé còn 18%', 'Nursery camera battery at 18%')}</b><span>${T('Sạc trong 2 ngày tới', 'Charge within 2 days')}</span></div></div></div></div>`;
  return `<div class="win board-win"><div class="board">${tiles}</div>${comps}</div>`;
}

// ---------------------------------------------------------------- mobile
const phoneWrap = (d, inner, cap, nav) => `<div class="pcol"><div class="phone"><div class="island"></div><div class="scr"><div class="sbar"><span>9:41</span><span class="sbi">${I('wifi', 'sm')}${I('battery', 'sm')}</span></div>${inner}${nav}<div class="home"><i></i></div></div></div><div class="phone-cap">${cap}</div></div>`;
const mnav = on => `<nav class="mnav" ${A('Điều hướng', 'Navigation')}>${[['grid', 'Camera', 'Cameras'], ['bell', 'Thông báo', 'Alerts'], ['calendar', 'Lịch', 'Schedule'], ['sliders', 'Cài đặt', 'Settings']].map(([ic, vi, en], i) => `<button class="${i === on ? 'on' : ''}">${I(ic, 'lg')}<span>${T(vi, en)}</span>${i === 1 ? '<span class="badge">2</span>' : ''}</button>`).join('')}</nav>`;
function mobile(d) {
  const mcams = [1, 2, 3, 4, 7, 8].map(cam);
  const p1 = phoneWrap(d, `<div class="mh"><h1>${T('Nhà bạn', 'Your home')}</h1><button class="ib" ${A('Thêm camera', 'Add camera')}>${I('plus', 'lg')}</button></div>
    <div class="mbody"><div class="mchips"><span class="chip on">${T('Tất cả', 'All')} 9</span><span class="chip">${T('Trong nhà', 'Indoors')}</span><span class="chip">${T('Ngoài trời', 'Outdoors')}</span></div>
    <div class="mgrid">${mcams.map(c => tile(c)).join('')}</div></div>`, `${T('Lưới camera', 'Camera grid')}`, mnav(0));
  const c3 = cam(3);
  const p2 = phoneWrap(d, `<div class="mh"><button class="ib" ${A('Quay lại', 'Back')}>${I('chev-l', 'lg')}</button><h1>${camName(c3)}</h1><button class="ib" ${A('Thêm', 'More')}>${I('more', 'lg')}</button></div>
    <div class="mbody">${tile(c3)}<div class="mq"><button>${I('snap', 'lg')}${T('Chụp', 'Snap')}</button><button class="on">${I('rec', 'lg')}${T('Ghi', 'Record')}</button><button>${I('mic', 'lg')}${T('Nói', 'Talk')}</button><button>${I('play', 'lg')}${T('Xem lại', 'Replay')}</button></div>${ptz()}</div>`, `${T('Một camera', 'Single camera')}`, mnav(0));
  const ev = [D.EVENTS[0], D.EVENTS[3]];
  const lbMap = [0, 3];
  const p3 = phoneWrap(d, `<div class="mh"><h1>${T('Thông báo', 'Notifications')}</h1><button class="ib" ${A('Đánh dấu đã đọc', 'Mark all read')}>${I('check', 'lg')}</button></div>
    <div class="mbody"><div class="mchips"><span class="chip on">${T('Tất cả', 'All')}</span><span class="chip">${I('user')}${T('Người', 'People')}</span><span class="chip">${I('motion')}${T('Chuyển động', 'Motion')}</span></div>
    ${D.ncard(D.EVENTS[0], 0, { lbMap: [0] }).replace(/data-lb="\d+"/g, '').replace(/data-lb-open="\d+"/g, '')}${D.ncard(D.EVENTS[2], 2, { lbMap: [] })}</div>`, `${T('Thông báo', 'Notifications')}`, mnav(1));
  return `<div class="win phones-win ${d}-ph"><div class="phones">${p1}${p2}${p3}</div></div>`;
}

// ---------------------------------------------------------------- caption per screen and direction
const CAPS = {
  grid: { a: 'Rail for switching, list on the side, video on a calm cream canvas. Selected tile gets an accent ring. Six states are visible: live, detection boxes, alarm, waking, connecting, failed.', b: 'Dense toolbar, tree on the left, inspector on the right, status bar at the bottom. Tiles keep a 2 px gap and always show a header, so you can scan states without hovering.', c: 'No permanent sidebar: the grid owns the window. The camera list is a drawer from the dock, shown open here. Large radii and a floating dock make the app feel friendly, not technical.' },
  hover: { a: 'Hover shows the control strip at the bottom of a tile. The PTZ pad opens as a panel on the tile itself, so the arrow keys and the gamepad act on what you see.', b: 'Hovering still shows the strip. PTZ lives permanently in the right inspector for the selected tile, so no extra click to start panning.', c: 'The hover strip is bigger (44 px targets). PTZ opens as a floating overlay on the tile with large round buttons.' },
  states: { a: 'Every tile state plus the main components on one board.', b: 'Every tile state plus the main components on one board.', c: 'Every tile state plus the main components on one board.' },
  full: { a: 'Top bar, bottom bar and a filmstrip of the other cameras. Auto-hides after 3 s of no pointer movement.', b: 'Same layout with a monospace telemetry style. Auto-hides after 3 s.', c: 'A floating control pill and a rounded filmstrip over the video. Auto-hides after 3 s.' },
  notif: { a: 'Right-side window of picture cards. Click the picture for the large preview, click the card (or Play back) for playback.', b: 'Master and detail: list on the left, the selected event large on the right. Click the big picture for the lightbox.', c: 'Large picture cards in two columns, like a photo feed. Click the picture for the lightbox, the card for playback.' },
  lightbox: { a: 'Picture preview: dark scrim, large picture, Esc closes, arrows go to the previous or next picture.', b: 'Picture preview: dark scrim, large picture, Esc closes, arrows go to the previous or next picture.', c: 'Picture preview: dark scrim, large picture, Esc closes, arrows go to the previous or next picture.' },
  playback: { a: 'Video above, one timeline below. Recorded stretches in the accent colour, person events red, motion amber, clip range selectable.', b: 'Same model, tighter. Event jump chips make it two clicks from a notification to the exact moment.', c: 'Same model with bigger transport buttons and a taller timeline for finger or gamepad use.' },
  add: { a: 'Three steps instead of a long form: choose method, connect, finish. Scan is the recommended default.', b: 'Three steps in a compact window. Discovered devices are listed with signal strength.', c: 'Three steps with large choice cards.' },
  settings: { a: 'Left navigation, one section at a time. The accent picker previews on a mini tile, button and switch.', b: 'Tabs along the top for a flatter, denser window; the accent picker applies instantly to the whole app behind it.', c: 'Large section cards and rounder rows. The accent picker is the first thing in Appearance.' },
  schedule: { a: 'New. Pick a camera, add rows of time, position and days. The day strip shows which position the camera holds at each hour. Overlaps are flagged.', b: 'New. Same model with a denser row layout and the strip on top.', c: 'New. Same model with big day chips and large time targets.' },
  about: { a: 'Version, update check, licences, what Peeper is built with.', b: 'Version, update check, licences, what Peeper is built with.', c: 'Version, update check, licences, what Peeper is built with.' },
  update: { a: 'Release notes up front, one primary action. A progress state with SHA-256 verification notice is one click away.', b: 'Release notes up front, one primary action. A progress state with SHA-256 verification notice is one click away.', c: 'Release notes up front, one primary action. A progress state with SHA-256 verification notice is one click away.' },
  mobile: { a: 'Android and iOS: bottom tab bar, two-column grid, single camera with D-pad, notification cards with pictures.', b: 'Android and iOS: dense two-column grid, controls grouped under the video, list-like notifications.', c: 'Android and iOS: larger tiles, bigger touch targets, floating-style cards.' },
};

function screens(d) {
  const grid = shell(d, { sel: 3, drawer: true });
  const hov = shell(d, { cams: [cam(3), cam(2), cam(1), cam(4)], layout: 4, sel: 3, hov: 3, ptzov: d !== 'b', ptzovCls: 'tile-anchored' });
  const bgFor = () => shell(d, { sel: 3 });
  const lbOn = h => h.replace('<div class="lb"', '<div class="lb on"').replace('data-lbp="0" hidden', 'data-lbp="0"');
  const withPop = (pop, extra = '') => bgFor().replace(/<\/div>$/, pop + extra + '</div>');
  const notifWithLb = (on) => { const base = withPop(notifPop(d), strip(D.lightboxes())); return on ? lbOn(base) : base; };
  const map = {
    grid, hover: hov, states: statesBoard(d), full: fullScreen(d),
    notif: notifWithLb(false), lightbox: notifWithLb(true),
    playback: withPop(playPop(d)), add: withPop(addPop(d)), settings: withPop(settingsPop(d)),
    schedule: withPop(schedPop(d)), about: withPop(aboutPop(d)), update: withPop(updatePop(d)), mobile: mobile(d),
  };
  return SCREENS.map(([k, vi, en], i) => `<section class="screen ${i === 0 ? 'on' : ''}" id="s-${k}" data-screen="${k}"><p class="cap">${CAPS[k][d]}</p><div class="canvas">${map[k]}</div></section>`).join('\n');
}
module.exports = { screens, SCREENS };
