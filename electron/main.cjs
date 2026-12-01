const { app, BrowserWindow, dialog, shell, Menu, nativeTheme, ipcMain } = require('electron');
const { spawn } = require('node:child_process');
const path = require('node:path');
const fs = require('node:fs');
const os = require('node:os');
const readline = require('node:readline');
const { edition } = require('./edition.cjs');
const { updater, launchWindowsUpdate, launchMacUpdate } = require('./updater.cjs');
const packageInfo = require('../package.json');
const root = path.resolve(__dirname, '..');
const windows = process.platform === 'win32';
const channel = edition(!app.isPackaged || packageInfo.channel === 'dev');
const dataRoot = path.resolve(process.env.LOCAL_MEETING_NOTES_DATA_ROOT || channel.dataRoot);
app.setName(channel.name);
if (windows) app.setAppUserModelId(channel.id);
const desktopProfile = path.join(dataRoot, 'desktop');
fs.mkdirSync(desktopProfile, { recursive: true });
app.setPath('userData', desktopProfile);
let mainWindow;
let backend;
let backendURL;
let quitting = false;
let backendStopped = false;
let logStream;
let updateService;
let manualUpdate = false;
let closeFlow;
const updateDirectory = path.join(dataRoot, 'updates');
const applying = path.join(updateDirectory, 'applying');
const updateFailure = path.join(updateDirectory, 'update-error.txt');
const installDir = path.dirname(process.execPath);
const installedWindows = windows && app.isPackaged && !channel.dev &&
  fs.existsSync(path.join(process.resourcesPath, 'installed-edition'));
const macBundle = path.resolve(installDir, '../..');
const installedMac = process.platform === 'darwin' && app.isPackaged && !channel.dev && packageInfo.macUpdatePublicKey &&
  ['/Applications', path.join(os.homedir(), 'Applications')].includes(path.dirname(macBundle));

function log(text) { logStream?.write(`${new Date().toISOString()} ${text}\n`); }
function startBackend() {
  return new Promise((resolve, reject) => {
    const binary = app.isPackaged
      ? windows
        ? path.join(process.resourcesPath, 'backend', 'LocalMeetingNotesBackend.exe')
        : path.join(process.resourcesPath, 'backend', 'LocalMeetingNotesBackend')
      : path.join(root, process.platform === 'darwin' ? '.venv-mlx' : '.venv', process.platform === 'win32' ? 'Scripts/python.exe' : 'bin/python');
    const args = app.isPackaged ? [] : [path.join(root, 'app_launcher.py')];
    backend = spawn(binary, args, {
      cwd: app.getPath('userData'), stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true,
      env: { ...process.env, PYTHONUTF8: '1', PYTHONIOENCODING: 'utf-8',
        LOCAL_MEETING_NOTES_MANAGED: '1',
        LOCAL_MEETING_NOTES_DATA_ROOT: dataRoot,
        LOCAL_MEETING_NOTES_EDITION: channel.dev ? 'dev' : 'stable',
        LOCAL_MEETING_NOTES_VERSION: packageInfo.version,
        ...(windows ? {} : { HF_HOME: process.env.HF_HOME || path.join(channel.stableRoot, 'models') }),
        LOCAL_MEETING_NOTES_PORT: process.env.VITE_DEV_SERVER_URL ? '8876' : '0',
        LOCAL_MEETING_NOTES_AUDIO_HELPER: app.isPackaged
          ? path.join(process.resourcesPath, 'vendor', 'MeetingAudio')
          : path.join(root, 'vendor', 'MeetingAudio'),
        LOCAL_MEETING_NOTES_STATIC_ROOT: app.isPackaged
          ? path.join(process.resourcesPath, 'dist') : path.join(root, 'dist') }
    });
    const timeout = setTimeout(() => {
      reject(new Error('ローカル処理の起動がタイムアウトしました。ログを確認してください。'));
      backend.stdin.end();
    }, 30000);
    backend.on('error', error => { backendStopped = true; clearTimeout(timeout); reject(error); });
    backend.stdin.on('error', error => log(error.message));
    backend.stderr.on('data', data => log(data.toString()));
    const lines = readline.createInterface({ input: backend.stdout });
    lines.on('line', async line => {
      log(line);
      let event;
      try { event = JSON.parse(line); } catch { return; }
      if (event.event === 'native_request' && event.command === 'pick-directory') {
        let result;
        try {
          const choice = await dialog.showOpenDialog(mainWindow, {
            title: event.create ? '録音の保存先を選択' : '既存の録音フォルダを選択',
            defaultPath: event.initial,
            properties: ['openDirectory', ...(event.create ? ['createDirectory'] : [])]
          });
          result = choice.canceled ? { ok: false, canceled: true } : { ok: true, output_dir: choice.filePaths[0] };
        } catch (error) { result = { ok: false, error: error.message }; }
        if (!backend.stdin.destroyed) backend.stdin.write(JSON.stringify({ id: event.id, result }) + '\n');
        return;
      }
      if (event.event !== 'server_ready') return;
      try {
        const target = new URL(event.url);
        if (target.protocol !== 'http:' || target.hostname !== '127.0.0.1' || !target.port) {
          throw new Error('ローカルサーバーのアドレスを確認できません。');
        }
        const response = await fetch(`${target.origin}/api/health`, { signal: AbortSignal.timeout(5000) });
        const health = await response.json();
        if (health.pid !== backend.pid || !health.ok) throw new Error('起動したローカルサーバーを確認できません。');
        backendURL = target.origin;
        clearTimeout(timeout);
        resolve();
      } catch (error) { clearTimeout(timeout); reject(error); }
    });
    backend.on('exit', (code) => {
      clearTimeout(timeout);
      backendStopped = true;
      if (!backendURL) reject(new Error(`ローカル処理を開始できませんでした (${code})。`));
      else {
        if (!quitting && code !== 0) dialog.showErrorBox('Local Meeting Notes', 'ローカル処理が停止しました。アプリを再起動してください。');
        app.quit();
      }
    });
  });
}
function createWindow() {
  mainWindow = new BrowserWindow({ width: 1040, height: 840, minWidth: 860, minHeight: 640,
    title: channel.name,
    ...(windows ? { icon: app.isPackaged
      ? path.join(process.resourcesPath, 'AppIcon.png')
      : path.join(root, 'native', 'macos', 'AppIcon-preview.png') } : {}),
    backgroundColor: nativeTheme.shouldUseDarkColors ? '#111816' : '#f5f7f5', show: false,
    webPreferences: { contextIsolation: true, nodeIntegration: false, sandbox: true, preload: path.join(__dirname, 'preload.cjs') } });
  mainWindow.once('ready-to-show', () => mainWindow.show());
  const url = new URL(process.env.VITE_DEV_SERVER_URL || backendURL);
  if (windows) url.searchParams.set('desktop', 'windows');
  if (channel.dev) url.searchParams.set('edition', 'dev');
  mainWindow.loadURL(url.href);
  mainWindow.webContents.setWindowOpenHandler(({ url: target }) => {
    if (target.startsWith('https://github.com/tokotoko090/local-meeting-notes/')) shell.openExternal(target);
    return { action: 'deny' };
  });
  mainWindow.webContents.on('will-navigate', (event, target) => {
    if (new URL(target).origin !== url.origin) event.preventDefault();
  });
  mainWindow.on('close', event => {
    if (!backendStopped) { event.preventDefault(); app.quit(); }
  });
  mainWindow.webContents.on('will-prevent-unload', event => {
    if (quitting) event.preventDefault();
  });
}
nativeTheme.on('updated', () => {
  if (mainWindow && !mainWindow.isDestroyed()) {
    mainWindow.setBackgroundColor(nativeTheme.shouldUseDarkColors ? '#111816' : '#f5f7f5');
  }
});
let checkingUnsaved = false;

async function desktopRequest(endpoint, body) {
  const options = { signal: AbortSignal.timeout(5000) };
  if (body) Object.assign(options, {
    method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body)
  });
  const response = await fetch(`${backendURL}${endpoint}`, options);
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  return response.json();
}

async function confirmActiveExit() {
  const choice = await dialog.showMessageBox(mainWindow, {
    type: 'question',
    message: '録音または文字起こしの処理中です。',
    detail: '「保存して終了」を選ぶと、録音を停止し、文字起こしの完了を待って終了します。',
    buttons: ['作業に戻る', '最小化して処理を続ける', '保存して終了'],
    defaultId: 0,
    cancelId: 0,
    noLink: true
  });
  if (choice.response === 1 && !mainWindow.isDestroyed()) mainWindow.minimize();
  return choice.response === 2;
}

async function stopBackend() {
  if (quitting || checkingUnsaved) return;
  checkingUnsaved = true;
  try {
    let busy = false, dirty = false, update;
    if (backendURL) {
      const health = await desktopRequest('/api/health');
      if (!health.ok || health.pid !== backend.pid) throw new Error('ローカル処理の応答が無効です。');
      if (health.shutting_down) return;
      busy = health.busy;
    }
    if (mainWindow && !mainWindow.isDestroyed()) {
      const edit = await mainWindow.webContents.executeJavaScript(`(() => {
        const { promptDirty, promptSaving, meetingState } = document.documentElement.dataset;
        return { dirty: promptDirty === 'true', saving: promptSaving === 'true', meetingState };
      })()`);
      busy ||= ['starting', 'recording', 'processing'].includes(edit.meetingState);
      if (edit.saving) {
        await dialog.showMessageBox(mainWindow, { type: 'info', message: 'プロンプトを保存しています。', detail: '保存が完了してから終了してください。', buttons: ['戻る'] });
        return;
      }
      if (edit.dirty) {
        dirty = true;
        if (manualUpdate) return;
        const choice = await dialog.showMessageBox(mainWindow, { type: 'question', message: '未保存の変更を破棄して終了しますか？', buttons: ['編集を続ける', '破棄して終了'], defaultId: 0, cancelId: 0 });
        if (choice.response !== 1) return;
      }
    }
    if (manualUpdate && busy) return;
    if (backendURL) {
      if (busy && !(await confirmActiveExit())) return;
      if (!busy && !dirty && updateService && (manualUpdate || updateService.snapshot().enabled)) {
        const prepared = updateService.prepared();
        if (prepared) {
          try {
            await updateService.verifyPrepared(prepared);
            update = prepared;
          } catch (error) {
            log(error.message);
            fs.writeFileSync(updateFailure, error.message);
            if (manualUpdate) return;
          }
        }
      }
      // The backend's idle-only transition serializes shutdown with new recording jobs.
      let result = await desktopRequest('/api/shutdown', { idleOnly: !busy });
      if (result.busy) {
        update = undefined;
        if (manualUpdate) return;
        if (!(await confirmActiveExit())) return;
        result = await desktopRequest('/api/shutdown', {});
      }
      if (!result.ok) throw new Error(result.error || '終了処理を開始できません。');
      if (update && (manualUpdate || updateService.snapshot().enabled)) {
        // The edit may have changed while verifying the installer or awaiting the backend.
        const edited = await mainWindow.webContents.executeJavaScript(
          "['promptDirty', 'promptSaving'].some(key => document.documentElement.dataset[key] === 'true')");
        if (!edited) {
          try {
            fs.writeFileSync(applying, 'queued', { mode: 0o600 });
            const options = { backendPid: backend.pid, installDir, bundle: macBundle, directory: updateDirectory,
              resources: process.resourcesPath, notarized: packageInfo.macNotarized };
            await (windows ? launchWindowsUpdate(update, options) : launchMacUpdate(update, options));
          } catch (error) {
            fs.rmSync(applying, { force: true });
            fs.writeFileSync(updateFailure, error.message);
            log(error.message);
          }
        }
      }
    }
  } catch (error) {
    log(`Could not close the application: ${error.message}`);
    if (backendURL && !backendStopped) {
      if (!backendStopped) await dialog.showMessageBox(mainWindow, {
        type: 'error', message: '処理の状態を確認できませんでした。',
        detail: 'しばらく待ってから、もう一度閉じてください。', buttons: ['作業に戻る']
      });
      return;
    }
  } finally {
    checkingUnsaved = false;
  }
  quitting = true;
  mainWindow?.setTitle(`保存して終了中 — ${channel.name}`);
  if (mainWindow && !mainWindow.isDestroyed()) {
    mainWindow.webContents.executeJavaScript("window.dispatchEvent(new Event('meeting-app-closing'));").catch(() => {});
  }
  // EOF is also the backend's orderly-shutdown signal; never kill a WAV writer.
  if (backend?.stdin && !backend.stdin.destroyed) backend.stdin.end();
}
if (!app.requestSingleInstanceLock()) app.quit();
else {
  function trustedSender(event) {
    if (event.sender !== mainWindow?.webContents || event.senderFrame !== event.sender.mainFrame) return false;
    return new URL(event.senderFrame.url).origin === (process.env.VITE_DEV_SERVER_URL || backendURL);
  }
  ipcMain.on('meeting:quit', event => { if (trustedSender(event)) app.quit(); });
  ipcMain.handle('meeting:update-status', event => {
    if (!trustedSender(event) || !updateService) return null;
    const status = updateService.snapshot();
    if (fs.existsSync(updateFailure)) status.previousFailure = true;
    return status;
  });
  ipcMain.handle('meeting:update-command', async (event, action, value) => {
    if (!trustedSender(event) || !updateService) return null;
    if (action === 'enabled') {
      await updateService.setEnabled(value);
      if (value === true) void updateService.run('check', true);
    } else if (action === 'check' || action === 'download') {
      fs.rmSync(updateFailure, { force: true });
      void updateService.run(action);
    } else if (action === 'install' && updateService.prepared() && !closeFlow) {
      manualUpdate = true;
      app.quit();
    }
    return updateService.snapshot();
  });
  app.on('second-instance', () => {
    if (mainWindow?.isMinimized()) mainWindow.restore();
    mainWindow?.show();
    mainWindow?.focus();
  });
  app.on('before-quit', event => {
    if (closeFlow && !quitting) { event.preventDefault(); return; }
    if (backend && !backendStopped) {
      event.preventDefault();
      if (!closeFlow) closeFlow = stopBackend().finally(() => {
        closeFlow = undefined;
        manualUpdate = false;
        if (backendStopped) app.quit();
      });
    }
  });
  app.on('window-all-closed', () => app.quit());
  app.whenReady().then(async () => {
    fs.mkdirSync(app.getPath('userData'), { recursive: true });
    logStream = fs.createWriteStream(path.join(app.getPath('userData'), 'electron.log'), { flags: 'a' });
    Menu.setApplicationMenu(Menu.buildFromTemplate([
      { label: app.name, submenu: windows ? [{ role: 'about' }] : [{ role: 'about' }, { type: 'separator' }, { role: 'quit' }] },
      { label: '編集', submenu: [{ role: 'copy' }, { role: 'paste' }, { role: 'selectAll' }] },
      { label: 'ウインドウ', submenu: [{ role: 'minimize' }, { role: 'zoom' }] }
    ]));
    try {
      if ((installedWindows || installedMac) && fs.existsSync(applying)) {
        const owner = fs.readFileSync(applying, 'utf8').trim();
        let active = owner === 'queued' && Date.now() - fs.statSync(applying).mtimeMs < 30000;
        if (/^\d+$/.test(owner)) {
          try { process.kill(Number(owner), 0); active = true; } catch (error) { active = error.code === 'EPERM'; }
        }
        if (active) {
          dialog.showMessageBoxSync({ message: 'アップデートを適用しています。しばらくしてから起動してください。' });
          app.quit();
          return;
        }
        fs.rmSync(applying, { force: true });
      }
      if (installedWindows || installedMac) {
        updateService = updater({ version: packageInfo.version, directory: updateDirectory, log,
          macUpdatePublicKey: packageInfo.macUpdatePublicKey });
        await updateService.load();
      }
      await startBackend();
      createWindow();
      void updateService?.run('check', true);
    }
    catch (error) { dialog.showErrorBox('起動できませんでした', error.message); app.quit(); }
  });
}
