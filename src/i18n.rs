use crate::config::{AspectMode, Language, RenderMode, ResolutionPreset};

pub struct Texts {
    pub standby_title: &'static str,
    pub standby_subtitle: &'static str,
    pub close_panel: &'static str,

    // Dock & Tabs
    pub tab_stream: &'static str,
    pub tab_audio: &'static str,
    pub tab_image: &'static str,
    pub tab_system: &'static str,
    pub start: &'static str,
    pub live: &'static str,
    pub reconnect_tip: &'static str,
    pub screenshot_tip: &'static str,
    pub pin_hud_tip: &'static str,
    pub always_on_top_tip: &'static str,
    pub fullscreen_tip: &'static str,

    // Stream & Latency
    pub video_source: &'static str,
    pub select_video: &'static str,
    pub refresh_devices: &'static str,
    pub capture_format: &'static str,
    pub card_native_modes: &'static str,
    pub render_engine: &'static str,
    pub latency_tip: &'static str,

    // Audio
    pub audio_source: &'static str,
    pub no_audio: &'static str,
    pub audio_output: &'static str,
    pub default_output: &'static str,
    pub volume: &'static str,
    pub mute: &'static str,
    #[allow(dead_code)]
    pub audio_exclusive: &'static str,
    pub audio_level: &'static str,
    pub audio_delay: &'static str,
    pub delay_direct: &'static str,

    // Image
    pub aspect_ratio: &'static str,
    pub full_range_label: &'static str,
    pub sharpness: &'static str,
    pub contrast: &'static str,
    pub saturation: &'static str,
    pub brightness: &'static str,
    pub reset_image: &'static str,

    // System & Shortcuts
    pub language: &'static str,
    pub captures_folder: &'static str,
    pub open_folder: &'static str,
    pub shortcuts: &'static str,
    pub sc_fullscreen: &'static str,
    pub sc_mute: &'static str,
    pub sc_shot: &'static str,
    pub sc_stats: &'static str,
    pub sc_pin: &'static str,
    pub sc_reset: &'static str,
    pub sc_vol: &'static str,
    pub sc_hide: &'static str,

    // Toasts & Errors
    pub err_no_video: &'static str,
    pub err_stream_prefix: &'static str,
    pub signal_lost: &'static str,
    pub toast_muted: &'static str,
    pub toast_screenshot_saved: &'static str,
    pub toast_screenshot_error: &'static str,
    pub toast_pinned_on: &'static str,
    pub toast_pinned_off: &'static str,
    pub toast_hud_pinned: &'static str,
    pub toast_hud_auto: &'static str,
    pub toast_reconnecting: &'static str,
    pub toast_hotplug_reconnected: &'static str,
    pub toast_devices_refreshed: &'static str,

    // Updater (background silent self-update)
    pub update_check: &'static str,
    pub update_checking: &'static str,
    pub update_downloading: &'static str,
    pub update_restart_btn: &'static str,
    pub toast_update_ready: &'static str,
    pub toast_up_to_date: &'static str,
    pub toast_update_check_failed: &'static str,
    pub no_update: &'static str,
}

pub const FR: Texts = Texts {
    standby_title: "Prêt pour la capture",
    standby_subtitle: "Branchez votre console ou sélectionnez une carte d'acquisition HDMI.",
    close_panel: "Fermer",

    tab_stream: "Flux",
    tab_audio: "Audio",
    tab_image: "Image",
    tab_system: "Système",
    start: "Démarrer",
    live: "En direct",
    reconnect_tip: "Reconnecter le flux (R)",
    screenshot_tip: "Capture d'écran PNG (S)",
    pin_hud_tip: "Épingler la télémétrie (T)",
    always_on_top_tip: "Toujours au premier plan (P)",
    fullscreen_tip: "Plein écran (F)",

    video_source: "Source vidéo HDMI",
    select_video: "Sélectionner une carte de capture...",
    refresh_devices: "Actualiser",
    capture_format: "Format et fréquence",
    card_native_modes: "Modes natifs détectés",
    render_engine: "Synchronisation GPU",
    latency_tip: "Si le HUD indique 30 FPS en 1080p sur une carte USB 2.0, passez en 720p 60 FPS ou utilisez un port USB 3.0.",

    audio_source: "Entrée audio",
    no_audio: "Sans audio",
    audio_output: "Sortie audio PC",
    default_output: "Sortie système par défaut",
    volume: "Volume",
    mute: "Couper le son (M)",
    audio_exclusive: "Mode WASAPI exclusif (~5 ms)",
    audio_level: "Niveau",
    audio_delay: "Décalage audio (sync)",
    delay_direct: "0 ms",

    aspect_ratio: "Format d'écran",
    full_range_label: "Plage RGB complète (16–235 → 0–255)",
    sharpness: "Netteté GPU (CAS)",
    contrast: "Contraste",
    saturation: "Saturation",
    brightness: "Luminosité",
    reset_image: "Réinitialiser",

    language: "Langue",
    captures_folder: "Captures",
    open_folder: "Ouvrir",
    shortcuts: "Raccourcis clavier",
    sc_fullscreen: "Plein écran",
    sc_mute: "Muet",
    sc_shot: "Capture PNG",
    sc_stats: "HUD FPS/ms",
    sc_pin: "1er plan",
    sc_reset: "Reconnecter",
    sc_vol: "Volume",
    sc_hide: "Masquer OSD",

    err_no_video: "Veuillez sélectionner une source vidéo HDMI.",
    err_stream_prefix: "Erreur du flux : ",
    signal_lost: "Signal vidéo interrompu. Vérifiez la connexion HDMI ou USB.",
    toast_muted: "Son coupé",
    toast_screenshot_saved: "Capture enregistrée et copiée",
    toast_screenshot_error: "Échec de la capture d'écran.",
    toast_pinned_on: "Fenêtre épinglée au premier plan",
    toast_pinned_off: "Fenêtre détachée du premier plan",
    toast_hud_pinned: "HUD télémétrie épinglé",
    toast_hud_auto: "HUD en masquage automatique",
    toast_reconnecting: "Reconnexion du flux vidéo...",
    toast_hotplug_reconnected: "Carte détectée — reconnexion automatique",
    toast_devices_refreshed: "Périphériques actualisés",

    update_check: "Mises à jour",
    update_checking: "Vérification...",
    update_downloading: "Mise à jour",
    update_restart_btn: "Redémarrer",
    toast_update_ready: "Mise à jour prête",
    toast_up_to_date: "CamLink Player est à jour",
    toast_update_check_failed: "Impossible de vérifier les mises à jour.",
    no_update: "À jour",
};

pub const EN: Texts = Texts {
    standby_title: "Ready for capture",
    standby_subtitle: "Connect your console or select an HDMI capture card.",
    close_panel: "Close",

    tab_stream: "Stream",
    tab_audio: "Audio",
    tab_image: "Picture",
    tab_system: "System",
    start: "Start",
    live: "Live",
    reconnect_tip: "Reconnect stream (R)",
    screenshot_tip: "PNG Screenshot (S)",
    pin_hud_tip: "Pin telemetry HUD (T)",
    always_on_top_tip: "Always on top (P)",
    fullscreen_tip: "Fullscreen (F)",

    video_source: "HDMI video source",
    select_video: "Select a capture card...",
    refresh_devices: "Refresh",
    capture_format: "Format & refresh rate",
    card_native_modes: "Detected card modes",
    render_engine: "GPU presentation",
    latency_tip: "If the HUD shows 30 FPS at 1080p on a USB 2.0 card, switch to 720p 60 FPS or use a USB 3.0 port.",

    audio_source: "Audio input",
    no_audio: "No audio",
    audio_output: "PC audio output",
    default_output: "System default output",
    volume: "Volume",
    mute: "Mute audio (M)",
    audio_exclusive: "WASAPI exclusive mode (~5 ms)",
    audio_level: "Level",
    audio_delay: "Audio sync offset",
    delay_direct: "0 ms",

    aspect_ratio: "Aspect ratio",
    full_range_label: "Full RGB range (16–235 → 0–255)",
    sharpness: "GPU sharpness (CAS)",
    contrast: "Contrast",
    saturation: "Saturation",
    brightness: "Brightness",
    reset_image: "Reset",

    language: "Language",
    captures_folder: "Captures",
    open_folder: "Open",
    shortcuts: "Keyboard shortcuts",
    sc_fullscreen: "Fullscreen",
    sc_mute: "Mute",
    sc_shot: "PNG Capture",
    sc_stats: "FPS/ms HUD",
    sc_pin: "Pin top",
    sc_reset: "Reconnect",
    sc_vol: "Volume",
    sc_hide: "Hide OSD",

    err_no_video: "Please select an HDMI video source.",
    err_stream_prefix: "Stream error: ",
    signal_lost: "Video signal lost. Check your HDMI or USB connection.",
    toast_muted: "Audio muted",
    toast_screenshot_saved: "Screenshot saved & copied",
    toast_screenshot_error: "Screenshot failed.",
    toast_pinned_on: "Window pinned on top",
    toast_pinned_off: "Window unpinned",
    toast_hud_pinned: "Telemetry HUD pinned",
    toast_hud_auto: "Telemetry HUD auto-hide",
    toast_reconnecting: "Reconnecting capture stream...",
    toast_hotplug_reconnected: "Capture card detected — reconnecting",
    toast_devices_refreshed: "Device list refreshed",

    update_check: "Updates",
    update_checking: "Checking...",
    update_downloading: "Updating",
    update_restart_btn: "Restart",
    toast_update_ready: "Update ready",
    toast_up_to_date: "CamLink Player is up to date",
    toast_update_check_failed: "Could not check for updates.",
    no_update: "Up to date",
};

pub fn texts(lang: Language) -> &'static Texts {
    match lang {
        Language::Fr => &FR,
        Language::En => &EN,
    }
}

pub fn preset_label(lang: Language, preset: ResolutionPreset) -> &'static str {
    match (lang, preset) {
        (Language::Fr, ResolutionPreset::P1080F60) => "1080p · 60 FPS (Standard)",
        (Language::Fr, ResolutionPreset::P720F60) => "720p · 60 FPS (USB 2.0 / Basse latence)",
        (Language::Fr, ResolutionPreset::P1080F120) => "1080p · 120 FPS (Haute fréquence)",
        (Language::Fr, ResolutionPreset::P1440F60) => "1440p · 60 FPS (QHD)",
        (Language::Fr, ResolutionPreset::P4kF60) => "4K · 60 FPS (UHD)",
        (Language::Fr, ResolutionPreset::Auto) => "Auto (Natif carte)",
        (Language::En, ResolutionPreset::P1080F60) => "1080p · 60 FPS (Standard)",
        (Language::En, ResolutionPreset::P720F60) => "720p · 60 FPS (USB 2.0 / Low latency)",
        (Language::En, ResolutionPreset::P1080F120) => "1080p · 120 FPS (High refresh)",
        (Language::En, ResolutionPreset::P1440F60) => "1440p · 60 FPS (QHD)",
        (Language::En, ResolutionPreset::P4kF60) => "4K · 60 FPS (UHD)",
        (Language::En, ResolutionPreset::Auto) => "Auto (Card native)",
    }
}

pub fn render_mode_label(lang: Language, mode: RenderMode) -> &'static str {
    match (lang, mode) {
        (Language::Fr, RenderMode::GpuDirect) => "GPU Direct — Latence minimale (sans VSync)",
        (Language::Fr, RenderMode::VsyncSmooth) => "VSync Fluide — Sans tearing",
        (Language::En, RenderMode::GpuDirect) => "GPU Direct — Lowest latency (no VSync)",
        (Language::En, RenderMode::VsyncSmooth) => "Smooth VSync — Tear-free",
    }
}

pub fn render_mode_short(mode: RenderMode) -> &'static str {
    match mode {
        RenderMode::GpuDirect => "GPU Direct",
        RenderMode::VsyncSmooth => "VSync",
    }
}

pub fn aspect_label(lang: Language, mode: AspectMode) -> &'static str {
    match (lang, mode) {
        (Language::Fr, AspectMode::Contain) => "16:9 intégral (bandes noires)",
        (Language::Fr, AspectMode::Cover) => "Remplir (zoom sans déformer)",
        (Language::Fr, AspectMode::Fill) => "Étirer (plein cadre)",
        (Language::En, AspectMode::Contain) => "16:9 Fit (letterbox)",
        (Language::En, AspectMode::Cover) => "Fill (zoom, no stretch)",
        (Language::En, AspectMode::Fill) => "Stretch to window",
    }
}
