const {
  app,
  BrowserWindow,
  ipcMain,
  powerSaveBlocker,
  session,
  clipboard,
  nativeImage,
  shell
} = require('electron');
const path = require('path');
const fs = require('fs');
const os = require('os');
const https = require('https');
const { spawn } = require('child_process');

// --- GitHub Repository Configuration for Auto-Updates ---
const GITHUB_OWNER = 'kilerzhd';
const GITHUB_REPO = 'CamLinkPlayer';
const GITHUB_RELEASES_LATEST_URL = `https://api.github.com/repos/${GITHUB_OWNER}/${GITHUB_REPO}/releases/latest`;
const GITHUB_RELEASES_LIST_URL = `https://api.github.com/repos/${GITHUB_OWNER}/${GITHUB_REPO}/releases?per_page=5`;
const GITHUB_RELEASES_PAGE = `https://github.com/${GITHUB_OWNER}/${GITHUB_REPO}/releases/latest`;

// --- Ultra-Low Latency Chromium Pipeline Switches (must run before app.whenReady) ---
app.commandLine.appendSwitch('enable-gpu-rasterization');
app.commandLine.appendSwitch('enable-zero-copy');
app.commandLine.appendSwitch('ignore-gpu-blocklist');
app.commandLine.appendSwitch('enable-accelerated-video-decode');
app.commandLine.appendSwitch('enable-accelerated-mjpeg-decode');
app.commandLine.appendSwitch('disable-renderer-backgrounding');
app.commandLine.appendSwitch('disable-background-timer-throttling');
app.commandLine.appendSwitch('disable-backgrounding-occluded-windows');
app.commandLine.appendSwitch('autoplay-policy', 'no-user-gesture-required');
app.commandLine.appendSwitch(
  'enable-features',
  'LowDelayVideoRenderingOnLiveStream,CanvasOopRasterization'
);

// Elevate main process scheduling priority to avoid USB/Audio jitter under load
try {
  os.setPriority(process.pid, os.constants.priority.PRIORITY_ABOVE_NORMAL);
} catch (_) {
  // Ignore if OS restricts priority elevation
}

let mainWindow;
let cachedSettings = null;
let latestUpdateInfo = null;
let downloadedInstallerPath = null;
let isDownloadingUpdate = false;

// --- Persistent Settings Store (userData/settings.json) ---
const DEFAULT_SETTINGS = {
  language: null,
  videoDeviceId: '',
  videoDeviceLabel: '',
  audioDeviceId: '',
  audioDeviceLabel: '',
  audioExplicitNone: false,
  audioOutputId: 'default',
  audioOutputLabel: '',
  resolutionPreset: '1080p60',
  renderMode: 'webgl-direct',
  volume: 100,
  muted: false,
  audioDelay: 0,
  aspectMode: 'contain',
  fullRange: false,
  sharpness: 0,
  contrast: 100,
  saturation: 100,
  brightness: 0,
  pinHud: false,
  alwaysOnTop: false,
  openTab: 'closed',
  windowBounds: {
    width: 1366,
    height: 768,
    isMaximized: false
  }
};

function getSettingsPath() {
  return path.join(app.getPath('userData'), 'settings.json');
}

function loadSettingsFromDisk() {
  if (cachedSettings) return cachedSettings;
  try {
    const filePath = getSettingsPath();
    if (fs.existsSync(filePath)) {
      const raw = fs.readFileSync(filePath, 'utf8');
      const parsed = JSON.parse(raw);
      cachedSettings = {
        ...DEFAULT_SETTINGS,
        ...parsed,
        windowBounds: {
          ...DEFAULT_SETTINGS.windowBounds,
          ...(parsed.windowBounds || {})
        }
      };
      return cachedSettings;
    }
  } catch (err) {
    console.warn('Failed to load settings.json, using defaults:', err);
  }
  cachedSettings = {
    ...DEFAULT_SETTINGS,
    windowBounds: { ...DEFAULT_SETTINGS.windowBounds }
  };
  return cachedSettings;
}

function saveSettingsToDisk(patch = {}) {
  const current = loadSettingsFromDisk();
  cachedSettings = {
    ...current,
    ...patch,
    windowBounds: {
      ...current.windowBounds,
      ...(patch.windowBounds || {})
    }
  };
  try {
    const filePath = getSettingsPath();
    fs.mkdirSync(path.dirname(filePath), { recursive: true });
    fs.writeFileSync(filePath, JSON.stringify(cachedSettings, null, 2), 'utf8');
  } catch (err) {
    console.error('Failed to write settings.json:', err);
  }
  return cachedSettings;
}

function getCapturesDir() {
  const picturesDir = app.getPath('pictures');
  const capturesDir = path.join(picturesDir, 'CamLink Captures');
  if (!fs.existsSync(capturesDir)) {
    fs.mkdirSync(capturesDir, { recursive: true });
  }
  return capturesDir;
}

function persistWindowBounds() {
  if (!mainWindow || mainWindow.isDestroyed()) return;
  const isMaximized = mainWindow.isMaximized();
  const isFullScreen = mainWindow.isFullScreen();
  if (!isMaximized && !isFullScreen) {
    const bounds = mainWindow.getBounds();
    saveSettingsToDisk({
      windowBounds: {
        width: bounds.width,
        height: bounds.height,
        x: bounds.x,
        y: bounds.y,
        isMaximized: false
      }
    });
  } else if (isMaximized) {
    saveSettingsToDisk({
      windowBounds: {
        isMaximized: true
      }
    });
  }
}

// --- Native GitHub Releases Update Checker & Installer ---
function sendUpdateEvent(status, payload = null) {
  if (mainWindow && !mainWindow.isDestroyed()) {
    mainWindow.webContents.send('update-status', status, payload);
  }
}

function extractSemver(text) {
  if (!text || typeof text !== 'string') return null;
  const match = text.match(/(\d+)\.(\d+)\.(\d+)/);
  return match ? `${match[1]}.${match[2]}.${match[3]}` : null;
}

function isNewerVersion(remoteVer, localVer) {
  const r = extractSemver(remoteVer);
  const l = extractSemver(localVer);
  if (!r || !l) return false;
  const rParts = r.split('.').map((n) => parseInt(n, 10));
  const lParts = l.split('.').map((n) => parseInt(n, 10));
  for (let i = 0; i < 3; i++) {
    if (rParts[i] > lParts[i]) return true;
    if (rParts[i] < lParts[i]) return false;
  }
  return false;
}

function httpsGetJson(url, redirectsLeft = 5) {
  return new Promise((resolve, reject) => {
    const req = https.get(
      url,
      {
        headers: {
          'User-Agent': `CamLink-Player/${app.getVersion()}`,
          Accept: 'application/vnd.github+json'
        },
        timeout: 12000
      },
      (res) => {
        const code = res.statusCode || 0;
        if ([301, 302, 303, 307, 308].includes(code) && res.headers.location) {
          res.resume();
          if (redirectsLeft <= 0) {
            return reject(new Error('Too many redirects'));
          }
          const nextUrl = new URL(res.headers.location, url).toString();
          return resolve(httpsGetJson(nextUrl, redirectsLeft - 1));
        }

        let raw = '';
        res.setEncoding('utf8');
        res.on('data', (chunk) => {
          raw += chunk;
        });
        res.on('end', () => {
          if (code >= 200 && code < 300) {
            try {
              resolve({ statusCode: code, data: JSON.parse(raw) });
            } catch (parseErr) {
              reject(new Error('Invalid JSON from GitHub API'));
            }
          } else {
            resolve({ statusCode: code, data: null });
          }
        });
      }
    );

    req.on('timeout', () => {
      req.destroy(new Error('Request timed out'));
    });
    req.on('error', reject);
  });
}

function pickPlatformInstallerAsset(assets) {
  if (!Array.isArray(assets)) return null;

  if (process.platform === 'win32') {
    const exeAsset = assets.find((a) => {
      const n = (a.name || '').toLowerCase();
      return n.endsWith('.exe') && !n.includes('uninstaller') && !n.endsWith('.blockmap');
    });
    if (exeAsset) {
      return {
        name: exeAsset.name,
        url: exeAsset.browser_download_url,
        size: exeAsset.size || 0
      };
    }
  } else if (process.platform === 'linux') {
    const linuxAsset = assets.find((a) => {
      const n = (a.name || '').toLowerCase();
      return n.endsWith('.deb') || n.endsWith('.appimage');
    });
    if (linuxAsset) {
      return {
        name: linuxAsset.name,
        url: linuxAsset.browser_download_url,
        size: linuxAsset.size || 0
      };
    }
  }

  return null;
}

async function checkForGitHubUpdates(isManual = false) {
  sendUpdateEvent('checking', { isManual });

  try {
    let release = null;
    const latestRes = await httpsGetJson(GITHUB_RELEASES_LATEST_URL);

    if (latestRes.statusCode === 200 && latestRes.data) {
      release = latestRes.data;
    } else if (latestRes.statusCode === 404) {
      const listRes = await httpsGetJson(GITHUB_RELEASES_LIST_URL);
      if (listRes.statusCode === 200 && Array.isArray(listRes.data)) {
        release = listRes.data.find((r) => !r.draft) || null;
      }
    } else {
      throw new Error(`GitHub API HTTP ${latestRes.statusCode}`);
    }

    const currentVersion = app.getVersion();
    if (!release) {
      sendUpdateEvent('not-available', { currentVersion, isManual });
      return;
    }

    const remoteVersion = extractSemver(release.tag_name) || extractSemver(release.name);
    if (!remoteVersion || !isNewerVersion(remoteVersion, currentVersion)) {
      sendUpdateEvent('not-available', { currentVersion, isManual });
      return;
    }

    const asset = pickPlatformInstallerAsset(release.assets);
    latestUpdateInfo = {
      currentVersion,
      version: remoteVersion,
      tagName: release.tag_name || `v${remoteVersion}`,
      title: release.name || `Release v${remoteVersion}`,
      notes: (release.body || '').trim(),
      htmlUrl: release.html_url || GITHUB_RELEASES_PAGE,
      publishedAt: release.published_at || null,
      asset
    };
    downloadedInstallerPath = null;

    sendUpdateEvent('available', latestUpdateInfo);
  } catch (err) {
    console.warn('GitHub update check failed:', err.message);
    sendUpdateEvent('error', { message: err.message, isManual });
  }
}

function downloadFileWithProgress(url, destPath, expectedSize, onProgress, redirectsLeft = 6) {
  return new Promise((resolve, reject) => {
    const req = https.get(
      url,
      {
        headers: {
          'User-Agent': `CamLink-Player/${app.getVersion()}`
        },
        timeout: 30000
      },
      (res) => {
        const code = res.statusCode || 0;
        if ([301, 302, 303, 307, 308].includes(code) && res.headers.location) {
          res.resume();
          if (redirectsLeft <= 0) {
            return reject(new Error('Too many download redirects'));
          }
          const nextUrl = new URL(res.headers.location, url).toString();
          return resolve(
            downloadFileWithProgress(nextUrl, destPath, expectedSize, onProgress, redirectsLeft - 1)
          );
        }

        if (code < 200 || code >= 300) {
          res.resume();
          return reject(new Error(`Download HTTP ${code}`));
        }

        const totalBytes = parseInt(res.headers['content-length'] || '0', 10) || expectedSize || 0;
        let receivedBytes = 0;
        let lastEmit = 0;

        const partPath = `${destPath}.part`;
        try {
          if (fs.existsSync(partPath)) fs.unlinkSync(partPath);
        } catch (_) {}

        const fileStream = fs.createWriteStream(partPath);

        res.on('data', (chunk) => {
          receivedBytes += chunk.length;
          const now = Date.now();
          if (now - lastEmit >= 80 || (totalBytes > 0 && receivedBytes >= totalBytes)) {
            lastEmit = now;
            const percent = totalBytes > 0 ? Math.min(100, (receivedBytes / totalBytes) * 100) : 0;
            onProgress({
              percent,
              downloadedMB: (receivedBytes / (1024 * 1024)).toFixed(1),
              totalMB: totalBytes > 0 ? (totalBytes / (1024 * 1024)).toFixed(1) : '?'
            });
          }
        });

        res.pipe(fileStream);

        fileStream.on('finish', () => {
          fileStream.close(() => {
            if (receivedBytes < 64 * 1024 || (totalBytes > 0 && receivedBytes < totalBytes)) {
              try { fs.unlinkSync(partPath); } catch (_) {}
              return reject(new Error('Incomplete installer download'));
            }
            try {
              if (fs.existsSync(destPath)) fs.unlinkSync(destPath);
              fs.renameSync(partPath, destPath);
              resolve(destPath);
            } catch (fsErr) {
              reject(fsErr);
            }
          });
        });

        fileStream.on('error', (err) => {
          try { fileStream.close(); } catch (_) {}
          try { if (fs.existsSync(partPath)) fs.unlinkSync(partPath); } catch (_) {}
          reject(err);
        });
      }
    );

    req.on('timeout', () => {
      req.destroy(new Error('Download timed out'));
    });
    req.on('error', reject);
  });
}

function launchInstallerAndQuit(installerPath) {
  if (!installerPath || !fs.existsSync(installerPath)) {
    if (latestUpdateInfo && latestUpdateInfo.htmlUrl) {
      shell.openExternal(latestUpdateInfo.htmlUrl);
    }
    return;
  }

  if (process.platform === 'win32') {
    // Wait ~1 second in a hidden detached helper so CamLink Player finishes closing
    // all processes cleanly before the standard Windows NSIS Setup wizard opens.
    const cmdArgs = ['/c', `ping 127.0.0.1 -n 2 > nul & start "" "${installerPath}"`];
    const child = spawn('cmd.exe', cmdArgs, {
      detached: true,
      stdio: 'ignore',
      windowsHide: true
    });
    child.unref();
    setTimeout(() => {
      app.quit();
    }, 100);
  } else {
    shell.openPath(installerPath).then(() => {
      setTimeout(() => app.quit(), 300);
    });
  }
}

async function startDownloadAndInstallUpdate() {
  if (isDownloadingUpdate) return;
  if (!latestUpdateInfo) return;

  // Fallback to GitHub Release web page if no binary installer was attached to the release
  if (!latestUpdateInfo.asset || !latestUpdateInfo.asset.url) {
    shell.openExternal(latestUpdateInfo.htmlUrl || GITHUB_RELEASES_PAGE);
    return;
  }

  // If already downloaded during this session, launch immediately
  if (downloadedInstallerPath && fs.existsSync(downloadedInstallerPath)) {
    sendUpdateEvent('installing');
    launchInstallerAndQuit(downloadedInstallerPath);
    return;
  }

  isDownloadingUpdate = true;
  const safeName = latestUpdateInfo.asset.name.replace(/[^a-zA-Z0-9._ -]/g, '_');
  const destPath = path.join(app.getPath('temp'), safeName);

  sendUpdateEvent('downloading', {
    percent: 0,
    downloadedMB: '0.0',
    totalMB: latestUpdateInfo.asset.size > 0
      ? (latestUpdateInfo.asset.size / (1024 * 1024)).toFixed(1)
      : '?'
  });

  try {
    await downloadFileWithProgress(
      latestUpdateInfo.asset.url,
      destPath,
      latestUpdateInfo.asset.size,
      (progress) => {
        sendUpdateEvent('downloading', progress);
      }
    );

    downloadedInstallerPath = destPath;
    isDownloadingUpdate = false;
    sendUpdateEvent('downloaded', { installerPath: destPath });

    // Launch standard installer automatically right after download finishes (brief 500ms visual confirmation)
    setTimeout(() => {
      sendUpdateEvent('installing');
      launchInstallerAndQuit(destPath);
    }, 500);
  } catch (err) {
    isDownloadingUpdate = false;
    console.error('Update download failed:', err);
    sendUpdateEvent('download-error', { message: err.message });
  }
}

// --- Main Window Creation ---
function createWindow() {
  const settings = loadSettingsFromDisk();
  const wb = settings.windowBounds || DEFAULT_SETTINGS.windowBounds;

  const winOpts = {
    width: wb.width || 1366,
    height: wb.height || 768,
    minWidth: 640,
    minHeight: 360,
    backgroundColor: '#000000',
    autoHideMenuBar: true,
    title: 'CamLink Player',
    webPreferences: {
      nodeIntegration: true,
      contextIsolation: false,
      backgroundThrottling: false,
      spellcheck: false
    }
  };

  if (typeof wb.x === 'number' && typeof wb.y === 'number') {
    winOpts.x = wb.x;
    winOpts.y = wb.y;
  }

  mainWindow = new BrowserWindow(winOpts);
  mainWindow.setMenuBarVisibility(false);

  if (wb.isMaximized) {
    mainWindow.maximize();
  }

  if (settings.alwaysOnTop) {
    mainWindow.setAlwaysOnTop(true, 'screen-saver');
  }

  mainWindow.loadFile('index.html');

  // Elevate renderer OS process priority once spawned for consistent frame pacing
  mainWindow.webContents.on('did-finish-load', () => {
    try {
      const rendererPid = mainWindow.webContents.getOSProcessId();
      if (rendererPid) {
        os.setPriority(rendererPid, os.constants.priority.PRIORITY_ABOVE_NORMAL);
      }
    } catch (_) {
      // Ignore if unsupported
    }
  });

  mainWindow.on('enter-full-screen', () => {
    mainWindow.webContents.send('fullscreen-state', true);
  });

  mainWindow.on('leave-full-screen', () => {
    mainWindow.webContents.send('fullscreen-state', false);
  });

  mainWindow.on('resize', persistWindowBounds);
  mainWindow.on('move', persistWindowBounds);
  mainWindow.on('close', persistWindowBounds);
}

// --- Settings IPC (Sync + Async so beforeunload & boot are 100% atomic) ---
ipcMain.on('get-settings-sync', (event) => {
  event.returnValue = loadSettingsFromDisk();
});

ipcMain.handle('get-settings', () => loadSettingsFromDisk());

ipcMain.on('save-settings', (_event, patch) => {
  if (patch && typeof patch === 'object') {
    saveSettingsToDisk(patch);
  }
});

ipcMain.on('save-settings-sync', (event, patch) => {
  if (patch && typeof patch === 'object') {
    event.returnValue = saveSettingsToDisk(patch);
  } else {
    event.returnValue = loadSettingsFromDisk();
  }
});

// Window & App IPC handlers
ipcMain.on('toggle-fullscreen', () => {
  if (!mainWindow || mainWindow.isDestroyed()) return;
  mainWindow.setFullScreen(!mainWindow.isFullScreen());
});

ipcMain.on('exit-fullscreen', () => {
  if (!mainWindow || mainWindow.isDestroyed()) return;
  mainWindow.setFullScreen(false);
});

ipcMain.handle('toggle-always-on-top', (_event, forceState) => {
  if (!mainWindow || mainWindow.isDestroyed()) return false;
  const next = typeof forceState === 'boolean' ? forceState : !mainWindow.isAlwaysOnTop();
  mainWindow.setAlwaysOnTop(next, 'screen-saver');
  saveSettingsToDisk({ alwaysOnTop: next });
  return next;
});

ipcMain.handle('get-app-info', () => ({
  version: app.getVersion(),
  isFullScreen: mainWindow && !mainWindow.isDestroyed() ? mainWindow.isFullScreen() : false,
  isAlwaysOnTop: mainWindow && !mainWindow.isDestroyed() ? mainWindow.isAlwaysOnTop() : false
}));

ipcMain.handle('save-screenshot', async (_event, dataUrl) => {
  try {
    const base64Data = dataUrl.replace(/^data:image\/png;base64,/, '');
    const buffer = Buffer.from(base64Data, 'base64');
    const capturesDir = getCapturesDir();

    const now = new Date();
    const pad = (n) => String(n).padStart(2, '0');
    const stamp = `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}_${pad(now.getHours())}-${pad(now.getMinutes())}-${pad(now.getSeconds())}`;
    const filename = `CamLink_${stamp}.png`;
    const filePath = path.join(capturesDir, filename);

    await fs.promises.writeFile(filePath, buffer);

    const img = nativeImage.createFromBuffer(buffer);
    if (!img.isEmpty()) {
      clipboard.writeImage(img);
    }

    return { ok: true, filename, filePath, capturesDir };
  } catch (err) {
    return { ok: false, error: err.message };
  }
});

ipcMain.on('open-captures-folder', () => {
  shell.openPath(getCapturesDir());
});

// Update IPC handlers
ipcMain.on('check-for-update', () => {
  checkForGitHubUpdates(true);
});

ipcMain.on('download-update', () => {
  startDownloadAndInstallUpdate();
});

ipcMain.on('install-update', () => {
  if (downloadedInstallerPath) {
    launchInstallerAndQuit(downloadedInstallerPath);
  } else {
    startDownloadAndInstallUpdate();
  }
});

ipcMain.on('open-release-page', () => {
  const url = (latestUpdateInfo && latestUpdateInfo.htmlUrl) || GITHUB_RELEASES_PAGE;
  shell.openExternal(url);
});

app.whenReady().then(() => {
  if (session && session.defaultSession) {
    session.defaultSession.setPermissionCheckHandler(() => true);
    session.defaultSession.setPermissionRequestHandler((_wc, _permission, callback) => {
      callback(true);
    });
  }

  const id = powerSaveBlocker.start('prevent-display-sleep');
  console.log(`Power save blocker started with ID: ${id}`);

  createWindow();

  // Automatically check GitHub Releases on startup once UI has loaded
  setTimeout(() => {
    checkForGitHubUpdates(false);
  }, 2500);

  app.on('activate', () => {
    if (BrowserWindow.getAllWindows().length === 0) createWindow();
  });
});

app.on('window-all-closed', () => {
  if (process.platform !== 'darwin') app.quit();
});
