const { ipcRenderer } = require('electron');
const translations = require('./translations');
const { LowLatencyRenderEngine } = require('./renderEngine');

// --- DOM Elements ---
const videoContainer = document.getElementById('video-container');
const videoElement = document.getElementById('stream-video');
const standbyScreen = document.getElementById('standby-screen');
const standbySubtitle = document.getElementById('standby-subtitle');
const standbyStartBtn = document.getElementById('standby-start-btn');

// Telemetry HUD & Toast
const telemetryHud = document.getElementById('telemetry-hud');
const hudRes = document.getElementById('hud-res');
const hudFps = document.getElementById('hud-fps');
const hudFrametime = document.getElementById('hud-frametime');
const hudEngine = document.getElementById('hud-engine');
const hudAudioLat = document.getElementById('hud-audio-lat');
const toastContainer = document.getElementById('toast-container');

// OSD Overlay, Tabs & Quick Bar
const uiOverlay = document.getElementById('ui-overlay');
const osdDrawer = document.getElementById('osd-drawer');
const closeDrawerBtn = document.getElementById('close-drawer-btn');
const tabButtons = document.querySelectorAll('.tab-btn');
const tabPanes = document.querySelectorAll('.tab-pane');

const startBtn = document.getElementById('start-btn');
const reconnectBtn = document.getElementById('reconnect-btn');
const quickMuteBtn = document.getElementById('quick-mute-btn');
const screenshotBtn = document.getElementById('screenshot-btn');
const pinWindowBtn = document.getElementById('pin-window-btn');
const hudToggleBtn = document.getElementById('hud-toggle-btn');
const fullscreenBtn = document.getElementById('fullscreen-btn');

// Tab 1: Sources & Latency
const videoSelect = document.getElementById('video-source');
const refreshDevicesBtn = document.getElementById('refresh-devices-btn');
const resolutionPresetSelect = document.getElementById('resolution-preset');
const renderModeSelect = document.getElementById('render-mode');

// Tab 2: Audio & Sync
const audioSelect = document.getElementById('audio-source');
const audioOutputSelect = document.getElementById('audio-output');
const volumeSlider = document.getElementById('volume-control');
const volumeValText = document.getElementById('volume-val');
const muteCheckbox = document.getElementById('mute-control');
const delaySlider = document.getElementById('audio-delay');
const delayValText = document.getElementById('delay-val');
const delayPresetBtns = document.querySelectorAll('.delay-preset-btn');

// Tab 3: Image & Display
const aspectModeSelect = document.getElementById('aspect-mode');
const fullRangeToggle = document.getElementById('full-range-toggle');
const sharpnessSlider = document.getElementById('sharpness-slider');
const sharpnessValText = document.getElementById('sharpness-val');
const contrastSlider = document.getElementById('contrast-slider');
const contrastValText = document.getElementById('contrast-val');
const saturationSlider = document.getElementById('saturation-slider');
const saturationValText = document.getElementById('saturation-val');
const brightnessSlider = document.getElementById('brightness-slider');
const brightnessValText = document.getElementById('brightness-val');
const resetImageBtn = document.getElementById('reset-image-btn');

// Tab 4: System & Updates
const languageSelect = document.getElementById('language-select');
const openCapturesBtn = document.getElementById('open-captures-btn');
const updateBtn = document.getElementById('update-btn');
const appVersionLabel = document.getElementById('app-version-label');

// Update Modal Elements
const updateModal = document.getElementById('update-modal');
const updateModalTitle = document.getElementById('update-modal-title');
const updateModalVersions = document.getElementById('update-modal-versions');
const updateNotesBox = document.getElementById('update-notes-box');
const updateProgressWrap = document.getElementById('update-progress-wrap');
const updateProgressText = document.getElementById('update-progress-text');
const updateProgressPct = document.getElementById('update-progress-pct');
const updateProgressFill = document.getElementById('update-progress-fill');
const updateLaterBtn = document.getElementById('update-later-btn');
const updateConfirmBtn = document.getElementById('update-confirm-btn');
const updateConfirmLabel = document.getElementById('update-confirm-label');

// --- Resolution / FPS Presets ---
const RESOLUTION_PRESETS = {
  auto: { label: 'Auto', width: { ideal: 1920 }, height: { ideal: 1080 }, frameRate: { ideal: 60 } },
  '720p60': { width: { exact: 1280 }, height: { exact: 720 }, frameRate: { ideal: 60, min: 50 } },
  '1080p60': { width: { ideal: 1920 }, height: { ideal: 1080 }, frameRate: { ideal: 60, min: 50 } },
  '1080p120': { width: { ideal: 1920 }, height: { ideal: 1080 }, frameRate: { ideal: 120, min: 60 } },
  '1440p60': { width: { ideal: 2560 }, height: { ideal: 1440 }, frameRate: { ideal: 60 } },
  '4k60': { width: { ideal: 3840 }, height: { ideal: 2160 }, frameRate: { ideal: 60 } }
};

// --- Application State ---
let appSettings = {};
let devicesInitialized = false;
let currentLang = 'fr';
let currentVideoStream = null;
let currentAudioStream = null;
let idleTimer = null;
let hideVisibilityTimer = null;
let isPlaying = false;
let isStartingStream = false;
let isMuted = false;
let isPinnedHud = false;
let isAlwaysOnTop = false;
let activeTab = null;

// Web Audio Low-Latency Graph
let audioCtx = null;
let audioSourceNode = null;
let audioDelayNode = null;
let gainNode = null;
let isDelayConnected = false;

// --- Persistent Settings Helpers ---
function persistSettings(patch, sync = false) {
  appSettings = Object.assign(appSettings, patch);
  if (sync) {
    ipcRenderer.sendSync('save-settings-sync', patch);
  } else {
    ipcRenderer.send('save-settings', patch);
  }
}

function getSelectedOptionLabel(selectEl) {
  const opt = selectEl.options[selectEl.selectedIndex];
  return opt && opt.value ? opt.text.trim() : '';
}

function persistSelectedSources(sync = false) {
  if (!devicesInitialized) return;
  const videoId = videoSelect.value || '';
  const videoLabel = videoId ? getSelectedOptionLabel(videoSelect) : appSettings.videoDeviceLabel || '';

  const audioId = audioSelect.value || 'none';
  const isAudioNone = audioId === 'none';
  const audioLabel = !isAudioNone ? getSelectedOptionLabel(audioSelect) : '';

  const sinkId = audioOutputSelect.value || 'default';
  const sinkLabel = sinkId !== 'default' ? getSelectedOptionLabel(audioOutputSelect) : '';

  persistSettings(
    {
      videoDeviceId: videoId || appSettings.videoDeviceId || '',
      videoDeviceLabel: videoLabel,
      audioDeviceId: audioId,
      audioDeviceLabel: audioLabel,
      audioExplicitNone: isAudioNone,
      audioOutputId: sinkId,
      audioOutputLabel: sinkLabel
    },
    sync
  );
}

function loadInitialSettings() {
  const disk = ipcRenderer.sendSync('get-settings-sync') || {};

  // One-time migration from legacy localStorage if settings.json hasn't stored values yet
  const migrated = {};
  if (!disk._migratedV121) {
    const lsLang = localStorage.getItem('camlinkLanguage');
    const lsVid = localStorage.getItem('camlinkVideoId');
    const lsAud = localStorage.getItem('camlinkAudioId');
    const lsSink = localStorage.getItem('camlinkAudioSinkId');
    const lsPreset = localStorage.getItem('camlinkResPreset');
    const lsEngine = localStorage.getItem('camlinkRenderMode');
    const lsVol = localStorage.getItem('camlinkVolume');
    const lsMute = localStorage.getItem('camlinkMuted');
    const lsDelay = localStorage.getItem('camlinkAudioDelayV2');
    const lsAspect = localStorage.getItem('camlinkAspectMode');
    const lsFull = localStorage.getItem('camlinkFullRange');
    const lsSharp = localStorage.getItem('camlinkSharpness');
    const lsCon = localStorage.getItem('camlinkContrast');
    const lsSat = localStorage.getItem('camlinkSaturation');
    const lsBri = localStorage.getItem('camlinkBrightness');
    const lsHud = localStorage.getItem('camlinkPinHud');
    const lsTab = localStorage.getItem('camlinkOpenTab');

    if (!disk.language && (lsLang === 'fr' || lsLang === 'en')) migrated.language = lsLang;
    if (!disk.videoDeviceId && lsVid) migrated.videoDeviceId = lsVid;
    if (!disk.audioDeviceId && lsAud) {
      migrated.audioDeviceId = lsAud;
      migrated.audioExplicitNone = lsAud === 'none';
    }
    if (disk.audioOutputId === 'default' && lsSink) migrated.audioOutputId = lsSink;
    if (lsPreset && RESOLUTION_PRESETS[lsPreset] && disk.resolutionPreset === '1080p60') migrated.resolutionPreset = lsPreset;
    if (lsEngine && disk.renderMode === 'webgl-direct') migrated.renderMode = lsEngine;
    if (lsVol !== null && disk.volume === 100) migrated.volume = parseInt(lsVol, 10);
    if (lsMute !== null && !disk.muted) migrated.muted = lsMute === 'true';
    if (lsDelay !== null && disk.audioDelay === 0) migrated.audioDelay = parseInt(lsDelay, 10);
    if (lsAspect && disk.aspectMode === 'contain') migrated.aspectMode = lsAspect;
    if (lsFull !== null && !disk.fullRange) migrated.fullRange = lsFull === 'true';
    if (lsSharp !== null && disk.sharpness === 0) migrated.sharpness = parseInt(lsSharp, 10);
    if (lsCon !== null && disk.contrast === 100) migrated.contrast = parseInt(lsCon, 10);
    if (lsSat !== null && disk.saturation === 100) migrated.saturation = parseInt(lsSat, 10);
    if (lsBri !== null && disk.brightness === 0) migrated.brightness = parseInt(lsBri, 10);
    if (lsHud !== null && !disk.pinHud) migrated.pinHud = lsHud === 'true';
    if (lsTab && disk.openTab === 'closed') migrated.openTab = lsTab;
    migrated._migratedV121 = true;
  }

  appSettings = Object.assign({}, disk, migrated);
  if (Object.keys(migrated).length > 0) {
    persistSettings(migrated, true);
  }
}

// Instantiate Dual Low-Latency Render Engine
const renderEngine = new LowLatencyRenderEngine({
  container: videoContainer,
  videoElement,
  onTelemetry: handleTelemetry,
  onFallback: () => {
    const t = translations[currentLang];
    renderModeSelect.value = 'native-video';
    persistSettings({ renderMode: 'native-video' });
    showToast(t.toastFallbackNative, 'info');
  }
});

// --- Initialization ---
async function init() {
  try {
    loadInitialSettings();

    // 1. Language
    if (appSettings.language === 'en' || appSettings.language === 'fr') {
      currentLang = appSettings.language;
    } else {
      const sys = navigator.language.split('-')[0];
      currentLang = sys === 'en' ? 'en' : 'fr';
      persistSettings({ language: currentLang });
    }
    languageSelect.value = currentLang;

    // 2. Audio & Delay Settings
    const delayVal = typeof appSettings.audioDelay === 'number' ? appSettings.audioDelay : 0;
    delaySlider.value = delayVal;
    delayValText.textContent = `${delayVal} ms`;

    const volVal = typeof appSettings.volume === 'number' ? appSettings.volume : 100;
    volumeSlider.value = volVal;
    volumeValText.textContent = `${volVal}%`;

    isMuted = Boolean(appSettings.muted);
    syncMuteUI();

    // 3. Render Engine & Resolution Preset
    const savedRenderMode = appSettings.renderMode || 'webgl-direct';
    renderModeSelect.value = savedRenderMode;

    const savedResPreset = appSettings.resolutionPreset || '1080p60';
    if (RESOLUTION_PRESETS[savedResPreset]) {
      resolutionPresetSelect.value = savedResPreset;
    }

    // 4. Image & Aspect Settings
    const savedAspect = appSettings.aspectMode || 'contain';
    aspectModeSelect.value = savedAspect;
    renderEngine.setAspectMode(savedAspect);

    loadImageSettings();

    // 5. Pinned HUD, Always-on-Top & Drawer State
    isPinnedHud = Boolean(appSettings.pinHud);
    hudToggleBtn.classList.toggle('active', isPinnedHud);
    updateHudVisibility();

    isAlwaysOnTop = Boolean(appSettings.alwaysOnTop);
    pinWindowBtn.classList.toggle('active', isAlwaysOnTop);

    if (appSettings.openTab && appSettings.openTab !== 'closed') {
      setActiveTab(appSettings.openTab, false);
    } else {
      setActiveTab(null, false);
    }

    // 6. Query main process version & live window state
    ipcRenderer
      .invoke('get-app-info')
      .then((info) => {
        if (info && info.version) {
          appVersionLabel.textContent = `v${info.version}`;
        }
        if (info && typeof info.isAlwaysOnTop === 'boolean') {
          isAlwaysOnTop = info.isAlwaysOnTop;
          pinWindowBtn.classList.toggle('active', isAlwaysOnTop);
        }
      })
      .catch(() => {});

    // 7. Fast Device Enumeration
    const devices = await navigator.mediaDevices.enumerateDevices();
    const hasLabels = devices.some((d) => d.label && d.label.trim().length > 0);
    if (!hasLabels) {
      await navigator.mediaDevices
        .getUserMedia({ video: true, audio: false })
        .then((s) => s.getTracks().forEach((tr) => tr.stop()))
        .catch((err) => console.warn('Initial permission probe failed:', err));
    }

    await getDevices();
    updateUI(false);

    // 8. Auto-start capture card feed immediately if found
    if (videoSelect.value) {
      await startStream();
    } else {
      setActiveTab('latency', false);
    }
  } catch (err) {
    console.error('Initialization error:', err);
  }
}

function loadImageSettings() {
  const fullRange = Boolean(appSettings.fullRange);
  const sharpness = typeof appSettings.sharpness === 'number' ? appSettings.sharpness : 0;
  const contrast = typeof appSettings.contrast === 'number' ? appSettings.contrast : 100;
  const saturation = typeof appSettings.saturation === 'number' ? appSettings.saturation : 100;
  const brightness = typeof appSettings.brightness === 'number' ? appSettings.brightness : 0;

  fullRangeToggle.checked = fullRange;
  sharpnessSlider.value = sharpness;
  sharpnessValText.textContent = `${sharpness}%`;
  contrastSlider.value = contrast;
  contrastValText.textContent = `${contrast}%`;
  saturationSlider.value = saturation;
  saturationValText.textContent = `${saturation}%`;
  brightnessSlider.value = brightness;
  brightnessValText.textContent = `${brightness > 0 ? '+' : ''}${brightness}%`;

  applyImageParamsFromControls();
}

function applyImageParamsFromControls() {
  const fullRange = fullRangeToggle.checked;
  const sharpness = parseInt(sharpnessSlider.value, 10) / 100.0;
  const contrast = parseInt(contrastSlider.value, 10) / 100.0;
  const saturation = parseInt(saturationSlider.value, 10) / 100.0;
  const brightness = parseInt(brightnessSlider.value, 10) / 100.0;

  renderEngine.setImageParams({
    fullRange,
    sharpness,
    contrast,
    saturation,
    brightness
  });
}

// --- Reliable Device Matching (by ID first, then by exact hardware Label!) ---
function selectOptionByIdOrLabel(selectEl, targetId, targetLabel) {
  const opts = Array.from(selectEl.options);
  if (targetId) {
    const byId = opts.find((o) => o.value === targetId);
    if (byId) {
      selectEl.value = byId.value;
      return true;
    }
  }
  if (targetLabel) {
    const norm = targetLabel.trim().toLowerCase();
    const byLabel = opts.find((o) => o.value && o.value !== 'none' && o.text.trim().toLowerCase() === norm);
    if (byLabel) {
      selectEl.value = byLabel.value;
      return true;
    }
  }
  return false;
}

async function getDevices() {
  try {
    const deviceInfos = await navigator.mediaDevices.enumerateDevices();

    // Only read current DOM select values AFTER initial device list has been populated once!
    // Otherwise initial placeholder values ('none' / 'default') would overwrite saved settings!
    const targetVideoId = devicesInitialized ? (videoSelect.value || appSettings.videoDeviceId) : appSettings.videoDeviceId;
    const targetVideoLabel = appSettings.videoDeviceLabel || '';

    const targetAudioId = devicesInitialized ? audioSelect.value : appSettings.audioDeviceId;
    const targetAudioLabel = appSettings.audioDeviceLabel || '';
    const explicitAudioNone = devicesInitialized
      ? audioSelect.value === 'none'
      : Boolean(appSettings.audioExplicitNone || appSettings.audioDeviceId === 'none');

    const targetSinkId = devicesInitialized ? audioOutputSelect.value : (appSettings.audioOutputId || 'default');
    const targetSinkLabel = appSettings.audioOutputLabel || '';

    videoSelect.innerHTML = '';
    audioSelect.innerHTML = '';
    audioOutputSelect.innerHTML = '';

    const t = translations[currentLang];
    videoSelect.appendChild(new Option(t.selectVideo, ''));
    audioSelect.appendChild(new Option(t.selectAudio, 'none'));
    audioOutputSelect.appendChild(new Option(t.defaultOutput, 'default'));

    let vIdx = 1;
    let aInIdx = 1;
    let aOutIdx = 1;

    deviceInfos.forEach((info) => {
      if (info.kind === 'videoinput') {
        const opt = new Option(info.label || `Camera ${vIdx++}`, info.deviceId);
        videoSelect.appendChild(opt);
      } else if (info.kind === 'audioinput') {
        const opt = new Option(info.label || `Audio In ${aInIdx++}`, info.deviceId);
        audioSelect.appendChild(opt);
      } else if (info.kind === 'audiooutput' && info.deviceId !== 'default' && info.deviceId !== 'communications') {
        const opt = new Option(info.label || `Speaker ${aOutIdx++}`, info.deviceId);
        audioOutputSelect.appendChild(opt);
      }
    });

    // 1. Restore Video Source (or auto-detect capture card if none matched)
    const matchedVideo = selectOptionByIdOrLabel(videoSelect, targetVideoId, targetVideoLabel);
    if (!matchedVideo) {
      autoSelectCaptureVideo();
    }

    // 2. Restore Audio Input Source
    if (explicitAudioNone) {
      audioSelect.value = 'none';
    } else {
      const matchedAudio = selectOptionByIdOrLabel(audioSelect, targetAudioId, targetAudioLabel);
      if (!matchedAudio) {
        autoSelectCaptureAudio();
      }
    }

    // 3. Restore Audio Output Sink
    if (targetSinkId === 'default' && !targetSinkLabel) {
      audioOutputSelect.value = 'default';
    } else {
      const matchedSink = selectOptionByIdOrLabel(audioOutputSelect, targetSinkId, targetSinkLabel);
      if (!matchedSink) {
        audioOutputSelect.value = 'default';
      }
    }

    devicesInitialized = true;
  } catch (err) {
    console.error('Error enumerating devices:', err);
  }
}

const CAPTURE_KEYWORDS = [
  'cam link',
  'camlink',
  'ugreen',
  'usb video',
  'usb3',
  'hdmi',
  'capture',
  'ms2109',
  'ms2130',
  'elgato',
  'avermedia',
  'shadowcast',
  'fhd'
];

function autoSelectCaptureVideo() {
  for (const option of videoSelect.options) {
    const label = option.text.toLowerCase();
    if (CAPTURE_KEYWORDS.some((kw) => label.includes(kw))) {
      videoSelect.value = option.value;
      break;
    }
  }
}

function autoSelectCaptureAudio() {
  for (const option of audioSelect.options) {
    const label = option.text.toLowerCase();
    if (CAPTURE_KEYWORDS.some((kw) => label.includes(kw))) {
      audioSelect.value = option.value;
      break;
    }
  }
}

// --- Stream & Low-Latency Audio Pipeline ---
function buildVideoConstraints(deviceId, presetKey) {
  const preset = RESOLUTION_PRESETS[presetKey] || RESOLUTION_PRESETS['1080p60'];
  return {
    audio: false,
    video: {
      deviceId: { exact: deviceId },
      width: preset.width,
      height: preset.height,
      frameRate: preset.frameRate,
      resizeMode: 'none'
    }
  };
}

async function startStream() {
  if (isStartingStream) return;
  const t = translations[currentLang];
  const videoSource = videoSelect.value;
  const audioSource = audioSelect.value;
  const presetKey = resolutionPresetSelect.value || '1080p60';
  const renderMode = renderModeSelect.value || 'webgl-direct';

  if (!videoSource) {
    showToast(t.errorVideo, 'warn');
    setActiveTab('latency');
    return;
  }

  isStartingStream = true;

  // Persist selected devices (ID + Label) and stream configuration
  persistSelectedSources();
  persistSettings({
    resolutionPreset: presetKey,
    renderMode
  });

  stopStreamsOnly();

  try {
    let stream = null;
    try {
      stream = await navigator.mediaDevices.getUserMedia(buildVideoConstraints(videoSource, presetKey));
    } catch (constraintErr) {
      if (constraintErr.name === 'OverconstrainedError') {
        console.warn('Preset overconstrained, falling back to native ideal constraints:', constraintErr);
        stream = await navigator.mediaDevices.getUserMedia({
          audio: false,
          video: {
            deviceId: { exact: videoSource },
            width: { ideal: 1920 },
            height: { ideal: 1080 },
            frameRate: { ideal: 60 },
            resizeMode: 'none'
          }
        });
        showToast(t.toastPresetFallback, 'info');
      } else {
        throw constraintErr;
      }
    }

    currentVideoStream = stream;

    const videoTrack = currentVideoStream.getVideoTracks()[0];
    if (videoTrack) {
      videoTrack.addEventListener('ended', () => {
        handleStreamDisconnected();
      });
    }

    const activeEngine = await renderEngine.start(currentVideoStream, renderMode);

    if (videoTrack && videoTrack.getSettings) {
      const s = videoTrack.getSettings();
      if (s.width && s.height) {
        hudRes.textContent = `${s.width}×${s.height}`;
      }
      if (s.frameRate) {
        hudFps.textContent = `${Math.round(s.frameRate)} FPS`;
      }
    }
    hudEngine.textContent = activeEngine === 'webgl-direct' ? '⚡ WebGL Direct' : '🖥️ Direct Video';

    if (audioSource && audioSource !== 'none') {
      await startAudioPipeline(audioSource);
    } else {
      hudAudioLat.textContent = 'OFF';
    }

    isPlaying = true;
    standbyScreen.classList.add('hidden');
    startBtn.querySelector('span').textContent = t.playing;
    startBtn.classList.add('playing');

    updateHudVisibility();
    resetIdleTimer();
  } catch (err) {
    console.error('Error starting stream:', err);
    isPlaying = false;
    standbyScreen.classList.remove('hidden');

    if (err.name === 'NotAllowedError' || (err.message && err.message.toLowerCase().includes('permission denied'))) {
      standbySubtitle.textContent = t.errorPermission;
      showToast(t.errorPermissionShort, 'error', 6500);
    } else {
      standbySubtitle.textContent = t.errorStream + err.message;
      showToast(t.errorStream + err.message, 'error', 5000);
    }
  } finally {
    isStartingStream = false;
  }
}

async function startAudioPipeline(audioDeviceId) {
  try {
    currentAudioStream = await navigator.mediaDevices.getUserMedia({
      video: false,
      audio: {
        deviceId: { exact: audioDeviceId },
        echoCancellation: false,
        noiseSuppression: false,
        autoGainControl: false,
        latency: 0,
        channelCount: 2,
        sampleRate: 48000
      }
    });

    if (!audioCtx) {
      const AudioContextClass = window.AudioContext || window.webkitAudioContext;
      audioCtx = new AudioContextClass({
        latencyHint: 0,
        sampleRate: 48000
      });
    }

    const sinkId = audioOutputSelect.value;
    if (sinkId && typeof audioCtx.setSinkId === 'function') {
      try {
        await audioCtx.setSinkId(sinkId === 'default' ? '' : sinkId);
      } catch (sinkErr) {
        console.warn('setSinkId warning:', sinkErr);
      }
    }

    if (audioCtx.state === 'suspended') {
      await audioCtx.resume();
    }

    disconnectAudioNodes();

    audioSourceNode = audioCtx.createMediaStreamSource(currentAudioStream);
    audioDelayNode = audioCtx.createDelay(0.5);
    gainNode = audioCtx.createGain();
    gainNode.gain.value = isMuted ? 0 : parseInt(volumeSlider.value, 10) / 100.0;

    wireAudioRouting(parseInt(delaySlider.value, 10));
    updateAudioLatencyBadge();
  } catch (audioErr) {
    console.warn('Audio capture failed (continuing video-only):', audioErr);
    hudAudioLat.textContent = 'ERR';
  }
}

function wireAudioRouting(delayMs) {
  if (!audioCtx || !audioSourceNode || !gainNode) return;

  try { audioSourceNode.disconnect(); } catch (_) {}
  try { if (audioDelayNode) audioDelayNode.disconnect(); } catch (_) {}
  try { gainNode.disconnect(); } catch (_) {}

  if (delayMs <= 0) {
    audioSourceNode.connect(gainNode);
    gainNode.connect(audioCtx.destination);
    isDelayConnected = false;
  } else {
    audioDelayNode.delayTime.value = delayMs / 1000.0;
    audioSourceNode.connect(audioDelayNode);
    audioDelayNode.connect(gainNode);
    gainNode.connect(audioCtx.destination);
    isDelayConnected = true;
  }
}

function updateAudioLatencyBadge() {
  if (!audioCtx) return;
  const hwLatMs = Math.round(((audioCtx.baseLatency || 0) + (audioCtx.outputLatency || 0)) * 1000);
  const userDelay = parseInt(delaySlider.value, 10) || 0;
  const total = hwLatMs + userDelay;
  hudAudioLat.textContent = `🔊 ${total > 0 ? total + 'ms' : '<5ms'}`;
}

function disconnectAudioNodes() {
  if (audioSourceNode) {
    try { audioSourceNode.disconnect(); } catch (_) {}
    audioSourceNode = null;
  }
  if (audioDelayNode) {
    try { audioDelayNode.disconnect(); } catch (_) {}
    audioDelayNode = null;
  }
  if (gainNode) {
    try { gainNode.disconnect(); } catch (_) {}
    gainNode = null;
  }
}

function stopStreamsOnly() {
  renderEngine.stop();
  disconnectAudioNodes();

  if (currentVideoStream) {
    currentVideoStream.getTracks().forEach((tr) => tr.stop());
    currentVideoStream = null;
  }
  if (currentAudioStream) {
    currentAudioStream.getTracks().forEach((tr) => tr.stop());
    currentAudioStream = null;
  }
}

function handleStreamDisconnected() {
  const t = translations[currentLang];
  stopStreamsOnly();
  isPlaying = false;
  startBtn.querySelector('span').textContent = t.start;
  startBtn.classList.remove('playing');
  standbySubtitle.textContent = t.signalLost;
  standbyScreen.classList.remove('hidden');
  showUI();
  showToast(t.signalLost, 'warn');
}

// --- Telemetry HUD Updates ---
function handleTelemetry(stats) {
  if (stats.width && stats.height) {
    hudRes.textContent = `${stats.width}×${stats.height}`;
  }
  if (typeof stats.fps === 'number') {
    hudFps.textContent = `${stats.fps.toFixed(stats.fps % 1 === 0 ? 0 : 1)} FPS`;
  }
  if (typeof stats.frameTimeMs === 'number' && stats.frameTimeMs > 0) {
    hudFrametime.textContent = `${stats.frameTimeMs.toFixed(1)} ms`;
  }
  if (stats.engine) {
    hudEngine.textContent = stats.engine === 'webgl-direct' ? '⚡ WebGL Direct' : '🖥️ Direct Video';
  }
  if (audioCtx && currentAudioStream) {
    updateAudioLatencyBadge();
  }
}

function updateHudVisibility() {
  const osdVisible = uiOverlay.classList.contains('visible');
  const shouldShow = isPlaying && (isPinnedHud || osdVisible);
  telemetryHud.classList.toggle('hidden', !shouldShow);
}

// --- OSD Drawer, Tabs & Idle Auto-Hide ---
function setActiveTab(tabName, persist = true) {
  if (!tabName || activeTab === tabName) {
    activeTab = null;
    osdDrawer.classList.add('collapsed');
    tabButtons.forEach((btn) => btn.classList.remove('active'));
    if (persist) persistSettings({ openTab: 'closed' });
    return;
  }

  activeTab = tabName;
  osdDrawer.classList.remove('collapsed');

  tabButtons.forEach((btn) => {
    btn.classList.toggle('active', btn.dataset.tab === tabName);
  });

  tabPanes.forEach((pane) => {
    pane.classList.toggle('active', pane.id === `tab-${tabName}`);
  });

  if (persist) persistSettings({ openTab: tabName });
}

function hideUI() {
  if (!isPlaying) return;
  if (!updateModal.classList.contains('hidden')) return;
  uiOverlay.classList.remove('visible');
  uiOverlay.classList.add('hidden-osd');
  document.body.classList.add('hide-cursor');
  updateHudVisibility();

  clearTimeout(hideVisibilityTimer);
  hideVisibilityTimer = setTimeout(() => {
    if (uiOverlay.classList.contains('hidden-osd')) {
      uiOverlay.style.visibility = 'hidden';
    }
  }, 230);
}

function showUI() {
  clearTimeout(hideVisibilityTimer);
  uiOverlay.style.visibility = 'visible';
  uiOverlay.classList.remove('hidden-osd');
  uiOverlay.classList.add('visible');
  document.body.classList.remove('hide-cursor');
  updateHudVisibility();
}

function resetIdleTimer() {
  showUI();
  clearTimeout(idleTimer);
  if (isPlaying) {
    const timeoutMs = activeTab ? 4500 : 2200;
    idleTimer = setTimeout(hideUI, timeoutMs);
  }
}

// --- Toast Notification Helper ---
function showToast(message, type = 'info', durationMs = 2600, actionLabel = null, onAction = null) {
  const toast = document.createElement('div');
  toast.className = `osd-toast toast-${type}`;

  const span = document.createElement('span');
  span.textContent = message;
  toast.appendChild(span);

  if (actionLabel && typeof onAction === 'function') {
    const btn = document.createElement('button');
    btn.className = 'toast-action-btn';
    btn.textContent = actionLabel;
    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      onAction();
      toast.remove();
    });
    toast.appendChild(btn);
  }

  toastContainer.appendChild(toast);

  setTimeout(() => {
    toast.classList.add('fade-out');
    setTimeout(() => toast.remove(), 250);
  }, durationMs);
}

// --- Audio Mute & Volume Controls ---
function syncMuteUI() {
  muteCheckbox.checked = isMuted;
  quickMuteBtn.classList.toggle('muted', isMuted);
  const unmutedIcon = quickMuteBtn.querySelector('.icon-unmuted');
  const mutedIcon = quickMuteBtn.querySelector('.icon-muted');
  if (unmutedIcon && mutedIcon) {
    unmutedIcon.classList.toggle('hidden', isMuted);
    mutedIcon.classList.toggle('hidden', !isMuted);
  }
}

function toggleMute(forceState = null, notify = false) {
  isMuted = typeof forceState === 'boolean' ? forceState : !isMuted;
  persistSettings({ muted: isMuted });
  syncMuteUI();

  if (audioCtx && gainNode) {
    gainNode.gain.value = isMuted ? 0 : parseInt(volumeSlider.value, 10) / 100.0;
  }

  if (notify) {
    const t = translations[currentLang];
    showToast(isMuted ? t.toastMuted : `${t.volume}: ${volumeSlider.value}%`, 'info', 1400);
  }
}

function adjustVolume(delta) {
  let newVal = parseInt(volumeSlider.value, 10) + delta;
  newVal = Math.max(0, Math.min(100, newVal));
  volumeSlider.value = newVal;
  volumeValText.textContent = `${newVal}%`;
  persistSettings({ volume: newVal });

  if (newVal > 0 && isMuted) {
    toggleMute(false, false);
  } else if (gainNode && !isMuted) {
    gainNode.gain.value = newVal / 100.0;
  }

  const t = translations[currentLang];
  showToast(`${t.volume}: ${newVal}%`, 'info', 1200);
}

// --- Instant Disk + Clipboard Screenshot ---
async function takeScreenshot() {
  if (!isPlaying) return;
  const t = translations[currentLang];

  try {
    const dataUrl = await renderEngine.captureScreenshot();
    if (!dataUrl) return;

    const res = await ipcRenderer.invoke('save-screenshot', dataUrl);
    if (res && res.ok) {
      showToast(
        `${t.toastScreenshotSaved} (${res.filename})`,
        'success',
        3600,
        t.openFolder,
        () => ipcRenderer.send('open-captures-folder')
      );
    } else {
      showToast(t.toastScreenshotError, 'error');
    }
  } catch (err) {
    console.error('Failed to take screenshot:', err);
  }
}

// --- Always-on-Top & Pinned HUD ---
async function toggleAlwaysOnTop() {
  const t = translations[currentLang];
  isAlwaysOnTop = await ipcRenderer.invoke('toggle-always-on-top');
  appSettings.alwaysOnTop = isAlwaysOnTop;
  pinWindowBtn.classList.toggle('active', isAlwaysOnTop);
  showToast(isAlwaysOnTop ? t.toastPinnedOn : t.toastPinnedOff, 'info', 1600);
}

function togglePinnedHud() {
  const t = translations[currentLang];
  isPinnedHud = !isPinnedHud;
  persistSettings({ pinHud: isPinnedHud });
  hudToggleBtn.classList.toggle('active', isPinnedHud);
  updateHudVisibility();
  showToast(isPinnedHud ? t.toastHudPinned : t.toastHudAuto, 'info', 1600);
}

// --- UI Translation Sync ---
function updateUI(refreshDevices = true) {
  const t = translations[currentLang];

  document.querySelectorAll('[data-i18n]').forEach((el) => {
    const key = el.getAttribute('data-i18n');
    if (t[key]) el.textContent = t[key];
  });

  document.querySelectorAll('[data-i18n-title]').forEach((el) => {
    const key = el.getAttribute('data-i18n-title');
    if (t[key]) el.title = t[key];
  });

  startBtn.querySelector('span').textContent = isPlaying ? t.playing : t.start;

  if (refreshDevices) {
    getDevices();
  }
}

// --- Event Listeners ---
tabButtons.forEach((btn) => {
  btn.addEventListener('click', (e) => {
    e.stopPropagation();
    setActiveTab(btn.dataset.tab);
    resetIdleTimer();
  });
});

closeDrawerBtn.addEventListener('click', (e) => {
  e.stopPropagation();
  setActiveTab(null);
});

startBtn.addEventListener('click', startStream);
standbyStartBtn.addEventListener('click', startStream);
reconnectBtn.addEventListener('click', () => {
  const t = translations[currentLang];
  showToast(t.toastReconnecting, 'info', 1400);
  startStream();
});

refreshDevicesBtn.addEventListener('click', async () => {
  await getDevices();
  const t = translations[currentLang];
  showToast(t.toastDevicesRefreshed, 'info', 1500);
});

// Persist source selections immediately whenever changed, even if stream isn't playing yet!
videoSelect.addEventListener('change', () => {
  persistSelectedSources();
  if (videoSelect.value) startStream();
});

audioSelect.addEventListener('change', () => {
  persistSelectedSources();
  if (isPlaying) startStream();
});

resolutionPresetSelect.addEventListener('change', () => {
  persistSettings({ resolutionPreset: resolutionPresetSelect.value });
  if (isPlaying) startStream();
});

renderModeSelect.addEventListener('change', async () => {
  const nextMode = renderModeSelect.value;
  persistSettings({ renderMode: nextMode });
  if (isPlaying && currentVideoStream) {
    const active = await renderEngine.start(currentVideoStream, nextMode);
    hudEngine.textContent = active === 'webgl-direct' ? '⚡ WebGL Direct' : '🖥️ Direct Video';
  }
});

audioOutputSelect.addEventListener('change', async () => {
  persistSelectedSources();
  const sinkId = audioOutputSelect.value;
  if (audioCtx && typeof audioCtx.setSinkId === 'function') {
    try {
      await audioCtx.setSinkId(sinkId === 'default' ? '' : sinkId);
      updateAudioLatencyBadge();
    } catch (err) {
      console.warn('Failed to switch audio sink:', err);
    }
  }
});

volumeSlider.addEventListener('input', (e) => {
  const val = parseInt(e.target.value, 10);
  volumeValText.textContent = `${val}%`;
  persistSettings({ volume: val });
  if (gainNode && !isMuted) {
    gainNode.gain.value = val / 100.0;
  }
});

muteCheckbox.addEventListener('change', (e) => {
  toggleMute(e.target.checked, false);
});

quickMuteBtn.addEventListener('click', () => {
  toggleMute(null, true);
});

delaySlider.addEventListener('input', (e) => {
  const ms = parseInt(e.target.value, 10);
  delayValText.textContent = `${ms} ms`;
  persistSettings({ audioDelay: ms });

  if (audioCtx && audioSourceNode) {
    if ((ms === 0 && isDelayConnected) || (ms > 0 && !isDelayConnected)) {
      wireAudioRouting(ms);
    } else if (ms > 0 && audioDelayNode) {
      audioDelayNode.delayTime.value = ms / 1000.0;
    }
    updateAudioLatencyBadge();
  }
});

delayPresetBtns.forEach((btn) => {
  btn.addEventListener('click', () => {
    const ms = parseInt(btn.dataset.delay, 10);
    delaySlider.value = ms;
    delaySlider.dispatchEvent(new Event('input'));
  });
});

// Image & Aspect Controls
aspectModeSelect.addEventListener('change', () => {
  const mode = aspectModeSelect.value;
  persistSettings({ aspectMode: mode });
  renderEngine.setAspectMode(mode);
});

fullRangeToggle.addEventListener('change', () => {
  persistSettings({ fullRange: fullRangeToggle.checked });
  applyImageParamsFromControls();
});

sharpnessSlider.addEventListener('input', () => {
  const val = parseInt(sharpnessSlider.value, 10);
  sharpnessValText.textContent = `${val}%`;
  persistSettings({ sharpness: val });
  applyImageParamsFromControls();
});

contrastSlider.addEventListener('input', () => {
  const val = parseInt(contrastSlider.value, 10);
  contrastValText.textContent = `${val}%`;
  persistSettings({ contrast: val });
  applyImageParamsFromControls();
});

saturationSlider.addEventListener('input', () => {
  const val = parseInt(saturationSlider.value, 10);
  saturationValText.textContent = `${val}%`;
  persistSettings({ saturation: val });
  applyImageParamsFromControls();
});

brightnessSlider.addEventListener('input', () => {
  const val = parseInt(brightnessSlider.value, 10);
  brightnessValText.textContent = `${val > 0 ? '+' : ''}${val}%`;
  persistSettings({ brightness: val });
  applyImageParamsFromControls();
});

resetImageBtn.addEventListener('click', () => {
  fullRangeToggle.checked = false;
  sharpnessSlider.value = 0;
  sharpnessValText.textContent = '0%';
  contrastSlider.value = 100;
  contrastValText.textContent = '100%';
  saturationSlider.value = 100;
  saturationValText.textContent = '100%';
  brightnessSlider.value = 0;
  brightnessValText.textContent = '0%';

  persistSettings({
    fullRange: false,
    sharpness: 0,
    contrast: 100,
    saturation: 100,
    brightness: 0
  });
  applyImageParamsFromControls();
});

// Quick Bar Buttons
screenshotBtn.addEventListener('click', takeScreenshot);
pinWindowBtn.addEventListener('click', toggleAlwaysOnTop);
hudToggleBtn.addEventListener('click', togglePinnedHud);
fullscreenBtn.addEventListener('click', () => ipcRenderer.send('toggle-fullscreen'));
openCapturesBtn.addEventListener('click', () => ipcRenderer.send('open-captures-folder'));

ipcRenderer.on('fullscreen-state', (_e, isFs) => {
  fullscreenBtn.classList.toggle('active', isFs);
});

videoContainer.addEventListener('dblclick', (e) => {
  if (uiOverlay.contains(e.target) || updateModal.contains(e.target)) return;
  ipcRenderer.send('toggle-fullscreen');
});

languageSelect.addEventListener('change', (e) => {
  currentLang = e.target.value;
  persistSettings({ language: currentLang });
  updateUI();
});

// Auto-updater UI handlers
let pendingUpdateInfo = null;

function formatReleaseNotes(rawNotes) {
  if (!rawNotes) return '';
  return rawNotes
    .replace(/^#+\s*/gm, '')
    .replace(/\*\*(.*?)\*\*/g, '$1')
    .replace(/`([^`]+)`/g, '$1')
    .trim();
}

function openUpdateModal(info) {
  const t = translations[currentLang];
  pendingUpdateInfo = info;

  showUI();
  updateModalTitle.textContent = `CamLink Player v${info.version}`;
  updateModalVersions.textContent = `v${info.currentVersion}  ➔  v${info.version}`;

  const cleanedNotes = formatReleaseNotes(info.notes);
  if (cleanedNotes) {
    updateNotesBox.textContent = cleanedNotes;
    updateNotesBox.classList.remove('hidden');
  } else {
    updateNotesBox.classList.add('hidden');
  }

  updateProgressWrap.classList.add('hidden');
  updateProgressFill.style.width = '0%';
  updateProgressPct.textContent = '0%';
  updateConfirmBtn.disabled = false;
  updateLaterBtn.disabled = false;
  updateConfirmLabel.textContent = t.updateInstallNow;

  updateModal.classList.remove('hidden');
}

updateLaterBtn.addEventListener('click', () => {
  updateModal.classList.add('hidden');
  resetIdleTimer();
});

updateConfirmBtn.addEventListener('click', () => {
  const t = translations[currentLang];
  updateConfirmBtn.disabled = true;
  updateProgressWrap.classList.remove('hidden');
  updateProgressText.textContent = t.updateStartingDownload;
  ipcRenderer.send('download-update');
});

updateBtn.addEventListener('click', () => {
  if (pendingUpdateInfo) {
    openUpdateModal(pendingUpdateInfo);
    return;
  }
  ipcRenderer.send('check-for-update');
});

ipcRenderer.on('update-status', (_event, status, info) => {
  const t = translations[currentLang];

  switch (status) {
    case 'checking':
      updateBtn.disabled = true;
      updateBtn.textContent = t.loading;
      break;

    case 'available':
      updateBtn.disabled = false;
      updateBtn.textContent = `${t.updateAvailableShort} (v${info.version})`;
      openUpdateModal(info);
      break;

    case 'not-available':
      updateBtn.disabled = false;
      updateBtn.textContent = t.noUpdate;
      if (info && info.isManual) {
        showToast(`${t.toastAlreadyUpToDate} (v${info.currentVersion})`, 'success', 2800);
      }
      setTimeout(() => {
        if (!pendingUpdateInfo) updateBtn.textContent = t.updateCheck;
      }, 3000);
      break;

    case 'downloading': {
      const pct = info && typeof info.percent === 'number' ? Math.round(info.percent) : 0;
      const dl = info && info.downloadedMB ? info.downloadedMB : '0.0';
      const tot = info && info.totalMB ? info.totalMB : '?';
      updateProgressWrap.classList.remove('hidden');
      updateProgressFill.style.width = `${pct}%`;
      updateProgressPct.textContent = `${pct}%`;
      updateProgressText.textContent = `${t.updateDownloading}${dl} / ${tot} MB`;
      updateConfirmLabel.textContent = `${pct}%`;
      break;
    }

    case 'downloaded':
      updateProgressFill.style.width = '100%';
      updateProgressPct.textContent = '100%';
      updateProgressText.textContent = t.updateDownloaded;
      updateConfirmLabel.textContent = t.updateInstalling;
      updateLaterBtn.disabled = true;
      break;

    case 'installing':
      updateProgressText.textContent = t.updateLaunchingInstaller;
      updateConfirmLabel.textContent = t.updateInstalling;
      updateLaterBtn.disabled = true;
      break;

    case 'download-error':
      updateConfirmBtn.disabled = false;
      updateLaterBtn.disabled = false;
      updateConfirmLabel.textContent = t.updateRetry;
      updateProgressText.textContent = t.updateDownloadFailed;
      showToast(t.updateDownloadFailed, 'error', 4500, t.openGitHub, () => {
        ipcRenderer.send('open-release-page');
      });
      break;

    case 'error':
      updateBtn.disabled = false;
      updateBtn.textContent = t.updateCheck;
      if (info && info.isManual) {
        showToast(t.toastUpdateCheckFailed, 'warn', 3500);
      }
      break;
  }
});

// Hotplug USB devices
navigator.mediaDevices.addEventListener('devicechange', async () => {
  await getDevices();
  if (!isPlaying && videoSelect.value) {
    startStream();
  }
});

// Atomic flush of all settings & sources right when closing the window!
window.addEventListener('beforeunload', () => {
  persistSelectedSources(true);
  persistSettings(
    {
      language: currentLang,
      resolutionPreset: resolutionPresetSelect.value,
      renderMode: renderModeSelect.value,
      volume: parseInt(volumeSlider.value, 10),
      muted: isMuted,
      audioDelay: parseInt(delaySlider.value, 10),
      aspectMode: aspectModeSelect.value,
      fullRange: fullRangeToggle.checked,
      sharpness: parseInt(sharpnessSlider.value, 10),
      contrast: parseInt(contrastSlider.value, 10),
      saturation: parseInt(saturationSlider.value, 10),
      brightness: parseInt(brightnessSlider.value, 10),
      pinHud: isPinnedHud,
      alwaysOnTop: isAlwaysOnTop,
      openTab: activeTab || 'closed'
    },
    true
  );
});

// Keyboard Shortcuts
function handleKeyDown(e) {
  if (e.target.tagName === 'SELECT') return;
  if (e.target.tagName === 'INPUT' && e.target.type !== 'range' && e.target.type !== 'checkbox') return;

  switch (e.key.toLowerCase()) {
    case 'f':
      ipcRenderer.send('toggle-fullscreen');
      break;
    case 'escape':
      if (!updateModal.classList.contains('hidden') && !updateLaterBtn.disabled) {
        updateModal.classList.add('hidden');
      } else if (activeTab) {
        setActiveTab(null);
      } else {
        ipcRenderer.send('exit-fullscreen');
      }
      break;
    case 'm':
      toggleMute(null, true);
      break;
    case 's':
      takeScreenshot();
      break;
    case 't':
      togglePinnedHud();
      break;
    case 'p':
      toggleAlwaysOnTop();
      break;
    case 'r':
      startStream();
      break;
    case 'h':
      if (uiOverlay.classList.contains('visible')) {
        hideUI();
      } else {
        resetIdleTimer();
      }
      break;
    case '+':
    case '=':
      adjustVolume(5);
      break;
    case '-':
    case '_':
      adjustVolume(-5);
      break;
  }
}

document.addEventListener('mousemove', resetIdleTimer);
document.addEventListener('mousedown', resetIdleTimer);
document.addEventListener('keydown', (e) => {
  if (e.key.toLowerCase() !== 'h' && e.key.toLowerCase() !== 's') {
    resetIdleTimer();
  }
  handleKeyDown(e);
});

// Boot
init();
