// Dialog bodies shared by the three directions. Each direction wraps them in its own popup chrome and CSS.
const L = require('./lib');
const { T, A, I, scene, sceneWithPerson, CAMS, cam, camName, sw, seg, btn, slider, row, field, accentPicker, MARK } = L;

// ---------------------------------------------------------------- settings
const secHead = (vi, en, sub) => `<div class="sechd"><h3>${T(vi, en)}</h3>${sub ? `<p>${sub}</p>` : ''}</div>`;
const gp = (...rows) => `<div class="gp">${rows.join('')}</div>`;

function settingsSections() {
  const mini = `<div class="prev" aria-hidden="true">
      <div class="pv-tile">${scene('living')}<span class="pv-sel"></span></div>
      <div class="pv-ui"><button class="btn pri sm">${T('Lưu', 'Save')}</button><button class="btn sec sm">${T('Huỷ', 'Cancel')}</button><span class="chip on">${I('check')}${T('Đã chọn', 'Selected')}</span>${sw(true)}</div>
      <div class="pv-note">${T('Xem trước: nút chính, ô đang chọn, công tắc', 'Preview: primary button, selected tile, switch')}</div>
    </div>`;
  return [
    { k: 'appearance', icon: 'sun', vi: 'Giao diện', en: 'Appearance', html:
      secHead('Giao diện', 'Appearance') +
      gp(
        row(T('Chủ đề', 'Theme'), T('Theo hệ thống khi bạn chọn tự động.', 'Follows the system when set to automatic.'), seg([`${I('sun')}${T('Sáng', 'Light')}`, `${I('moon')}${T('Tối', 'Dark')}`, T('Tự động', 'Auto')], 0, 'theme-seg')),
        `<div class="rw col"><div class="rt"><div class="r1">${T('Màu nhấn', 'Accent colour')}</div><div class="r2">${T('Dùng cho nút chính, ô đang chọn và công tắc. Mọi màu đều đạt độ tương phản AA ở cả hai chủ đề.', 'Used for the main button, the selected tile and switches. Every colour meets AA contrast in both themes.')}</div></div>${accentPicker({ labels: true })}${mini}</div>`,
        row(T('Ngôn ngữ', 'Language'), '', seg(['Tiếng Việt', 'English'], 0, 'lang-seg')),
        row(T('Cỡ chữ', 'Text size'), T('Áp dụng cho toàn bộ ứng dụng.', 'Applies across the whole app.'), `<div class="rc">${slider(40)}<span class="num hint">110%</span></div>`),
        row(T('Lưới khi mở ứng dụng', 'Grid on start'), '', seg(['1', '4', '9', '16'], 2)),
        row(T('Hiện tên camera trên khung hình', 'Show camera names on tiles'), '', sw(true)),
        row(T('Mở thanh bên khi khởi động', 'Open the sidebar on start'), '', sw(true)),
      ) },
    { k: 'storage', icon: 'disk', vi: 'Lưu trữ', en: 'Storage', html:
      secHead('Lưu trữ', 'Storage') +
      gp(
        `<div class="rw col"><div class="rt"><div class="r1">${T('Đã dùng 16,4 GB trong 120 GB', 'Using 16.4 GB of 120 GB')}</div></div>
          <div class="stack" role="img" ${A('Ảnh 1,2 GB, clip 15,2 GB, trống 103,6 GB', 'Photos 1.2 GB, clips 15.2 GB, free 103.6 GB')}><i class="s1" style="width:5%"></i><i class="s2" style="width:44%"></i></div>
          <div class="legend"><span><b class="k1"></b>${T('Ảnh', 'Photos')} 1,2 GB</span><span><b class="k2"></b>${T('Clip và bản ghi', 'Clips and recordings')} 15,2 GB</span><span><b class="k3"></b>${T('Còn trống', 'Free')} 103,6 GB</span></div></div>`,
        row(T('Thư mục lưu', 'Save folder'), `<span class="mono">E:\\Applications\\Peeper\\data\\media</span>`, btn(T('Đổi thư mục', 'Change folder'), 'sec', 'folder')),
        row(T('Giữ bản ghi trong', 'Keep recordings for'), T('Bản ghi cũ hơn sẽ tự xoá.', 'Older recordings are deleted automatically.'), seg([T('7 ngày', '7 days'), T('14 ngày', '14 days'), T('30 ngày', '30 days')], 1)),
        row(T('Tự xoá bản cũ khi đầy ổ đĩa', 'Delete oldest when the disk is full'), '', sw(true)),
        row(T('Dọn dẹp ngay', 'Clean up now'), T('Xoá bản ghi quá hạn, giải phóng khoảng 2,1 GB.', 'Deletes expired recordings, frees about 2.1 GB.'), btn(T('Dọn dẹp', 'Clean up'), 'sec', 'trash')),
      ) },
    { k: 'notifications', icon: 'bell', vi: 'Thông báo', en: 'Notifications', html:
      secHead('Thông báo', 'Notifications') +
      gp(
        row(T('Thông báo trên Windows', 'Windows notifications'), T('Hiện kèm ảnh chụp khi có sự kiện.', 'Shown with a snapshot when an event happens.'), sw(true)),
        row(T('Phát hiện người', 'Person detected'), '', sw(true)),
        row(T('Phát hiện chuyển động', 'Motion detected'), '', sw(false)),
        row(T('Camera ngoại tuyến', 'Camera offline'), '', sw(true)),
        row(T('Pin yếu (dưới 20%)', 'Low battery (below 20%)'), '', sw(true)),
        row(T('Không làm phiền', 'Do not disturb'), T('Chỉ ghi sự kiện, không bật thông báo.', 'Events are recorded, no notification is shown.'), `<span class="tm"><span class="fi mono sm"><span>22:00</span></span>${I('a-right')}<span class="fi mono sm"><span>06:30</span></span></span>${sw(true)}`),
        row(T('Lịch thiết phòng', 'Defence schedule'), T('Chỉ xem. Chỉnh trên ứng dụng của hãng.', 'Read only. Edit it in the vendor app.'), btn(T('Xem lịch', 'View schedule'), 'ghost', 'calendar')),
      ) },
    { k: 'gamepad', icon: 'gamepad', vi: 'Tay cầm', en: 'Gamepad', html:
      secHead('Tay cầm', 'Gamepad') +
      gp(
        `<div class="rw"><div class="rt"><div class="r1"><span class="dot ok"></span> Xbox Wireless Controller</div><div class="r2">${T('Đã kết nối qua Bluetooth. Pin 80%.', 'Connected over Bluetooth. Battery 80%.')}</div></div><div class="rc">${btn(T('Kiểm tra nút', 'Test buttons'), 'sec', 'gamepad')}</div></div>`,
        `<div class="map">${[['Cần trái', 'Left stick', 'Xoay camera', 'Pan and tilt'], ['LT / RT', 'LT / RT', 'Thu nhỏ / phóng to', 'Zoom out / in'], ['A', 'A', 'Chụp ảnh', 'Snapshot'], ['B', 'B', 'Về vị trí 1', 'Go to position 1'], ['Y', 'Y', 'Ghi hình', 'Record'], ['Nút chéo', 'D-pad', 'Chọn camera', 'Select camera']].map(([a, b, c, d]) => `<div class="mp"><kbd>${T(a, b)}</kbd><span>${T(c, d)}</span></div>`).join('')}</div>`,
        row(T('Độ nhạy cần gạt', 'Stick sensitivity'), '', slider(60)),
        row(T('Vùng chết', 'Dead zone'), T('Bỏ qua rung nhẹ khi cần ở giữa.', 'Ignores small jitter when the stick is centred.'), slider(25)),
      ) },
    { k: 'detect', icon: 'cpu', vi: 'Nhận diện cục bộ', en: 'Local detection', html:
      secHead('Nhận diện cục bộ', 'Local detection', `${I('lock')} ${T('Hình ảnh được xử lý ngay trên máy này và không gửi đi đâu.', 'Frames are processed on this computer and never leave it.')}`) +
      gp(
        row(T('Bật nhận diện cục bộ', 'Turn on local detection'), T('Dùng cho camera không tự phát hiện được.', 'For cameras that cannot detect on their own.'), sw(true)),
        row(T('Mô hình', 'Model'), T('YOLOX-nano, đã cài đặt (3,6 MB).', 'YOLOX-nano, installed (3.6 MB).'), `<span class="chip">${I('check')}${T('Sẵn sàng', 'Ready')}</span>`),
        row(T('Nhận diện', 'Detect'), '', `<span class="chip on">${I('user')}${T('Người', 'People')}</span><span class="chip">${I('box')}${T('Xe', 'Vehicles')}</span><span class="chip">${I('heart')}${T('Thú cưng', 'Pets')}</span>`),
        row(T('Ngưỡng tin cậy', 'Confidence threshold'), T('Cao hơn thì ít báo nhầm nhưng dễ bỏ sót.', 'Higher means fewer false alarms but more misses.'), `${slider(60)}<span class="num hint">60%</span>`),
        row(T('Số khung hình phân tích mỗi giây', 'Frames analysed per second'), T('Mức 2 dùng khoảng 4% CPU.', 'Level 2 uses about 4% of the CPU.'), seg(['1', '2', '5'], 1)),
        row(T('Vùng phát hiện', 'Detection area'), T('Chỉ báo khi người xuất hiện trong vùng đã vẽ.', 'Only alerts when someone enters the drawn area.'), btn(T('Vẽ vùng', 'Draw area'), 'sec', 'scan')),
      ) },
    { k: 'startup', icon: 'power', vi: 'Khởi động và cập nhật', en: 'Start-up and updates', html:
      secHead('Khởi động và cập nhật', 'Start-up and updates') +
      gp(
        row(T('Chạy Peeper khi đăng nhập Windows', 'Run Peeper when you sign in to Windows'), T('Mở thu nhỏ ở khay hệ thống.', 'Starts minimised in the system tray.'), sw(true)),
        row(T('Thu nhỏ xuống khay thay vì thoát', 'Minimise to tray instead of quitting'), '', sw(true)),
        row(T('Mở lại các camera đang xem', 'Reopen the cameras you were watching'), '', sw(true)),
        row(T('Kiểm tra cập nhật', 'Check for updates'), T('Phiên bản hiện tại 0.2.0. Lần kiểm tra gần nhất: hôm nay 08:12.', 'Current version 0.2.0. Last checked today at 08:12.'), `${seg([T('Tự động', 'Automatic'), T('Hằng tuần', 'Weekly'), T('Tắt', 'Off')], 0)}${btn(T('Kiểm tra ngay', 'Check now'), 'sec', 'refresh')}`),
      ) },
    { k: 'advanced', icon: 'sliders', vi: 'Nâng cao', en: 'Advanced', html:
      secHead('Nâng cao', 'Advanced') +
      gp(
        row(T('Giao thức luồng RTSP', 'RTSP transport'), T('TCP ổn định hơn trên Wi-Fi yếu.', 'TCP is steadier on weak Wi-Fi.'), seg(['TCP', 'UDP', T('Tự động', 'Auto')], 0)),
        row(T('Bộ đệm hình', 'Video buffer'), T('Thấp hơn thì ít trễ nhưng dễ giật.', 'Lower means less delay but more stutter.'), `${slider(30)}<span class="num hint mono">300 ms</span>`),
        row(T('Giải mã bằng phần cứng', 'Hardware decoding'), '', sw(true)),
        row(T('Cầu nối', 'Bridges'), T('2 cầu nối đang chạy: EZVIZ, Imou.', '2 bridges running: EZVIZ, Imou.'), btn(T('Quản lý', 'Manage'), 'sec', 'link')),
        row(T('Nhật ký và chẩn đoán', 'Logs and diagnostics'), T('Xuất gói chẩn đoán đã ẩn mật khẩu và số seri.', 'Exports a bundle with passwords and serials removed.'), `${btn(T('Mở thư mục', 'Open folder'), 'sec', 'folder')}${btn(T('Xuất', 'Export'), 'sec', 'download')}`),
        row(T('Đặt lại cài đặt', 'Reset settings'), T('Giữ lại camera và bản ghi.', 'Keeps your cameras and recordings.'), btn(T('Đặt lại', 'Reset'), 'dng')),
      ) },
  ];
}

// ---------------------------------------------------------------- notification events + cards
const KIND = {
  person: { icon: 'user', vi: 'Phát hiện người', en: 'Person detected' },
  motion: { icon: 'motion', vi: 'Phát hiện chuyển động', en: 'Motion detected' },
  offline: { icon: 'alert', vi: 'Camera ngoại tuyến', en: 'Camera offline' },
  battery: { icon: 'battery', vi: 'Pin yếu: còn 18%', en: 'Low battery: 18% left' },
  sched: { icon: 'repeat', vi: 'Đã chuyển về Vị trí 1 theo lịch', en: 'Moved to position 1 by schedule' },
};
const EVENTS = [
  { c: 3, k: 'person', ago: ['2 phút trước', '2 min ago'], tm: '14:30', day: 0, unread: true, pic: { x: 80, y: 48, s: 1.25, box: [40, 22, 18, 62] } },
  { c: 2, k: 'person', ago: ['14 phút trước', '14 min ago'], tm: '14:18', day: 0, unread: true, pic: { x: 52, y: 48, s: 1.1, box: [36, 30, 15, 52] } },
  { c: 4, k: 'battery', ago: ['41 phút trước', '41 min ago'], tm: '13:51', day: 0 },
  { c: 7, k: 'motion', ago: ['2 giờ trước', '2 h ago'], tm: '12:04', day: 0, pic: { box: [58, 40, 20, 34], noPerson: true } },
  { c: 1, k: 'sched', ago: ['07:00', '07:00'], tm: '07:00', day: 0 },
  { c: 6, k: 'offline', ago: ['21:42', '21:42'], tm: '21:42', day: 1 },
  { c: 3, k: 'person', ago: ['19:05', '19:05'], tm: '19:05', day: 1, pic: { x: 78, y: 50, s: 1.2, box: [38, 24, 18, 60] } },
];
const eventPic = (e, o = {}) => {
  const c = cam(e.c);
  const svg = e.pic.noPerson ? scene(c.scene) : sceneWithPerson(c.scene, e.pic.x, e.pic.y, e.pic.s);
  const [bx, by, bw, bh] = e.pic.box;
  return `<div class="pic" ${o.lb !== undefined ? `data-lb="${o.lb}" role="button" tabindex="0" ${A('Xem ảnh lớn', 'View large picture')}` : ''}>${svg}<div class="box ${e.k === 'person' ? 'hot' : ''}" style="left:${bx}%;top:${by}%;width:${bw}%;height:${bh}%"></div><span class="tm">${e.tm}</span>${o.lb !== undefined ? `<span class="zoomhint">${I('expand')}</span>` : ''}</div>`;
};
function ncard(e, i, o = {}) {
  const c = cam(e.c), k = KIND[e.k];
  const lbIndex = e.pic ? o.lbMap.indexOf(i) : undefined;
  return `<article class="nc ${e.unread ? 'unread' : ''} ${e.pic ? 'withpic' : 'nopic'}" tabindex="0" data-go="playback">
    ${e.pic ? eventPic(e, { lb: lbIndex }) : `<div class="nic">${I(k.icon, 'lg')}</div>`}
    <div class="nbody">
      <div class="nh"><span class="nk ${e.k === 'person' ? 'k-p' : e.k === 'offline' || e.k === 'battery' ? 'k-w' : ''}">${I(k.icon)}${T(k.vi, k.en)}</span><span class="ntime num">${T(e.ago[0], e.ago[1])}</span></div>
      <div class="nc-cam">${camName(c)}</div>
      <div class="nact">${e.pic ? `<button class="btn sec sm" data-lb-open="${lbIndex}">${I('eye')}${T('Xem ảnh', 'View picture')}</button><button class="btn ghost sm" data-go="playback">${I('play')}${T('Xem lại', 'Play back')}</button>` : e.k === 'sched' ? `<button class="btn ghost sm" data-go="schedule">${I('calendar')}${T('Mở lịch', 'Open schedule')}</button>` : `<button class="btn ghost sm">${I('refresh')}${T('Kết nối lại', 'Reconnect')}</button>`}</div>
    </div>${e.unread ? '<span class="udot" aria-hidden="true"></span>' : ''}
  </article>`;
}
function notifList(o = {}) {
  const lbMap = EVENTS.map((e, i) => (e.pic ? i : -1)).filter(i => i >= 0);
  const g = day => EVENTS.map((e, i) => (e.day === day ? ncard(e, i, { lbMap }) : '')).join('');
  return `<div class="nlist">
    <div class="nday">${T('Hôm nay', 'Today')}</div>${g(0)}
    <div class="nday">${T('Hôm qua', 'Yesterday')}</div>${g(1)}
  </div>`;
}
const notifFilters = () => `<div class="nfil"><span class="chip on">${T('Tất cả', 'All')} 7</span><span class="chip">${I('user')}${T('Người', 'People')}</span><span class="chip">${I('motion')}${T('Chuyển động', 'Motion')}</span><span class="chip">${I('alert')}${T('Hệ thống', 'System')}</span></div>`;
function lightboxes() {
  const idx = EVENTS.map((e, i) => (e.pic ? i : -1)).filter(i => i >= 0);
  return `<div class="lb" id="lb" role="dialog" aria-modal="true" ${A('Xem ảnh lớn', 'Large picture')}>
    <button class="x" data-lb-close ${A('Đóng', 'Close')}>${I('close', 'lg')}</button>
    <button class="nav l" data-lb-nav="-1" ${A('Ảnh trước', 'Previous')}>${I('chev-l', 'lg')}</button>
    <button class="nav r" data-lb-nav="1" ${A('Ảnh sau', 'Next')}>${I('chev-r', 'lg')}</button>
    ${idx.map((ei, n) => { const e = EVENTS[ei], c = cam(e.c), k = KIND[e.k]; return `<div class="lbi" data-lbp="${n}" hidden>${eventPic(e)}<div class="cpt"><div><div class="lt1">${camName(c)} <span class="num">· ${e.tm}</span></div><div class="lt2">${T(k.vi, k.en)}</div></div><span class="sp"></span><button class="btn sec" ${A('Lưu ảnh', 'Save picture')}>${I('download')}${T('Lưu ảnh', 'Save picture')}</button><button class="btn pri" data-go="playback">${I('play')}${T('Xem lại', 'Play back')}</button></div></div>`; }).join('')}
  </div>`;
}

// ---------------------------------------------------------------- playback
function ticks() { return [0, 4, 8, 12, 16, 20].map(h => `<span class="tk" style="left:${h / 24 * 100}%">${String(h).padStart(2, '0')}:00</span>`).join(''); }
function timeline(o = {}) {
  const seg = [[0, 9.5], [10, 15.2], [15.6, 19.4], [20, 23.2]];
  const evs = [[7.1, 'm'], [8.6, 'm'], [12.07, 'm'], [14.3, 'p'], [14.5, 'p'], [19.1, 'p'], [21.7, 'p']];
  const pos = 14.5 / 24 * 100;
  return `<div class="tl" ${A('Dòng thời gian trong ngày', 'Timeline of the day')}>${ticks()}
    ${seg.map(([a, b]) => `<i class="seg-r" style="left:${a / 24 * 100}%;width:${(b - a) / 24 * 100}%"></i>`).join('')}
    ${o.clip ? `<i class="sel2" style="left:${14.1 / 24 * 100}%;width:${0.9 / 24 * 100}%"></i>` : ''}
    ${evs.map(([h, t]) => `<i class="ev ${t}" style="left:${h / 24 * 100}%"></i>`).join('')}
    <i class="ph2" style="left:${pos}%"></i></div>`;
}
function playbackBody() {
  const e = EVENTS[0];
  return `<div class="pbk">
    <div class="pvid"><div class="pic wide">${sceneWithPerson('porch', 80, 48, 1.25)}<div class="box hot" style="left:40%;top:22%;width:18%;height:62%"></div><span class="tm">14:30:12</span></div></div>
    <div class="pctl">
      <button class="ib ibs" ${A('Lùi 10 giây', 'Back 10 seconds')}>${I('chev-l')}</button><button class="btn pri round" ${A('Tạm dừng', 'Pause')}>${I('pause')}</button><button class="ib ibs" ${A('Tới 10 giây', 'Forward 10 seconds')}>${I('chev-r')}</button>
      <span class="mono tcur">14:30:12</span>
      <span class="sp"></span>
      ${seg(['0,5×', '1×', '2×', '4×'], 1)}
      <button class="btn sec sm">${I('snap')}${T('Chụp ảnh', 'Snapshot')}</button><button class="btn sec sm">${I('scissors')}${T('Cắt clip', 'Clip')}</button>
    </div>
    ${timeline({ clip: true })}
    <div class="pjump"><span class="hint">${T('Nhảy tới sự kiện', 'Jump to event')}</span><span class="chip on mono">${I('user')}14:30</span><span class="chip mono">${I('user')}14:18</span><span class="chip mono">${I('motion')}12:04</span><span class="chip mono">${I('user')}19:05</span><span class="sp"></span><span class="legend"><span><b class="k2"></b>${T('Có bản ghi', 'Recorded')}</span><span><b class="kp"></b>${T('Người', 'Person')}</span><span><b class="km"></b>${T('Chuyển động', 'Motion')}</span></span></div>
  </div>`;
}

// ---------------------------------------------------------------- add camera (3 steps)
function addStep(n) {
  if (n === 1) return `<div class="ac">
    <p class="lead">${T('Chọn cách thêm camera. Peeper không cần tài khoản và không gửi gì ra ngoài mạng nhà bạn.', 'Choose how to add a camera. Peeper needs no account and sends nothing outside your home network.')}</p>
    <div class="opts">
      <button class="opt on">${I('search', 'lg')}<b>${T('Tìm trong mạng nhà', 'Scan my network')}</b><span>${T('Tự tìm camera đang bật trong cùng Wi-Fi.', 'Finds cameras on the same Wi-Fi.')}</span><em class="chip">${T('Nên dùng', 'Recommended')}</em></button>
      <button class="opt">${I('keyboard', 'lg')}<b>${T('Nhập thủ công', 'Enter manually')}</b><span>${T('Điền địa chỉ IP hoặc đường dẫn RTSP.', 'Type the IP address or RTSP URL.')}</span></button>
      <button class="opt">${I('link', 'lg')}<b>${T('Qua cầu nối hãng', 'Through a vendor bridge')}</b><span>${T('EZVIZ, Imou và các camera chỉ dùng đám mây.', 'EZVIZ, Imou and cloud-only cameras.')}</span></button>
      <button class="opt">${I('download', 'lg')}<b>${T('Nhập từ tệp', 'Import from file')}</b><span>${T('Từ bản sao lưu Peeper hoặc tệp CSV.', 'From a Peeper backup or a CSV file.')}</span></button>
    </div></div>`;
  if (n === 2) return `<div class="ac">
    <div class="found"><div class="fh2"><b>${T('Tìm thấy 3 camera', 'Found 3 cameras')}</b><span class="hint">${T('Chọn camera bạn muốn thêm', 'Pick the camera you want to add')}</span></div>
      ${[['Camera hiên', 'Hikvision DS-2CD', '192.168.1.42', true], ['IPC-C22', 'Imou Ranger', '192.168.1.57', false], ['H8c 7QX', 'EZVIZ H8c', '192.168.1.63', false]].map(([n2, m, ip, on]) => `<div class="fr ${on ? 'on' : ''}"><span class="rad ${on ? 'on' : ''}"></span><div class="fm"><b>${n2}</b><span>${m}</span></div><span class="mono ip">${ip}</span><span class="chip">${I('wifi')}${on ? T('Mạnh', 'Strong') : T('Khá', 'Good')}</span></div>`).join('')}
    </div>
    <div class="two">${field(T('Tên đăng nhập', 'Username'), 'admin', { icon: 'user' })}${field(T('Mật khẩu', 'Password'), '••••••••', { icon: 'lock', cls: '', trail: `<button class="ib ibs" ${A('Hiện mật khẩu', 'Show password')}>${I('eye')}</button>` })}</div>
    <div class="two">${field(T('Mã xác minh', 'Verification code'), 'ABCDEF', { mono: true, hint: T('In trên nhãn dưới thân camera.', 'Printed on the label under the camera.') })}${field(T('Cổng RTSP', 'RTSP port'), '554', { mono: true })}</div></div>`;
  return `<div class="ac">
    <div class="okbox">${I('check', 'lg')}<div><b>${T('Kết nối thành công', 'Connected successfully')}</b><span>${T('1080p, 15 khung hình/giây, có âm thanh hai chiều.', '1080p, 15 fps, two-way audio.')}</span></div></div>
    <div class="fin"><div class="pic">${scene('porch')}<span class="tm">LIVE</span></div>
      <div class="finf">${field(T('Tên camera', 'Camera name'), 'Camera hiên', { cls: '' })}${field(T('Nhóm', 'Group'), T('Ngoài trời', 'Outdoor'), { icon: 'folder', trail: I('chev-d') })}
        <div class="rw tight"><div class="rt"><div class="r1">${T('Camera chạy bằng pin', 'Battery-powered camera')}</div><div class="r2">${T('Đánh thức khi cần để tiết kiệm pin.', 'Wakes only when needed to save battery.')}</div></div>${sw(false)}</div>
        <div class="rw tight"><div class="rt"><div class="r1">${T('Nhận diện cục bộ', 'Local detection')}</div></div>${sw(true)}</div></div></div></div>`;
}
const addTitles = [['Chọn cách thêm', 'Choose method'], ['Kết nối', 'Connect'], ['Hoàn tất', 'Finish']];
const stepper = n => `<ol class="steps" ${A('Các bước', 'Steps')}>${addTitles.map(([vi, en], i) => `<li class="${i + 1 === n ? 'cur' : i + 1 < n ? 'done' : ''}"><span class="sn">${i + 1 < n ? I('check', 'sm') : i + 1}</span>${T(vi, en)}</li>`).join('')}</ol>`;
const addFoot = n => `<span class="hint">${n === 1 ? T('Bước 1 trên 3', 'Step 1 of 3') : n === 2 ? T('Bước 2 trên 3', 'Step 2 of 3') : T('Bước 3 trên 3', 'Step 3 of 3')}</span><span class="sp"></span>${n > 1 ? btn(T('Quay lại', 'Back'), 'sec', '', 'js-prev') : btn(T('Huỷ', 'Cancel'), 'sec', '', 'js-close')}${n < 3 ? btn(T('Tiếp tục', 'Continue'), 'pri', '', 'js-next') : btn(T('Thêm camera', 'Add camera'), 'pri', 'plus', 'js-close')}`;

// ---------------------------------------------------------------- preset schedule editor (new feature)
const DAYS = [['T2', 'Mo'], ['T3', 'Tu'], ['T4', 'We'], ['T5', 'Th'], ['T6', 'Fr'], ['T7', 'Sa'], ['CN', 'Su']];
const days = on => `<span class="days" role="group" ${A('Ngày trong tuần', 'Days of the week')}>${DAYS.map(([v, e], i) => `<button class="day ${on.includes(i) ? 'on' : ''}" aria-pressed="${on.includes(i)}">${T(v, e)}</button>`).join('')}</span>`;
function schedRow(r) {
  return `<div class="sr ${r.on ? '' : 'off'} ${r.warn ? 'warnrow' : ''}">
    ${sw(r.on, `Bật lịch ${r.t}`)}
    <span class="fi mono time"><span>${r.t}</span>${I('clock', 'sm')}</span>
    ${I('a-right', 'sm')}
    <span class="fi pre"><span class="pn"><b>${r.p}</b> ${T(r.pv, r.pe)}</span>${I('chev-d', 'sm')}</span>
    ${days(r.d)}
    <button class="ib ibs" ${A('Chạy thử', 'Run now')}>${I('play', 'sm')}</button><button class="ib ibs" ${A('Xoá lịch', 'Delete schedule')}>${I('trash', 'sm')}</button>
    ${r.warn ? `<div class="sw-warn">${I('alert', 'sm')}${T('Trùng giờ với một lịch khác vào Thứ Hai đến Thứ Sáu. Lịch ở dưới sẽ được bỏ qua.', 'Overlaps another schedule from Monday to Friday. The lower one is skipped.')}</div>` : ''}
  </div>`;
}
function scheduleBody() {
  const rows = [
    { on: true, t: '07:00', p: 1, pv: 'Cổng', pe: 'Gate', d: [0, 1, 2, 3, 4, 5, 6] },
    { on: true, t: '17:00', p: 3, pv: 'Đường', pe: 'Street', d: [0, 1, 2, 3, 4] },
    { on: true, t: '22:30', p: 2, pv: 'Sân', pe: 'Yard', d: [0, 1, 2, 3, 4, 5, 6], warn: false },
    { on: false, t: '17:00', p: 2, pv: 'Sân', pe: 'Yard', d: [0, 1, 2, 3, 4], warn: true },
  ];
  const strip = `<div class="dstrip" role="img" ${A('Vị trí theo giờ trong ngày', 'Position by hour of the day')}>
      <i class="p1" style="left:0;width:29.2%"></i><i class="p0" style="left:29.2%;width:0"></i><i class="p3" style="left:29.2%;width:41.7%"></i><i class="p1" style="left:70.8%;width:22.9%"></i><i class="p2" style="left:93.7%;width:6.3%"></i>
      ${[0, 6, 12, 18, 24].map(h => `<span class="tk2" style="left:${h / 24 * 100}%">${String(h % 24).padStart(2, '0')}:00</span>`).join('')}</div>
    <div class="legend lg2"><span><b class="lp1"></b>1 ${T('Cổng', 'Gate')}</span><span><b class="lp3"></b>3 ${T('Đường', 'Street')}</span><span><b class="lp2"></b>2 ${T('Sân', 'Yard')}</span></div>`;
  return `<div class="sched">
    <div class="scam">
      <div class="scl">${T('Camera có PTZ', 'PTZ cameras')}</div>
      ${[[3, true, 4], [2, false, 0], [1, false, 2]].map(([id, sel, n]) => { const c = cam(id); return `<div class="sc ${sel ? 'on' : ''}" tabindex="0" role="button"><span class="th">${scene(c.scene)}</span><span class="sn2"><b>${camName(c)}</b><span>${n ? T(`${n} lịch`, `${n} schedules`) : T('Chưa có lịch', 'No schedule')}</span></span>${n ? sw(sel || id === 1, '') : ''}</div>`; }).join('')}
      <div class="scn hint">${I('info', 'sm')} ${T('Camera pin sẽ được đánh thức khi tới giờ, nên có thể tốn pin hơn.', 'Battery cameras are woken at the scheduled time, which uses more battery.')}</div>
    </div>
    <div class="sbody">
      <div class="shead"><div><h3>${camName(cam(3))}</h3><div class="nextrun">${I('clock', 'sm')} ${T('Lần chạy kế tiếp: 17:00 hôm nay, về', 'Next run: 17:00 today, goes to')} <b>3 ${T('Đường', 'Street')}</b></div></div><span class="sp"></span>${T('Bật lịch cho camera này', 'Schedule on for this camera')}${sw(true)}</div>
      ${strip}
      <div class="srs">${rows.map(schedRow).join('')}</div>
      <div class="sadd">${btn(T('Thêm lịch', 'Add schedule'), 'sec', 'plus')}<span class="sp"></span><span class="hint">${I('info', 'sm')}${T('Nếu bạn đang tự xoay camera, lịch chờ 5 phút rồi mới chạy.', 'If you are moving the camera by hand, the schedule waits 5 minutes before running.')}</span></div>
    </div></div>`;
}

// ---------------------------------------------------------------- about + update
function aboutBody() {
  return `<div class="about">
    <div class="ab-mark">${MARK(72)}</div>
    <h2>Peeper</h2>
    <p class="ver">${T('Phiên bản 0.2.0', 'Version 0.2.0')} <span class="chip">${I('check')}${T('Mới nhất', 'Up to date')}</span></p>
    <p class="tag">${T('Xem camera trong nhà bạn. Nhẹ, riêng tư, chạy ngay trên máy.', 'Watch the cameras in your home. Light, private, runs on your computer.')}</p>
    <div class="ab-links"><button class="btn sec sm">${I('refresh')}${T('Kiểm tra cập nhật', 'Check for updates')}</button><button class="btn ghost sm">${I('link')}${T('Ghi chú phát hành', 'Release notes')}</button><button class="btn ghost sm">${I('link')}${T('Giấy phép', 'Licences')}</button></div>
    <div class="credits"><div class="cr1">${T('Xây dựng với', 'Built with')}</div><div class="crl"><span class="chip">egui</span><span class="chip">tract</span><span class="chip">YOLOX-nano</span><span class="chip">FFmpeg</span><span class="chip">Rust</span></div></div>
    <p class="foot hint">© 2026 Peeper. ${T('Mọi hình ảnh ở lại trên máy của bạn.', 'Every picture stays on your computer.')}</p>
  </div>`;
}
function updateBody(state = 'ready') {
  const prog = state === 'down';
  return `<div class="upd">
    <div class="uh">${MARK(44)}<div><h2>${T('Đã có Peeper 0.3.0', 'Peeper 0.3.0 is available')}</h2><p class="hint">${T('Bạn đang dùng 0.2.0. Gói cài đặt 66 MB.', 'You are on 0.2.0. The installer is 66 MB.')}</p></div></div>
    <div class="un"><div class="cr1">${T('Có gì mới', 'What is new')}</div>
      <ul><li>${I('check', 'sm')}${T('Lịch đặt vị trí PTZ theo giờ và theo ngày trong tuần.', 'PTZ position schedules by time and day of the week.')}</li><li>${I('check', 'sm')}${T('Ảnh trong Trung tâm thông báo mở được ở cỡ lớn.', 'Pictures in the Notification Center open full size.')}</li><li>${I('check', 'sm')}${T('Camera pin hiện rõ trạng thái đang được đánh thức.', 'Battery cameras clearly show when they are being woken.')}</li></ul></div>
    ${prog ? `<div class="dl"><div class="dl1"><b>${T('Đang tải xuống', 'Downloading')}</b><span class="num hint">28 / 66 MB · 42%</span></div><div class="pbar"><i style="width:42%"></i></div><div class="hint">${I('shield', 'sm')} ${T('Sẽ kiểm tra SHA-256 trước khi cài đặt.', 'SHA-256 is verified before installing.')}</div></div>` : `<div class="hint">${I('shield', 'sm')} ${T('Gói cài đặt được kiểm tra SHA-256 trước khi chạy.', 'The installer is SHA-256 verified before it runs.')}</div>`}
  </div>`;
}
const updFoot = state => state === 'down' ? `<span class="sp"></span>${btn(T('Huỷ tải', 'Cancel download'), 'sec')}` : `${btn(T('Bỏ qua bản này', 'Skip this version'), 'ghost')}<span class="sp"></span>${btn(T('Để sau', 'Later'), 'sec')}${btn(T('Tải về và cài đặt', 'Download and install'), 'pri', 'download')}`;

module.exports = { settingsSections, notifList, notifFilters, lightboxes, EVENTS, KIND, ncard, eventPic, timeline, playbackBody, addStep, stepper, addFoot, scheduleBody, aboutBody, updateBody, updFoot, secHead, gp };
