// After npm run build:rust-ui, run node_modules/.bin/electron scripts/test-update-ui.cjs
// Serve only the local bundle in an isolated Chromium session. No Tauri process or network.
'use strict';
const { app, BrowserWindow, protocol } = require('electron');
const fs = require('node:fs');
const path = require('node:path');
const dist = path.resolve(__dirname, '../rust-dist');
const output = path.resolve(__dirname, '../.validation/update-ui');
fs.mkdirSync(output, {recursive:true});
app.setPath('userData', path.join(output, 'profile'));

function fixture(stable, mac) {
  const state = {
    stable, mac, version:'1.3.0', phase:'idle', ready:true, device:'cpu', progress:'', elapsed:0,
    devices:{mic:['mic'], system:['system']}, levels:{mic:0,system:0}, monitoring:true,
    settings:{output_root:'output', model:'base', transcribe_device:'auto', prompt_template:'議事録'},
    ...(stable && {autoUpdate:true, updateState:'idle', updateProgress:0, updateScheduled:false})
  };
  const calls = [];
  window.mock = {state, calls};
  window.__TAURI__ = {core:{async invoke(command, args) {
    if (command === 'status') return structuredClone(state);
    if (command === 'monitor' || command === 'unmonitor') return;
    calls.push({command, ...args});
    if (command === 'save_settings' || command === 'setup_environment') {
      state.settings = args.settings;
      state.autoUpdate = args.autoUpdate;
      state.updateScheduled = state.updateState === 'ready' && args.autoUpdate;
    } else if (command === 'update_action') {
      if (args.action === 'check') Object.assign(state, {updateState:'checking', updateError:null});
      if (args.action === 'download') state.updateState = 'downloading';
      if (args.action === 'schedule') state.updateScheduled = true;
    } else if (command !== 'exit_app') throw Error(command);
  }}};
}

async function exercise(stable, preview = false) {
  const {state, calls} = window.mock;
  const find = selector => document.querySelector(selector);
  const button = label => [...document.querySelectorAll('button')].find(b =>
    (b.ariaLabel || b.textContent).trim() === label && !b.disabled);
  const assert = (ok, message) => { if (!ok) throw Error(message + '\n' + JSON.stringify(calls) + '\n' + document.body.innerText); };
  const wait = async predicate => {
    for (let i = 0; i < 160; i++) {
      if (predicate()) return;
      await new Promise(resolve => setTimeout(resolve, 20));
    }
    assert(false, 'Timed out: ' + predicate);
  };
  const click = async (label, twice = false) => {
    await wait(() => button(label));
    const b = button(label);
    b.scrollIntoView({block:'nearest'});
    b.click();
    if (twice) b.click();
  };
  const publish = changes => {
    Object.assign(state, changes);
    window.dispatchEvent(new Event('lmn-update'));
  };
  const text = value => wait(() => find('.updates')?.innerText.includes(value));
  const layout = () => {
    assert(document.documentElement.scrollWidth <= innerWidth, 'Horizontal overflow');
    for (const el of document.querySelectorAll('.updates button,.updates .switch,main .actions button')) {
      el.scrollIntoView({block:'nearest'});
      const r = el.getBoundingClientRect();
      assert(el.contains(document.elementFromPoint(r.x+r.width/2, r.y+r.height/2)), 'Blocked: '+el.innerText);
    }
  };
  const settings = async () => {
    await click('設定');
    await wait(() => button('設定を保存'));
  };
  await settings();
  if (!stable) {
    assert(!find('.updates'), 'Dev must not offer updates');
    await click('設定を保存');
    await wait(() => find('.recorder'));
    assert(calls.length === 1 && calls[0].autoUpdate === undefined, 'Dev save');
    return;
  }
  const toggle = () => find('.updates [role=switch]');
  await text('現在のバージョン v1.3.0');
  if (preview) return new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  const saveBottom = button('設定を保存').getBoundingClientRect().bottom;
  layout();
  toggle().click();
  await click('キャンセル');
  await click('変更を破棄');
  await settings();
  assert(toggle().checked, 'Toggle was not reverted');
  assert(!calls.length, 'Cancel persisted a change');
  toggle().click();
  await text('自動更新を停止');
  await click('設定を保存');
  await settings();
  assert(!toggle().checked, 'Toggle was not saved');
  assert(calls.length === 1 && calls[0].autoUpdate === false, 'Save disabled setting');
  await click('更新を確認', true);
  await text('確認中');
  assert(!button('更新を確認') && calls.length === 2 && calls[1].action === 'check', 'Duplicate lookup');
  publish({updateState:'error', updateError:'接続できませんでした。'});
  await text('接続できませんでした。');
  await click('再試行');
  await text('確認中');
  publish({updateState:'latest'});
  await text('最新バージョン');
  await click('更新を確認');
  await text('確認中');
  publish({updateState:'available', updateVersion:'v1.3.1'});
  await text('v1.3.1 をダウンロード');
  assert(!calls.some(c => c.action === 'download'), 'Lookup started a download');
  layout();
  await click('v1.3.1 をダウンロード', true);
  await text('ダウンロード中');
  publish({updateProgress:43});
  await wait(() => find('progress')?.value === 43);
  assert(calls.filter(c => c.action === 'download').length === 1, 'Duplicate download');
  layout();
  publish({updateState:'ready'});
  await text('保留中');
  assert(!find('footer .update-ready'), 'Held update appeared scheduled');
  layout();
  toggle().click();
  await text('自動更新が有効');
  const model = find('.pair select');
  model.value = 'small';
  model.dispatchEvent(new Event('change',{bubbles:true}));
  await click('動作を確認して保存');
  await wait(() => find('.recorder') && find('footer .update-ready'));
  assert(calls.at(-1).command === 'setup_environment' && calls.at(-1).autoUpdate, 'Setup dropped preference');
  await settings();
  toggle().click();
  await text('自動更新を停止');
  assert(find('footer .update-ready'), 'Unsaved preference changed scheduling');
  await click('設定を保存');
  await wait(() => find('.recorder') && !find('footer .update-ready'));
  for (const phase of ['recording','transcribing']) {
    publish({phase});
    await wait(() => find(phase === 'recording' ? '.recorder.active' : '.working'));
    assert(!button('設定') && !button('今すぐ再起動して更新'), 'Update during ' + phase);
    window.dispatchEvent(new Event('lmn-close'));
    await click('戻る');
    await wait(() => !find('dialog'));
    assert(!calls.some(c => c.command === 'exit_app'), 'Closed during ' + phase);
  }
  publish({phase:'idle'});
  await settings();
  await text('保留中');
  await click('終了時に更新');
  await wait(() => find('footer .update-ready')?.innerText.includes('v1.3.1'));
  assert(calls.at(-1).action === 'schedule' && !toggle().checked, 'Manual scheduling changed preference');
  toggle().click();
  await text('自動更新が有効');
  await click('今すぐ再起動して更新');
  await click('戻る');
  assert(!calls.some(c => c.command === 'exit_app') && toggle().checked, 'Draft lost on cancelled restart');
  await click('今すぐ再起動して更新');
  await click('変更を破棄');
  await wait(() => calls.at(-1).command === 'exit_app');
  assert(calls.at(-1).restart === true && !state.autoUpdate, 'Immediate restart');
  return {saveBottom, height:innerHeight};
}

app.whenReady().then(async () => {
  protocol.handle('https', request => {
    const url = new URL(request.url);
    if (url.origin !== 'https://fixture.test') return Response.error();
    if (url.pathname === '/') {
      const script = '(' + fixture + ')(' + url.searchParams.has('stable') + ',' + url.searchParams.has('mac') + ')';
      const html = fs.readFileSync(path.join(dist,'index.html'),'utf8');
      return new Response(html.replace('<head>', '<head><script>'+script+'</script>'), {headers:{'Content-Type':'text/html; charset=utf-8'}});
    }
    if (!/^\/assets\/[\w.-]+$/.test(url.pathname)) return new Response(null,{status:404});
    const type = {'.js':'text/javascript','.css':'text/css','.png':'image/png'}[path.extname(url.pathname)];
    return new Response(fs.readFileSync(path.join(dist,url.pathname)), {headers:{'Content-Type':type}});
  });
  const win = new BrowserWindow({show:false, webPreferences:{backgroundThrottling:false}});
  for (const [query,width,height] of [['dev',800,710], ['stable',800,668], ['stable&mac',490,565]]) {
    win.setContentSize(width,height);
    await win.loadURL('https://fixture.test/?'+query);
    const bounds = await win.webContents.executeJavaScript('('+exercise+')('+query.includes('stable')+')');
    console.log('PASS', query, width, height, bounds || '');
  }
  if (process.argv.includes('--preview')) {
    win.setContentSize(800,710);
    await win.loadURL('https://fixture.test/?stable');
    await win.webContents.executeJavaScript('('+exercise+')(true,true)');
    const image = await win.webContents.capturePage();
    fs.writeFileSync(path.join(output,'settings.png'), image.toPNG());
  }
  app.exit(0);
}).catch(error => { console.error(error); app.exit(1); });
