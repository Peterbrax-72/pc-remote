(() => {
  'use strict';
  const $ = (s, r = document) => r.querySelector(s);
  const $$ = (s, r = document) => [...r.querySelectorAll(s)];
  const store = {
    get(k, d) { try { const v = localStorage.getItem('pcr.' + k); return v == null ? d : JSON.parse(v); } catch (_) { return d; } },
    set(k, v) { try { localStorage.setItem('pcr.' + k, JSON.stringify(v)); } catch (_) {} },
  };
  const buzz = (ms = 8) => { try { navigator.vibrate && navigator.vibrate(ms); } catch (_) {} };

  const QUALITY = { low: { q: 35, w: 640 }, med: { q: 55, w: 960 }, high: { q: 70, w: 1280 }, ultra: { q: 80, w: 1600 } };
  const settings = Object.assign({ sens: 1.4, natural: true, quality: 'med', fps: 8, pad: false }, store.get('settings', {}));
  const saveSettings = () => store.set('settings', settings);

  // ------------------------------------------------------------ state
  let ws = null, session = null, authed = false, intentional = false, fatal = false;
  let retry = 0, retryTimer = 0, pingTimer = 0, tab = 'touch', monitors = [], viewing = false;

  // ------------------------------------------------------------ ui helpers
  function toast(text, ms = 2200) {
    const t = $('#toast'); t.textContent = text; t.classList.remove('hidden');
    clearTimeout(toast.t); toast.t = setTimeout(() => t.classList.add('hidden'), ms);
  }
  function setMsg(text, info = false) { const m = $('#connectMsg'); m.textContent = text || ''; m.classList.toggle('info', info); }
  function showConnect() { $('#app').classList.add('hidden'); $('#connect').classList.remove('hidden'); $('#reconnect').classList.add('hidden'); }
  function showApp() { $('#connect').classList.add('hidden'); $('#app').classList.remove('hidden'); $('#reconnect').classList.add('hidden'); }
  function askConfirm(text, yes = 'Yes') {
    return new Promise((res) => {
      $('#confirmText').textContent = text; $('#confirmYes').textContent = yes;
      const box = $('#confirm'); box.classList.remove('hidden');
      const done = (v) => { box.classList.add('hidden'); $('#confirmYes').onclick = $('#confirmNo').onclick = null; res(v); };
      $('#confirmYes').onclick = () => done(true); $('#confirmNo').onclick = () => done(false);
    });
  }
  function deviceName() {
    const m = /Android[^;)]*;\s*([^;)]+)/.exec(navigator.userAgent);
    if (m) return m[1].trim().slice(0, 30);
    if (/iPhone/.test(navigator.userAgent)) return 'iPhone';
    return 'Phone browser';
  }
  function normHost(h) {
    h = String(h || '').trim().replace(/^https?:\/\//i, '').replace(/\/.*$/, '');
    if (!h) return '';
    return /:\d+$/.test(h) ? h : h + ':8765';
  }

  // ------------------------------------------------------------ connection
  function send(o) { if (ws && ws.readyState === 1 && authed) ws.send(JSON.stringify(o)); }

  function openSocket(host, cred) {
    clearTimeout(retryTimer);
    closeSocket(true);
    session = { host, cred }; authed = false; fatal = false; intentional = false;
    setMsg('Connecting to ' + host + '…', true);
    let sock;
    try { sock = new WebSocket('ws://' + host + '/ws'); } catch (_) { setMsg('That address is not valid.'); return; }
    ws = sock; sock.binaryType = 'arraybuffer';
    const guard = setTimeout(() => { if (!authed) { try { sock.close(); } catch (_) {} } }, 8000);
    sock.onopen = () => sock.send(JSON.stringify(Object.assign({ t: 'auth', name: deviceName() }, cred)));
    sock.onmessage = (ev) => onMessage(ev, sock);
    sock.onclose = () => { clearTimeout(guard); if (sock === ws) onClosed(); };
    sock.onerror = () => {};
  }
  function closeSocket(silent) {
    if (ws) { const s = ws; ws = null; s.onclose = null; try { s.close(); } catch (_) {} }
    clearInterval(pingTimer); authed = false; viewing = false;
    if (!silent) intentional = true;
  }
  function onClosed() {
    clearInterval(pingTimer);
    const was = authed; authed = false; viewing = false; ws = null;
    if (intentional || fatal) return;
    if (was) {
      $('#reconnect').classList.remove('hidden'); $('#dot').classList.add('off');
      retry++; retryTimer = setTimeout(() => openSocket(session.host, session.cred), Math.min(1000 * 2 ** Math.min(retry, 3), 8000));
    } else {
      showConnect();
      setMsg(`Can't reach ${session ? session.host : 'the PC'}. Same Wi-Fi? Is PC Remote open on the PC?`);
    }
  }
  function fatalError(text) { fatal = true; closeSocket(true); showConnect(); setMsg(text); }

  function onMessage(ev, sock) {
    if (sock !== ws) return;
    if (typeof ev.data !== 'string') { drawFrame(ev.data); return; }
    let m; try { m = JSON.parse(ev.data); } catch (_) { return; }
    switch (m.t) {
      case 'hello': onHello(m); break;
      case 'error':
        if (m.code === 'auth') fatalError('Wrong PIN or code. Check the PC window and try again.');
        else if (m.code === 'rate_limited') fatalError('Too many wrong tries. Wait a minute and try again.');
        else if (m.code === 'reset') fatalError('The PC created a new PIN. Scan the new QR code.');
        else fatalError('Connection refused (' + m.code + ').');
        break;
      case 'stats': renderStats(m); break;
      case 'cursor': setCursor(m.x, m.y); break;
      case 'pong': $('#lat').textContent = Math.max(1, Math.round(performance.now() - m.ts)) + ' ms'; break;
      case 'denied': toast(m.what === 'view' ? 'The PC does not allow screen viewing.' : 'The PC does not allow control.'); break;
      case 'power_result': toast(m.ok ? 'Done' : 'Failed: ' + (m.err || 'unknown error')); break;
    }
  }

  function onHello(m) {
    authed = true; retry = 0; monitors = m.monitors || [];
    $('#hostName').textContent = m.host || 'PC'; $('#dot').classList.remove('off');
    setMsg(''); showApp();
    saveRecent(m.host);
    clearInterval(pingTimer);
    const ping = () => send({ t: 'ping', ts: performance.now() });
    ping(); pingTimer = setInterval(ping, 3000);
    fillMonitors();
    if (tab === 'screen') startView();
    try { navigator.wakeLock && navigator.wakeLock.request('screen').catch(() => {}); } catch (_) {}
  }

  // recent PCs (kept on this phone only)
  function saveRecent(name) {
    if (!session) return;
    let list = store.get('recent', []).filter((r) => r.host !== session.host);
    list.unshift({ host: session.host, name: name || session.host, cred: session.cred });
    store.set('recent', list.slice(0, 4));
  }
  function renderRecent() {
    const list = store.get('recent', []); const box = $('#recent');
    box.classList.toggle('hidden', !list.length); box.innerHTML = '';
    list.forEach((r) => {
      const b = document.createElement('button'); b.type = 'button'; b.className = 'btn';
      const a = document.createElement('span'); a.textContent = r.name;
      const s = document.createElement('small'); s.textContent = r.host;
      b.append(a, s); b.onclick = () => openSocket(r.host, r.cred); box.append(b);
    });
  }

  // ------------------------------------------------------------ connect screen
  function startManual(e) {
    e.preventDefault();
    const host = normHost($('#host').value); const pin = $('#pin').value.trim();
    if (!host) return setMsg('Enter the PC address shown in the PC Remote window.');
    if (!/^\d{6}$/.test(pin)) return setMsg('Enter the 6-digit PIN.');
    openSocket(host, { pin });
  }
  function fromQrText(text) {
    try {
      const u = new URL(text);
      const t = u.searchParams.get('t');
      if (u.host && t) return { host: u.host, cred: { token: t } };
    } catch (_) {}
    return null;
  }

  let scanStream = null, scanRaf = 0;
  async function startScan() {
    if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) {
      return setMsg('Camera is not available here. Type the address and PIN instead.');
    }
    try {
      scanStream = await navigator.mediaDevices.getUserMedia({ video: { facingMode: 'environment' }, audio: false });
    } catch (_) { return setMsg('Camera permission was denied. Type the address and PIN instead.'); }
    const v = $('#video'); v.srcObject = scanStream; await v.play().catch(() => {});
    $('#scanner').classList.remove('hidden'); $('#scanMsg').textContent = 'Point at the QR code on your PC';
    const cv = document.createElement('canvas'); const cx = cv.getContext('2d', { willReadFrequently: true });
    const tick = () => {
      if (!scanStream) return;
      if (v.videoWidth) {
        const w = 480, h = Math.round((v.videoHeight / v.videoWidth) * w);
        cv.width = w; cv.height = h; cx.drawImage(v, 0, 0, w, h);
        const hit = window.jsQR && jsQR(cx.getImageData(0, 0, w, h).data, w, h, { inversionAttempts: 'dontInvert' });
        if (hit && hit.data) {
          const p = fromQrText(hit.data);
          if (p) { stopScan(); buzz(30); $('#host').value = p.host; openSocket(p.host, p.cred); return; }
          $('#scanMsg').textContent = 'That is not a PC Remote code.';
        }
      }
      scanRaf = setTimeout(tick, 110);
    };
    tick();
  }
  function stopScan() {
    clearTimeout(scanRaf); $('#scanner').classList.add('hidden');
    if (scanStream) { scanStream.getTracks().forEach((t) => t.stop()); scanStream = null; }
  }

  // ------------------------------------------------------------ gestures (touchpad + screen)
  function gestures(el, o) {
    const pos = new Map();
    let pdx = 0, pdy = 0, absPos = null, raf = 0, scrollX = 0, scrollY = 0;
    let gestureStart = 0, travel = 0, maxTouches = 0, lastTapAt = 0, lastWasTap = false, dragging = false, hold = 0;

    const flush = () => {
      raf = 0;
      if (o.mode() === 'rel') {
        const ix = Math.trunc(pdx), iy = Math.trunc(pdy);
        if (ix || iy) { send({ t: 'move', dx: ix, dy: iy }); pdx -= ix; pdy -= iy; }
      } else if (absPos) { send({ t: 'abs', x: absPos.x, y: absPos.y }); absPos = null; }
    };
    const sched = () => { if (!raf) raf = requestAnimationFrame(flush); };
    const click = (b, n = 1) => { flush(); send({ t: 'click', b, n }); buzz(); };
    const reset = () => { clearTimeout(hold); pos.clear(); pdx = pdy = 0; scrollX = scrollY = 0; dragging = false; };

    el.addEventListener('touchstart', (e) => {
      e.preventDefault();
      const now = performance.now();
      for (const t of e.changedTouches) pos.set(t.identifier, { x: t.clientX, y: t.clientY });
      maxTouches = Math.max(maxTouches, pos.size);
      if (pos.size === 1) {
        gestureStart = now; travel = 0; maxTouches = 1;
        dragging = lastWasTap && now - lastTapAt < 320;
        const t = e.changedTouches[0];
        if (o.mode() === 'abs') { absPos = o.point(t); flush(); }
        if (dragging) { flush(); send({ t: 'down', b: 'left' }); buzz(12); }
        else {
          hold = setTimeout(() => { if (pos.size === 1 && travel < 8) { lastWasTap = false; gestureStart = -1e9; click('right'); buzz(25); } }, 600);
        }
      } else { clearTimeout(hold); }
    }, { passive: false });

    el.addEventListener('touchmove', (e) => {
      e.preventDefault();
      let sx = 0, sy = 0, n = 0;
      for (const t of e.changedTouches) {
        const p = pos.get(t.identifier); if (!p) continue;
        sx += t.clientX - p.x; sy += t.clientY - p.y; n++; p.x = t.clientX; p.y = t.clientY;
      }
      if (!n) return;
      const dx = sx / n, dy = sy / n;
      travel += Math.hypot(dx, dy);
      if (travel > 8) clearTimeout(hold);
      if (pos.size === 1) {
        if (o.mode() === 'rel') {
          const speed = Math.hypot(dx, dy);
          const gain = o.sens() * (0.8 + Math.min(speed, 40) / 40 * 1.6);
          pdx += dx * gain; pdy += dy * gain;
        } else { absPos = o.point(e.changedTouches[0]); }
        sched();
      } else {
        const dir = settings.natural ? -1 : 1;
        scrollY += dir * dy / 38; scrollX += dir * dx / 38;
        const iy = Math.trunc(scrollY), ix = Math.trunc(scrollX);
        if (ix || iy) { send({ t: 'scroll', dx: ix, dy: iy }); scrollY -= iy; scrollX -= ix; }
      }
    }, { passive: false });

    const end = (e, cancelled) => {
      e.preventDefault();
      for (const t of e.changedTouches) pos.delete(t.identifier);
      if (pos.size > 0) return;
      clearTimeout(hold); flush();
      const dur = performance.now() - gestureStart;
      if (dragging) { send({ t: 'up', b: 'left' }); lastWasTap = false; }
      else if (!cancelled && travel < 10 && dur < 280) {
        click(maxTouches >= 3 ? 'middle' : maxTouches === 2 ? 'right' : 'left');
        lastWasTap = maxTouches === 1; lastTapAt = performance.now();
      } else lastWasTap = false;
      dragging = false; maxTouches = 0; scrollX = scrollY = 0;
    };
    el.addEventListener('touchend', (e) => end(e, false), { passive: false });
    el.addEventListener('touchcancel', (e) => end(e, true), { passive: false });
    return { reset };
  }

  // ------------------------------------------------------------ screen view
  const canvas = $('#canvas'), ctx2d = canvas.getContext('2d');
  let decoding = false, pendingFrame = null, hasFrame = false, cursorFrac = null;

  function drawFrame(buf) {
    if (decoding) { pendingFrame = buf; return; }
    decoding = true;
    createImageBitmap(new Blob([buf], { type: 'image/jpeg' })).then((bmp) => {
      if (canvas.width !== bmp.width || canvas.height !== bmp.height) { canvas.width = bmp.width; canvas.height = bmp.height; }
      ctx2d.drawImage(bmp, 0, 0); bmp.close();
      if (!hasFrame) { hasFrame = true; $('#viewMsg').classList.add('hidden'); }
      placeCursor();
    }).catch(() => {}).finally(() => {
      decoding = false;
      if (pendingFrame) { const b = pendingFrame; pendingFrame = null; drawFrame(b); }
    });
  }
  // rectangle the image occupies inside the view (object-fit: contain)
  function imageRect() {
    const v = $('#view').getBoundingClientRect();
    const ar = canvas.width / canvas.height; let w = v.width, h = w / ar;
    if (h > v.height) { h = v.height; w = h * ar; }
    return { left: v.left + (v.width - w) / 2, top: v.top + (v.height - h) / 2, width: w, height: h, vl: v.left, vt: v.top };
  }
  function setCursor(x, y) { cursorFrac = { x, y }; placeCursor(); }
  function placeCursor() {
    const c = $('#cursor');
    if (!cursorFrac || !hasFrame || tab !== 'screen') { c.classList.add('hidden'); return; }
    const r = imageRect();
    c.style.transform = `translate(${r.left - r.vl + cursorFrac.x * r.width}px, ${r.top - r.vt + cursorFrac.y * r.height}px)`;
    c.classList.remove('hidden');
  }
  function viewSettings(on) {
    const p = QUALITY[settings.quality] || QUALITY.med;
    return { t: 'view', on, q: p.q, w: p.w, fps: settings.fps, monitor: Number($('#monitor').value) || 0 };
  }
  function startView() { hasFrame = false; $('#viewMsg').classList.remove('hidden'); viewing = true; send(viewSettings(true)); }
  function stopView() { if (viewing) { send({ t: 'view', on: false }); viewing = false; } }
  function fillMonitors() {
    const sel = $('#monitor'); sel.innerHTML = '';
    monitors.forEach((m) => { const o = document.createElement('option'); o.value = m.index; o.textContent = `Display ${m.index + 1}${m.primary ? ' (main)' : ''}`; sel.append(o); });
    sel.classList.toggle('hidden', monitors.length < 2);
  }

  // ------------------------------------------------------------ keyboard
  const mods = new Set();
  function sendKey(k, extra) {
    const m = new Set(mods); (extra || []).forEach((x) => m.add(x));
    send({ t: 'key', k, mods: [...m] }); buzz(6);
    if (mods.size) { mods.clear(); $$('.mod').forEach((b) => b.classList.remove('on')); }
  }
  function sendText(s) {
    if (mods.size) { for (const ch of s) sendKey(ch); } else send({ t: 'text', s });
  }
  function buildKeys() {
    const mk = (box, items, cls = '') => {
      const el = $(box);
      items.forEach(([label, fn]) => {
        const b = document.createElement('button'); b.type = 'button'; b.className = 'btn key ' + cls; b.textContent = label;
        b.addEventListener('click', () => { fn(); buzz(6); }); el.append(b);
      });
    };
    const K = (k, m) => () => sendKey(k, m);
    mk('#keysMain', [['Esc', K('esc')], ['Tab', K('tab')], ['Del', K('delete')], ['⌫', K('backspace')],
      ['Home', K('home')], ['↑', K('up')], ['End', K('end')], ['PgUp', K('pageup')],
      ['←', K('left')], ['↓', K('down')], ['→', K('right')], ['PgDn', K('pagedown')],
      ['Space', K('space')], ['Enter', K('enter')], ['Win', K('win')], ['Menu', K('f10', ['shift'])]]);
    mk('#keysShort', [['Copy', K('c', ['ctrl'])], ['Paste', K('v', ['ctrl'])], ['Cut', K('x', ['ctrl'])],
      ['Undo', K('z', ['ctrl'])], ['Redo', K('y', ['ctrl'])], ['Select all', K('a', ['ctrl'])],
      ['Save', K('s', ['ctrl'])], ['Find', K('f', ['ctrl'])], ['Alt+Tab', K('tab', ['alt'])],
      ['Task view', K('tab', ['win'])], ['Desktop', K('d', ['win'])], ['Close window', K('f4', ['alt'])],
      ['Task Manager', K('esc', ['ctrl', 'shift'])], ['Screenshot', K('s', ['win', 'shift'])], ['Refresh', K('f5')]]);
    const M = (a) => () => send({ t: 'media', a });
    mk('#keysMedia', [['Vol −', M('vol_down')], ['Mute', M('mute')], ['Vol +', M('vol_up')], ['Play/Pause', M('play_pause')],
      ['Prev', M('prev')], ['Next', M('next')], ['Stop', M('stop')]]);
    mk('#keysF', Array.from({ length: 12 }, (_, i) => [`F${i + 1}`, K('f' + (i + 1))]));
    $$('.mod').forEach((b) => b.addEventListener('click', () => {
      const m = b.dataset.mod; if (mods.has(m)) mods.delete(m); else mods.add(m); b.classList.toggle('on', mods.has(m));
    }));

    // Typing: the field always holds a zero-width sentinel so Backspace on an empty field is still seen.
    const kb = $('#kb'), SENT = '​'; let mirror = '';
    const resetField = () => { kb.value = SENT; mirror = ''; };
    resetField();
    kb.addEventListener('focus', () => { if (!kb.value) resetField(); });
    kb.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); sendKey('enter'); resetField(); } });
    kb.addEventListener('input', (e) => {
      const raw = kb.value, v = raw.split(SENT).join('');
      if (!raw.includes(SENT) && v === mirror) { sendKey('backspace'); kb.value = SENT + mirror; return; }
      let p = 0; while (p < v.length && p < mirror.length && v[p] === mirror[p]) p++;
      for (let i = mirror.length; i > p; i--) send({ t: 'key', k: 'backspace', mods: [] });
      if (v.length > p) sendText(v.slice(p));
      mirror = v;
      if (!e.isComposing && (e.data === ' ' || mirror.length > 40)) resetField();
      else if (!raw.includes(SENT)) kb.value = SENT + v;
    });
    kb.addEventListener('compositionend', () => { if (mirror.length > 40) resetField(); });
  }

  // ------------------------------------------------------------ PC tab
  const fmtGB = (b) => (b >= 1099511627776 ? (b / 1099511627776).toFixed(1) + ' TB' : (b / 1073741824).toFixed(b >= 10737418240 ? 0 : 1) + ' GB');
  function fmtUp(s) { const d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600), m = Math.floor((s % 3600) / 60); return d ? `${d}d ${h}h` : h ? `${h}h ${m}m` : `${m}m`; }
  function meter(id, pct, label) {
    const b = $('#' + id + 'B'); b.style.width = Math.max(0, Math.min(100, pct)) + '%';
    b.className = pct > 90 ? 'crit' : pct > 75 ? 'hot' : ''; $('#' + id + 'V').textContent = label;
  }
  function renderStats(s) {
    $('#pcName').textContent = s.host || 'PC'; $('#pcOs').textContent = s.os || ''; $('#pcUp').textContent = 'Up ' + fmtUp(s.uptime || 0);
    meter('cpu', s.cpu, Math.round(s.cpu) + '%  ·  ' + s.cores + ' cores');
    if (s.mem_total) meter('mem', (s.mem_used / s.mem_total) * 100, `${fmtGB(s.mem_used)} / ${fmtGB(s.mem_total)}`);
    if (s.disk_total) meter('disk', (s.disk_used / s.disk_total) * 100, `${fmtGB(s.disk_used)} / ${fmtGB(s.disk_total)}`);
    const ul = $('#procs'); ul.innerHTML = '';
    (s.procs || []).forEach((p) => {
      const li = document.createElement('li'); const a = document.createElement('span'), b = document.createElement('span');
      a.textContent = p.name; b.className = 'muted'; b.textContent = `${Math.min(100, p.cpu / Math.max(1, s.cores)).toFixed(0)}%  ·  ${Math.round(p.mem / 1048576)} MB`;
      li.append(a, b); ul.append(li);
    });
  }
  async function power(a) {
    const text = { restart: 'Restart the PC in 30 seconds?', shutdown: 'Shut down the PC in 30 seconds?', sleep: 'Put the PC to sleep?' }[a];
    if (text && !(await askConfirm(text, a === 'sleep' ? 'Sleep' : 'Yes'))) return;
    send({ t: 'power', a });
  }

  // ------------------------------------------------------------ tabs + init
  function showTab(name) {
    if (tab === 'screen' && name !== 'screen') stopView();
    tab = name;
    $$('.tab').forEach((t) => t.classList.toggle('hidden', t.id !== 'tab-' + name));
    $$('.tabs button').forEach((b) => b.classList.toggle('on', b.dataset.tab === name));
    if (name === 'screen') startView(); else $('#cursor').classList.add('hidden');
    if (name !== 'screen') $('#tab-screen').classList.remove('full');
  }

  function init() {
    // settings -> controls
    $('#sens').value = settings.sens; $('#natural').checked = settings.natural;
    $('#quality').value = settings.quality; $('#fps').value = String(settings.fps);
    $('#touchMode').textContent = 'Touch: ' + (settings.pad ? 'Pad' : 'Direct');
    $('#sens').oninput = (e) => { settings.sens = Number(e.target.value); saveSettings(); };
    $('#natural').onchange = (e) => { settings.natural = e.target.checked; saveSettings(); };
    $('#quality').onchange = (e) => { settings.quality = e.target.value; saveSettings(); if (viewing) send(viewSettings(true)); };
    $('#fps').onchange = (e) => { settings.fps = Number(e.target.value); saveSettings(); if (viewing) send(viewSettings(true)); };
    $('#monitor').onchange = () => { hasFrame = false; if (viewing) send(viewSettings(true)); };
    $('#touchMode').onclick = (e) => { settings.pad = !settings.pad; saveSettings(); e.target.textContent = 'Touch: ' + (settings.pad ? 'Pad' : 'Direct'); };
    $('#rclick').onclick = () => { send({ t: 'click', b: 'right' }); buzz(); };
    $('#full').onclick = () => {
      const t = $('#tab-screen'); const on = t.classList.toggle('full'); $('#full').textContent = on ? 'Exit' : 'Full';
      try { if (on) document.documentElement.requestFullscreen && document.documentElement.requestFullscreen(); else document.fullscreenElement && document.exitFullscreen(); } catch (_) {}
      setTimeout(placeCursor, 50);
    };

    // touchpad + screen gestures
    gestures($('#pad'), { mode: () => 'rel', sens: () => settings.sens, point: () => null });
    gestures($('#view'), {
      mode: () => (settings.pad ? 'rel' : 'abs'), sens: () => settings.sens,
      point: (t) => {
        const r = imageRect();
        return { x: Math.max(0, Math.min(1, (t.clientX - r.left) / r.width)), y: Math.max(0, Math.min(1, (t.clientY - r.top) / r.height)) };
      },
    });
    // mouse buttons under the pad (left can be held to drag)
    const hold = (el, b) => {
      el.addEventListener('touchstart', (e) => { e.preventDefault(); send({ t: 'down', b }); el.classList.add('on'); buzz(); }, { passive: false });
      const up = (e) => { e.preventDefault(); send({ t: 'up', b }); el.classList.remove('on'); };
      el.addEventListener('touchend', up, { passive: false }); el.addEventListener('touchcancel', up, { passive: false });
      el.addEventListener('mousedown', () => send({ t: 'down', b })); el.addEventListener('mouseup', () => send({ t: 'up', b }));
    };
    hold($('#mbL'), 'left'); hold($('#mbM'), 'middle'); hold($('#mbR'), 'right');

    buildKeys();
    $$('.tabs button').forEach((b) => b.addEventListener('click', () => showTab(b.dataset.tab)));
    $$('[data-power]').forEach((b) => b.addEventListener('click', () => power(b.dataset.power)));
    $('#disc').onclick = () => { closeSocket(); showConnect(); setMsg(''); renderRecent(); };
    $('#reconnectCancel').onclick = () => { intentional = true; clearTimeout(retryTimer); closeSocket(); showConnect(); renderRecent(); };
    $('#manual').addEventListener('submit', startManual);
    $('#scanBtn').onclick = startScan; $('#scanCancel').onclick = stopScan;
    window.addEventListener('resize', placeCursor);
    document.addEventListener('visibilitychange', () => {
      if (document.hidden) stopView(); else if (authed && tab === 'screen') startView();
    });
    $('#pin').addEventListener('input', (e) => { e.target.value = e.target.value.replace(/\D/g, '').slice(0, 6); });
    window.addEventListener('beforeunload', () => closeSocket());

    // Opened from the PC's own web server (phone browser)? Prefill, and use the code from the QR link.
    const q = new URLSearchParams(location.search); const t = q.get('t');
    const fromPc = location.protocol === 'http:' && location.port && !/tauri\.localhost$/.test(location.hostname);
    if (fromPc) $('#host').value = location.host;
    renderRecent();
    if (t && fromPc) { history.replaceState(null, '', location.pathname); openSocket(location.host, { token: t }); return; }
    const last = store.get('recent', [])[0];
    if (last && !fromPc) openSocket(last.host, last.cred);
  }

  init();
})();
