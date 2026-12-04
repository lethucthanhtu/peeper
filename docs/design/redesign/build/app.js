/* Inline behaviour for the mockups. State lives in the URL hash so a view can be linked: #screen=grid&theme=dark&accent=teal&lang=en */
(function () {
  var html = document.documentElement;
  var KEYS = ['screen', 'theme', 'accent', 'lang'];
  var state = { screen: 'grid', theme: html.dataset.defTheme, accent: html.dataset.defAccent, lang: 'vi' };
  var ACCENTS = ['blue', 'teal', 'violet', 'coral', 'amber', 'rose'];
  (location.hash || '').replace(/^#/, '').split('&').forEach(function (kv) {
    var p = kv.split('='); if (KEYS.indexOf(p[0]) >= 0 && p[1]) state[p[0]] = decodeURIComponent(p[1]);
  });
  if (/embed=1/.test(location.hash)) html.classList.add('embed');
  var $ = function (s, r) { return (r || document).querySelector(s); };
  var $$ = function (s, r) { return Array.prototype.slice.call((r || document).querySelectorAll(s)); };

  function fit() {
    var s = Math.min(1, (window.innerWidth - 32) / 1280);
    html.style.setProperty('--s', s.toFixed(4));
  }
  function icon(n) { return '<svg class="i sm"><use href="#i-' + n + '"/></svg>'; }

  function apply() {
    html.dataset.theme = state.theme; html.dataset.accent = state.accent; html.lang = state.lang;
    $$('.t').forEach(function (e) { e.textContent = e.dataset[state.lang] || e.dataset.vi; });
    $$('[data-vi-label]').forEach(function (e) {
      var v = e.getAttribute('data-' + state.lang + '-label'); e.setAttribute('aria-label', v);
      if (e.hasAttribute('title')) e.setAttribute('title', v);
    });
    $$('.stagebar [data-theme-set]').forEach(function (b) { b.classList.toggle('on', b.dataset.themeSet === state.theme); b.setAttribute('aria-pressed', b.dataset.themeSet === state.theme); });
    $$('.stagebar [data-lang-set]').forEach(function (b) { b.classList.toggle('on', b.dataset.langSet === state.lang); b.setAttribute('aria-pressed', b.dataset.langSet === state.lang); });
    $$('[data-accent-set]').forEach(function (b) { var on = b.dataset.accentSet === state.accent; if (b.closest('.stagebar')) b.setAttribute('aria-pressed', on); else b.setAttribute('aria-checked', on); });
    $$('.screen').forEach(function (s) { s.classList.toggle('on', s.dataset.screen === state.screen); });
    $$('.stagebar [data-tab]').forEach(function (b) { b.classList.toggle('on', b.dataset.tab === state.screen); if (b.dataset.tab === state.screen) b.setAttribute('aria-current', 'page'); else b.removeAttribute('aria-current'); });
    var h = '#' + KEYS.map(function (k) { return k + '=' + encodeURIComponent(state[k]); }).join('&') + (html.classList.contains('embed') ? '&embed=1' : '');
    history.replaceState(null, '', h);
    $$('.stagebar a.dir').forEach(function (a) { a.href = a.dataset.file + '#' + KEYS.map(function (k) { return k + '=' + encodeURIComponent(state[k]); }).join('&').replace(/accent=[a-z]+&/, ''); });
    document.title = 'Peeper redesign - ' + html.dataset.dirName + ' - ' + state.screen;
  }
  function resetScreen(sc) {
    var root = $('#s-' + sc); if (!root) return;
    var add = $('[data-add]', root); if (add) step(add, 1);
    var u = $('[data-upd]', root); if (u) updState(u, 'ready');
    if (sc === 'notif') { $$('.lb', root).forEach(function (l) { l.classList.remove('on'); }); }
    if (sc === 'lightbox') { openLb(root, 0); }
    if (sc === 'settings') secSel(root, 'appearance');
  }
  function go(sc) { state.screen = sc; resetScreen(sc); apply(); window.scrollTo(0, 0); }

  function step(add, n) {
    add.dataset.step = n;
    $$('.addp,.addf', add).forEach(function (e) { e.classList.toggle('on', +e.dataset.step === n); });
    $$('.steps li', add).forEach(function (li, i) {
      li.className = i + 1 === n ? 'cur' : i + 1 < n ? 'done' : '';
      var sn = $('.sn', li); if (sn) sn.innerHTML = i + 1 < n ? icon('check') : String(i + 1);
    });
  }
  function updState(u, st) { $$('.updp,.updf', u).forEach(function (e) { e.classList.toggle('on', e.dataset.state === st); }); }
  function secSel(root, k) {
    $$('[data-sec-btn]', root).forEach(function (b) { var on = b.dataset.secBtn === k; b.classList.toggle('on', on); b.setAttribute('aria-selected', on); });
    $$('[data-sec]', root).forEach(function (s) { s.classList.toggle('on', s.dataset.sec === k); });
    var pane = $('.spane', root); if (pane) pane.scrollTop = 0;
  }
  function openLb(root, n) {
    var lb = $('.lb', root); if (!lb) return;
    lb.classList.add('on');
    $$('.lbi', lb).forEach(function (e) { e.hidden = +e.dataset.lbp !== n; });
    lb.dataset.cur = n;
  }
  function navLb(root, d) {
    var lb = $('.lb', root); if (!lb) return;
    var ids = $$('.lbi', lb).map(function (e) { return +e.dataset.lbp; }), cur = +(lb.dataset.cur || 0);
    var i = ids.indexOf(cur); if (i < 0) i = 0;
    openLb(root, ids[(i + d + ids.length) % ids.length]);
  }
  function closeLb(root) { var lb = $('.lb', root); if (lb) lb.classList.remove('on'); if (state.screen === 'lightbox') go('notif'); }
  function curRoot() { return $('#s-' + state.screen); }

  document.addEventListener('click', function (ev) {
    var t = ev.target, root = t.closest('.screen');
    var q = function (s) { return t.closest(s); };
    var e;
    if ((e = q('[data-theme-set]'))) { state.theme = e.dataset.themeSet; return apply(); }
    if ((e = q('[data-lang-set]'))) { state.lang = e.dataset.langSet; return apply(); }
    if ((e = q('[data-accent-set]'))) { state.accent = e.dataset.accentSet; return apply(); }
    if ((e = q('[data-tab]'))) { return go(e.dataset.tab); }
    if (!root) return;
    if ((e = q('[data-lb-close]'))) { return closeLb(root); }
    if ((e = q('[data-lb-nav]'))) { return navLb(root, +e.dataset.lbNav); }
    if (q('.lb') && !q('.lbi') && !q('.nav') && !q('.x')) { return closeLb(root); }
    if ((e = q('[data-lb-open]'))) { ev.stopPropagation(); return openLb(root, +e.dataset.lbOpen); }
    if ((e = q('[data-lb]'))) { return openLb(root, +e.dataset.lb); }
    if ((e = q('[data-sec-btn]'))) { return secSel(root, e.dataset.secBtn); }
    var add = q('[data-add]');
    if (add && (e = q('.js-next'))) { return step(add, Math.min(3, +add.dataset.step + 1)); }
    if (add && (e = q('.js-prev'))) { return step(add, Math.max(1, +add.dataset.step - 1)); }
    if (add && q('.js-close')) { return go('grid'); }
    if (add && (e = q('.opt'))) { $$('.opt', add).forEach(function (o) { o.classList.toggle('on', o === e); o.setAttribute('aria-checked', o === e); }); return; }
    if ((e = q('[data-upd-start]'))) { return updState(q('[data-upd]'), 'down'); }
    if ((e = q('.sw'))) { e.classList.toggle('on'); e.setAttribute('aria-checked', e.classList.contains('on')); return; }
    if ((e = q('.seg button'))) { $$('button', e.parentNode).forEach(function (b) { b.classList.toggle('on', b === e); b.setAttribute('aria-checked', b === e); }); return; }
    if ((e = q('[data-go]'))) { return go(e.dataset.go); }
  });
  document.addEventListener('keydown', function (ev) {
    var root = curRoot(); if (!root) return;
    var lb = $('.lb.on', root);
    if (ev.key === 'Escape') { if (lb) closeLb(root); else if (state.screen !== 'grid') go('grid'); }
    if (lb && ev.key === 'ArrowRight') navLb(root, 1);
    if (lb && ev.key === 'ArrowLeft') navLb(root, -1);
    if ((ev.key === 'Enter' || ev.key === ' ') && ev.target.matches && ev.target.matches('[data-lb]')) { ev.preventDefault(); openLb(root, +ev.target.dataset.lb); }
  });
  window.addEventListener('resize', fit);
  fit(); apply(); resetScreen(state.screen);
})();
