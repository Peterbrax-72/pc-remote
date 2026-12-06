(() => {
  'use strict';
  const $ = (id) => document.getElementById(id);
  const T = window.__TAURI__;
  const invoke = T && T.core && T.core.invoke ? T.core.invoke.bind(T.core) : null;
  const APP_URL = (window.PCREMOTE && window.PCREMOTE.mobileAppUrl) || '';

  // The same web assets ship in the Android app: there, jump straight to the controller.
  const isAndroid = /Android/i.test(navigator.userAgent);
  if (isAndroid) { location.replace('controller.html'); return; }

  let info = null;
  let ipIndex = 0;
  let qrFor = '';

  function esc(s) { return String(s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c])); }

  async function renderQr(target, text) {
    try { target.innerHTML = await invoke('qr_svg', { text }); }
    catch (e) { target.innerHTML = '<span class="muted">QR unavailable</span>'; }
  }

  async function loadPairing(fn = 'pairing_info') {
    try { info = await invoke(fn); } catch (e) { $('status').textContent = 'Could not read pairing info: ' + e; return; }
    if (!info.port) { setTimeout(loadPairing, 400); return; } // server still starting
    $('pin').textContent = info.pin;
    const sel = $('ipSel');
    if (!info.ips.length) {
      sel.innerHTML = '<option>No Wi-Fi / LAN address found</option>';
      $('qr').innerHTML = '<span class="muted" style="padding:12px;text-align:center">Connect this PC to Wi-Fi or a network, then reopen the app.</span>';
      $('status').textContent = 'Server is running on port ' + info.port + ' but no LAN address was found.';
      return;
    }
    ipIndex = Math.min(ipIndex, info.ips.length - 1);
    sel.innerHTML = info.ips.map((ip, i) => `<option value="${i}">${esc(ip)}:${info.port}</option>`).join('');
    sel.value = String(ipIndex);
    drawQr();
    $('status').textContent = `${info.host} · listening on port ${info.port}`;
  }

  function drawQr() {
    const url = info.urls[ipIndex];
    if (url && url !== qrFor) { qrFor = url; renderQr($('qr'), url); }
  }

  async function refreshClients() {
    let list = [];
    try { list = await invoke('list_clients'); } catch (e) { return; }
    $('count').textContent = list.length;
    $('clients').innerHTML = list.length
      ? list.map((c) => `<li><span><span class="dot"></span>${esc(c.name)}</span><span class="muted">${esc(c.ip)}</span></li>`).join('')
      : '<li class="muted">No phone connected yet.</li>';
  }

  function pushPermissions() {
    invoke('set_permissions', { control: $('allowControl').checked, view: $('allowView').checked }).catch(() => {});
  }

  async function openAppDialog() {
    const dlg = $('appDialog');
    $('appLink').textContent = APP_URL;
    $('appHint').classList.toggle('hidden', !APP_URL.includes('OWNER/REPO'));
    if (invoke && APP_URL) renderQr($('appQr'), APP_URL);
    if (typeof dlg.showModal === 'function') dlg.showModal();
  }

  function init() {
    if (!invoke) {
      document.querySelector('main').innerHTML = '<section class="card"><h2>PC Remote</h2><p class="muted">Open this page inside the PC Remote desktop app.</p></section>';
      return;
    }
    $('getApp').addEventListener('click', openAppDialog);
    $('copyLink').addEventListener('click', async (e) => {
      try { await navigator.clipboard.writeText(APP_URL); e.target.textContent = 'Copied'; setTimeout(() => (e.target.textContent = 'Copy link'), 1500); } catch (_) {}
    });
    $('openLink').addEventListener('click', () => invoke('open_url', { url: APP_URL }).catch((err) => alert(err)));
    $('ipSel').addEventListener('change', (e) => { ipIndex = Number(e.target.value) || 0; drawQr(); });
    $('allowControl').addEventListener('change', pushPermissions);
    $('allowView').addEventListener('change', pushPermissions);
    $('reset').addEventListener('click', async () => {
      if (!confirm('Create a new PIN and QR code? Phones that are connected will be disconnected and must pair again.')) return;
      qrFor = '';
      await loadPairing('reset_credentials');
      refreshClients();
    });
    pushPermissions();
    loadPairing();
    refreshClients();
    setInterval(refreshClients, 2000);
    setInterval(() => { if (info && info.ips.length === 0) loadPairing(); }, 5000);
  }

  init();
})();
