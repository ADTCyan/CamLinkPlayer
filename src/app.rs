use crate::audio::{AudioDevice, AudioPipeline};
use crate::capture::{VideoCapture, VideoDevice};
use crate::config::{
    AppSettings, AspectMode, ImageSettings, Language, RenderMode, ResolutionPreset,
};
use crate::i18n::{self, aspect_label, preset_label, render_mode_label, render_mode_short};
use crate::renderer::{VideoGpuResources, VideoPaintCallback};
use crate::system;
use crate::updater::{UpdateEvent, Updater, CURRENT_VERSION};
use eframe::egui::{self, Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Vec2};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

// Sober dark neutral palette
const BG_SURFACE: Color32 = Color32::from_rgba_premultiplied(16, 17, 20, 236);
const BG_ELEVATED: Color32 = Color32::from_rgb(25, 27, 32);
const BG_HOVER: Color32 = Color32::from_rgb(35, 38, 45);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(42, 45, 52);
const TEXT_PRIMARY: Color32 = Color32::from_rgb(236, 238, 242);
const TEXT_MUTED: Color32 = Color32::from_rgb(138, 144, 155);
const ACCENT: Color32 = Color32::from_rgb(76, 139, 245);
const LIVE_GREEN: Color32 = Color32::from_rgb(52, 199, 89);
const WARN_AMBER: Color32 = Color32::from_rgb(230, 162, 60);
const ERR_RED: Color32 = Color32::from_rgb(229, 83, 75);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DrawerTab {
    Stream,
    Audio,
    Image,
    System,
}

#[derive(Debug, Clone, Copy)]
enum ToastKind {
    Info,
    Success,
    Warn,
    Error,
}

#[derive(Debug, Clone)]
enum ToastAction {
    OpenCaptures,
    ApplyUpdateNow,
}

struct Toast {
    message: String,
    kind: ToastKind,
    expires_at: Instant,
    action_label: Option<String>,
    action: Option<ToastAction>,
}

enum UpdateUiState {
    Idle,
    Checking,
    UpToDateUntil(Instant),
    Downloading {
        version: String,
        percent: f32,
    },
    Ready {
        version: String,
        staged_path: PathBuf,
    },
}

pub struct CamLinkApp {
    settings: AppSettings,
    capture: VideoCapture,
    audio: AudioPipeline,
    updater: Updater,

    video_devices: Vec<VideoDevice>,
    audio_inputs: Vec<AudioDevice>,
    audio_outputs: Vec<AudioDevice>,

    is_playing: bool,
    is_fullscreen: bool,
    standby_message: Option<String>,
    active_tab: Option<DrawerTab>,

    osd_visible: bool,
    last_activity: Instant,
    last_pointer_pos: Option<egui::Pos2>,
    pointer_over_ui: bool,

    toasts: Vec<Toast>,
    update_state: UpdateUiState,
    startup_update_checked: bool,
    dark_titlebar_applied: bool,
    last_hotplug_check: Instant,
    started_at: Instant,
}

impl CamLinkApp {
    pub fn new(cc: &eframe::CreationContext<'_>, settings: AppSettings) -> Self {
        configure_theme(&cc.egui_ctx);

        if let Some(wgpu_render_state) = cc.wgpu_render_state.as_ref() {
            let resources = VideoGpuResources::new(wgpu_render_state);
            wgpu_render_state
                .renderer
                .write()
                .callback_resources
                .insert(resources);
        }

        let mut app = Self {
            settings,
            capture: VideoCapture::new(),
            audio: AudioPipeline::new(),
            updater: Updater::new(),

            video_devices: Vec::new(),
            audio_inputs: Vec::new(),
            audio_outputs: Vec::new(),

            is_playing: false,
            is_fullscreen: false,
            standby_message: None,
            active_tab: None,

            osd_visible: true,
            last_activity: Instant::now(),
            last_pointer_pos: None,
            pointer_over_ui: false,

            toasts: Vec::new(),
            update_state: UpdateUiState::Idle,
            startup_update_checked: false,
            dark_titlebar_applied: false,
            last_hotplug_check: Instant::now(),
            started_at: Instant::now(),
        };

        // Sync initial audio parameters
        app.audio.set_volume(app.settings.volume);
        app.audio.set_muted(app.settings.muted);
        app.audio.set_delay_ms(app.settings.audio_delay);

        // Apply always-on-top if persisted
        if app.settings.always_on_top {
            cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                egui::WindowLevel::AlwaysOnTop,
            ));
        }

        // Enumerate devices & auto-start if capture card detected
        app.refresh_devices(false);
        if !app.settings.video_device_id.is_empty() {
            app.start_stream(&cc.egui_ctx);
        } else {
            app.active_tab = Some(DrawerTab::Stream);
        }

        app
    }

    fn refresh_devices(&mut self, notify: bool) {
        self.video_devices = VideoCapture::enumerate_devices();
        self.audio_inputs = AudioPipeline::enumerate_inputs();
        self.audio_outputs = AudioPipeline::enumerate_outputs();

        // Restore or auto-pick video device
        let matched_video = self
            .video_devices
            .iter()
            .find(|d| d.id == self.settings.video_device_id)
            .or_else(|| {
                if self.settings.video_device_label.is_empty() {
                    None
                } else {
                    let target = self.settings.video_device_label.to_lowercase();
                    self.video_devices
                        .iter()
                        .find(|d| d.label.to_lowercase() == target)
                }
            })
            .or_else(|| VideoCapture::auto_pick_capture_device(&self.video_devices));

        if let Some(dev) = matched_video {
            self.settings.video_device_id = dev.id.clone();
            self.settings.video_device_label = dev.label.clone();
        } else if !self
            .video_devices
            .iter()
            .any(|d| d.id == self.settings.video_device_id)
        {
            self.settings.video_device_id.clear();
        }

        // Restore or auto-pick audio input
        if !self.settings.audio_explicit_none {
            let matched_audio = self
                .audio_inputs
                .iter()
                .find(|d| d.id == self.settings.audio_device_id)
                .or_else(|| {
                    if self.settings.audio_device_label.is_empty() {
                        None
                    } else {
                        let target = self.settings.audio_device_label.to_lowercase();
                        self.audio_inputs
                            .iter()
                            .find(|d| d.label.to_lowercase() == target)
                    }
                })
                .or_else(|| AudioPipeline::auto_pick_capture_audio(&self.audio_inputs));

            if let Some(dev) = matched_audio {
                self.settings.audio_device_id = dev.id.clone();
                self.settings.audio_device_label = dev.label.clone();
            } else {
                self.settings.audio_device_id = "none".to_string();
            }
        } else {
            self.settings.audio_device_id = "none".to_string();
        }

        // Restore audio output
        if self.settings.audio_output_id != "default" {
            let matched_out = self
                .audio_outputs
                .iter()
                .find(|d| d.id == self.settings.audio_output_id)
                .or_else(|| {
                    if self.settings.audio_output_label.is_empty() {
                        None
                    } else {
                        let target = self.settings.audio_output_label.to_lowercase();
                        self.audio_outputs
                            .iter()
                            .find(|d| d.label.to_lowercase() == target)
                    }
                });
            if let Some(dev) = matched_out {
                self.settings.audio_output_id = dev.id.clone();
                self.settings.audio_output_label = dev.label.clone();
            } else {
                self.settings.audio_output_id = "default".to_string();
                self.settings.audio_output_label.clear();
            }
        }

        if notify {
            let msg = i18n::texts(self.settings.language).toast_devices_refreshed;
            self.push_toast(msg, ToastKind::Info, 1800, None, None);
        }
    }

    fn start_stream(&mut self, ctx: &egui::Context) {
        let t = i18n::texts(self.settings.language);
        if self.settings.video_device_id.is_empty() {
            self.push_toast(t.err_no_video, ToastKind::Warn, 2600, None, None);
            self.active_tab = Some(DrawerTab::Stream);
            return;
        }

        self.settings.save();
        self.standby_message = None;
        let target_dims = self
            .settings
            .custom_mode
            .or_else(|| self.settings.resolution_preset.target_dims());
        self.capture
            .start(self.settings.video_device_id.clone(), target_dims, ctx.clone());

        if !self.settings.audio_explicit_none
            && !self.settings.audio_device_id.is_empty()
            && self.settings.audio_device_id != "none"
        {
            self.audio.start(
                self.settings.audio_device_id.clone(),
                self.settings.audio_output_id.clone(),
                self.settings.audio_exclusive,
            );
        } else {
            self.audio.stop();
        }

        self.is_playing = true;
        self.last_activity = Instant::now();
    }

    fn stop_stream(&mut self) {
        self.capture.stop();
        self.audio.stop();
        self.is_playing = false;
        self.osd_visible = true;
    }

    fn push_toast(
        &mut self,
        message: impl Into<String>,
        kind: ToastKind,
        duration_ms: u64,
        action_label: Option<String>,
        action: Option<ToastAction>,
    ) {
        self.toasts.push(Toast {
            message: message.into(),
            kind,
            expires_at: Instant::now() + Duration::from_millis(duration_ms),
            action_label,
            action,
        });
    }

    fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        self.is_fullscreen = !self.is_fullscreen;
        #[cfg(windows)]
        {
            if !system::set_windows_borderless_fullscreen(
                self.is_fullscreen,
                self.settings.always_on_top,
            ) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.is_fullscreen));
            }
        }
        #[cfg(not(windows))]
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.is_fullscreen));
        }
        ctx.request_repaint();
    }

    fn toggle_always_on_top(&mut self, ctx: &egui::Context) {
        self.settings.always_on_top = !self.settings.always_on_top;
        self.settings.save();
        let level = if self.settings.always_on_top {
            egui::WindowLevel::AlwaysOnTop
        } else {
            egui::WindowLevel::Normal
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
        let t = i18n::texts(self.settings.language);
        let msg = if self.settings.always_on_top {
            t.toast_pinned_on
        } else {
            t.toast_pinned_off
        };
        self.push_toast(msg, ToastKind::Info, 1600, None, None);
    }

    fn toggle_mute(&mut self, notify: bool) {
        self.settings.muted = !self.settings.muted;
        self.audio.set_muted(self.settings.muted);
        self.settings.save();
        if notify {
            let t = i18n::texts(self.settings.language);
            let msg = if self.settings.muted {
                t.toast_muted.to_string()
            } else {
                format!("{}: {}%", t.volume, self.settings.volume)
            };
            self.push_toast(msg, ToastKind::Info, 1400, None, None);
        }
    }

    fn adjust_volume(&mut self, delta: i32) {
        self.settings.volume = (self.settings.volume + delta).clamp(0, 100);
        if self.settings.volume > 0 && self.settings.muted {
            self.settings.muted = false;
            self.audio.set_muted(false);
        }
        self.audio.set_volume(self.settings.volume);
        self.settings.save();
        let t = i18n::texts(self.settings.language);
        self.push_toast(
            format!("{}: {}%", t.volume, self.settings.volume),
            ToastKind::Info,
            1200,
            None,
            None,
        );
    }

    fn take_screenshot(&mut self) {
        if !self.is_playing {
            return;
        }
        let t = i18n::texts(self.settings.language);
        if let Some(frame) = self.capture.snapshot_frame() {
            match system::save_screenshot_frame(
                frame.width,
                frame.height,
                frame.format,
                &frame.data,
                self.settings.image,
            ) {
                Ok((filename, _)) => {
                    self.push_toast(
                        format!("{} ({})", t.toast_screenshot_saved, filename),
                        ToastKind::Success,
                        3600,
                        Some(t.open_folder.to_string()),
                        Some(ToastAction::OpenCaptures),
                    );
                }
                Err(_) => {
                    self.push_toast(t.toast_screenshot_error, ToastKind::Error, 3000, None, None);
                }
            }
        }
    }

    fn toggle_pin_hud(&mut self) {
        self.settings.pin_hud = !self.settings.pin_hud;
        self.settings.save();
        let t = i18n::texts(self.settings.language);
        let msg = if self.settings.pin_hud {
            t.toast_hud_pinned
        } else {
            t.toast_hud_auto
        };
        self.push_toast(msg, ToastKind::Info, 1600, None, None);
    }

    fn poll_hotplug(&mut self, ctx: &egui::Context) {
        if self.is_playing || self.last_hotplug_check.elapsed() < Duration::from_millis(2500) {
            return;
        }
        self.last_hotplug_check = Instant::now();
        let prev_ids: Vec<String> = self.video_devices.iter().map(|d| d.id.clone()).collect();
        let current = VideoCapture::enumerate_devices();
        let new_ids: Vec<String> = current.iter().map(|d| d.id.clone()).collect();
        if new_ids != prev_ids {
            self.refresh_devices(false);
            if !self.settings.video_device_id.is_empty() {
                let msg = i18n::texts(self.settings.language).toast_hotplug_reconnected;
                self.push_toast(msg, ToastKind::Info, 2200, None, None);
                self.start_stream(ctx);
            }
        }
    }

    fn poll_capture_events(&mut self) {
        if !self.is_playing {
            return;
        }
        let (err, disc) = {
            let mut s = self.capture.shared.lock().unwrap();
            let err = s.error.take();
            let disc = s.disconnected;
            s.disconnected = false;
            (err, disc)
        };

        let t = i18n::texts(self.settings.language);
        if let Some(e) = err {
            self.stop_stream();
            let full = format!("{}{}", t.err_stream_prefix, e);
            self.standby_message = Some(full.clone());
            self.push_toast(full, ToastKind::Error, 4500, None, None);
        } else if disc {
            self.stop_stream();
            self.standby_message = Some(t.signal_lost.to_string());
            self.push_toast(t.signal_lost, ToastKind::Warn, 4000, None, None);
        }
    }

    fn poll_updater(&mut self, ctx: &egui::Context) {
        if !self.startup_update_checked && self.started_at.elapsed() >= Duration::from_secs(3) {
            self.startup_update_checked = true;
            self.updater
                .check_and_download_in_background(false, ctx.clone());
        }

        if let UpdateUiState::UpToDateUntil(until) = self.update_state {
            if Instant::now() >= until {
                self.update_state = UpdateUiState::Idle;
            }
        }

        let t = i18n::texts(self.settings.language);
        for ev in self.updater.drain_events() {
            match ev {
                UpdateEvent::Checking => {
                    self.update_state = UpdateUiState::Checking;
                }
                UpdateEvent::Downloading { version, percent } => {
                    self.update_state = UpdateUiState::Downloading { version, percent };
                }
                UpdateEvent::Ready {
                    version,
                    staged_path,
                } => {
                    self.update_state = UpdateUiState::Ready {
                        version: version.clone(),
                        staged_path,
                    };
                    self.push_toast(
                        format!("{} (v{version})", t.toast_update_ready),
                        ToastKind::Success,
                        6000,
                        Some(t.update_restart_btn.to_string()),
                        Some(ToastAction::ApplyUpdateNow),
                    );
                }
                UpdateEvent::NotAvailable { manual } => {
                    self.update_state =
                        UpdateUiState::UpToDateUntil(Instant::now() + Duration::from_secs(3));
                    if manual {
                        self.push_toast(
                            format!("{} (v{CURRENT_VERSION})", t.toast_up_to_date),
                            ToastKind::Success,
                            2800,
                            None,
                            None,
                        );
                    }
                }
                UpdateEvent::Error { manual } => {
                    self.update_state = UpdateUiState::Idle;
                    if manual {
                        self.push_toast(
                            t.toast_update_check_failed,
                            ToastKind::Warn,
                            3500,
                            None,
                            None,
                        );
                    }
                }
            }
        }
    }

    fn apply_staged_update_and_restart(&mut self) {
        if let UpdateUiState::Ready { staged_path, .. } = &self.update_state {
            let path = staged_path.clone();
            self.stop_stream();
            self.settings.save();
            system::prevent_display_sleep(false);
            system::apply_in_place_update(&path, true);
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }

        let mut wake_osd = false;
        let events = ctx.input(|i| i.events.clone());
        for ev in events {
            if let egui::Event::Key {
                key,
                pressed: true,
                repeat: false,
                ..
            } = ev
            {
                match key {
                    egui::Key::F => {
                        self.toggle_fullscreen(ctx);
                        wake_osd = true;
                    }
                    egui::Key::Escape => {
                        if self.active_tab.is_some() {
                            self.active_tab = None;
                        } else if self.is_fullscreen {
                            self.toggle_fullscreen(ctx);
                        }
                    }
                    egui::Key::M => {
                        self.toggle_mute(true);
                        wake_osd = true;
                    }
                    egui::Key::S => {
                        self.take_screenshot();
                    }
                    egui::Key::T => {
                        self.toggle_pin_hud();
                        wake_osd = true;
                    }
                    egui::Key::P => {
                        self.toggle_always_on_top(ctx);
                        wake_osd = true;
                    }
                    egui::Key::R => {
                        let msg = i18n::texts(self.settings.language).toast_reconnecting;
                        self.push_toast(msg, ToastKind::Info, 1400, None, None);
                        self.start_stream(ctx);
                        wake_osd = true;
                    }
                    egui::Key::H => {
                        if self.is_playing {
                            self.osd_visible = !self.osd_visible;
                            if self.osd_visible {
                                self.last_activity = Instant::now();
                            }
                        }
                    }
                    egui::Key::Plus | egui::Key::Equals => {
                        self.adjust_volume(5);
                        wake_osd = true;
                    }
                    egui::Key::Minus => {
                        self.adjust_volume(-5);
                        wake_osd = true;
                    }
                    _ => {}
                }
            }
        }

        if wake_osd {
            self.osd_visible = true;
            self.last_activity = Instant::now();
        }
    }

    fn update_idle_state(&mut self, ctx: &egui::Context) {
        let pointer_pos = ctx.input(|i| i.pointer.hover_pos());
        let clicked = ctx.input(|i| i.pointer.any_pressed());

        let moved = match (pointer_pos, self.last_pointer_pos) {
            (Some(a), Some(b)) => a.distance(b) > 2.0,
            (Some(_), None) => true,
            _ => false,
        };
        if moved || clicked {
            self.last_pointer_pos = pointer_pos;
            self.last_activity = Instant::now();
            self.osd_visible = true;
        }

        if !self.is_playing || self.pointer_over_ui {
            self.osd_visible = true;
            ctx.set_cursor_icon(egui::CursorIcon::Default);
            return;
        }

        let timeout = if self.active_tab.is_some() {
            Duration::from_millis(4500)
        } else {
            Duration::from_millis(2200)
        };

        if self.last_activity.elapsed() >= timeout {
            self.osd_visible = false;
            ctx.set_cursor_icon(egui::CursorIcon::None);
        } else {
            ctx.set_cursor_icon(egui::CursorIcon::Default);
            // Schedule wakeup so OSD hides cleanly even when idle
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn draw_video_surface(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(Color32::BLACK))
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                let resp = ui.allocate_rect(rect, egui::Sense::click());
                if resp.double_clicked() && !self.pointer_over_ui {
                    self.toggle_fullscreen(ctx);
                }

                if self.is_playing {
                    let cb = eframe::egui_wgpu::Callback::new_paint_callback(
                        rect,
                        VideoPaintCallback {
                            shared_frame: Arc::clone(&self.capture.shared),
                            image_cfg: self.settings.image,
                            aspect: self.settings.aspect_mode,
                            viewport_w: rect.width(),
                            viewport_h: rect.height(),
                        },
                    );
                    ui.painter().add(cb);
                }
            });
    }

    fn draw_standby(&mut self, ctx: &egui::Context) {
        if self.is_playing {
            return;
        }
        let t = i18n::texts(self.settings.language);
        let subtitle = self
            .standby_message
            .clone()
            .unwrap_or_else(|| t.standby_subtitle.to_string());

        egui::Area::new(egui::Id::new("standby_area"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::new(0.0, -32.0))
            .show(ctx, |ui| {
                Frame::NONE
                    .fill(BG_SURFACE)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(32, 26))
                    .show(ui, |ui| {
                        ui.set_width(360.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new(format!("CamLink Player · v{CURRENT_VERSION}"))
                                    .size(11.0)
                                    .color(TEXT_MUTED)
                                    .strong(),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(t.standby_title)
                                    .size(18.0)
                                    .color(TEXT_PRIMARY)
                                    .strong(),
                            );
                            ui.add_space(6.0);
                            ui.label(RichText::new(&subtitle).size(12.5).color(TEXT_MUTED));
                            ui.add_space(18.0);
                            if primary_button(ui, t.start).clicked() {
                                self.start_stream(ctx);
                            }
                        });
                    });
            });
    }

    fn draw_telemetry_hud(&self, ctx: &egui::Context) {
        if !self.is_playing || (!self.settings.pin_hud && !self.osd_visible) {
            return;
        }

        let tel = self.capture.shared.lock().unwrap().telemetry.clone();
        let res_str = if tel.width > 0 && tel.height > 0 {
            format!("{}×{}", tel.width, tel.height)
        } else {
            "--×--".to_string()
        };
        let fps_str = if tel.fps > 0.0 {
            format!("{:.1} FPS", tel.fps)
        } else {
            "-- FPS".to_string()
        };
        let ms_str = if tel.frame_time_ms > 0.0 {
            format!("{:.1} ms", tel.frame_time_ms)
        } else {
            "-- ms".to_string()
        };
        let audio_str = match self.audio.latency_ms() {
            Some(ms) => format!("Audio {} ms", ms),
            None => "Audio OFF".to_string(),
        };

        egui::Area::new(egui::Id::new("telemetry_hud"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::LEFT_TOP, Vec2::new(14.0, 14.0))
            .interactable(false)
            .show(ctx, |ui| {
                Frame::NONE
                    .fill(BG_SURFACE)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;

                            // Small LIVE indicator dot
                            let (dot_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(7.0), egui::Sense::hover());
                            ui.painter().circle_filled(dot_rect.center(), 3.5, LIVE_GREEN);

                            ui.label(
                                RichText::new("LIVE")
                                    .size(11.0)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            hud_sep(ui);
                            ui.label(RichText::new(res_str).size(11.5).monospace().color(TEXT_PRIMARY));
                            hud_sep(ui);
                            ui.label(RichText::new(fps_str).size(11.5).monospace().color(TEXT_PRIMARY));
                            hud_sep(ui);
                            ui.label(RichText::new(ms_str).size(11.5).monospace().color(TEXT_MUTED));
                            hud_sep(ui);
                            ui.label(
                                RichText::new(render_mode_short(self.settings.render_mode))
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                            );
                            hud_sep(ui);
                            ui.label(RichText::new(audio_str).size(11.0).monospace().color(TEXT_MUTED));
                        });
                    });
            });
    }

    fn draw_toasts(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.toasts.retain(|t| t.expires_at > now);
        if self.toasts.is_empty() {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(200));

        let mut triggered_action: Option<(usize, ToastAction)> = None;

        egui::Area::new(egui::Id::new("toast_stack"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_TOP, Vec2::new(-14.0, 14.0))
            .show(ctx, |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for (idx, toast) in self.toasts.iter().enumerate() {
                        let accent = match toast.kind {
                            ToastKind::Info => ACCENT,
                            ToastKind::Success => LIVE_GREEN,
                            ToastKind::Warn => WARN_AMBER,
                            ToastKind::Error => ERR_RED,
                        };
                        Frame::NONE
                            .fill(BG_SURFACE)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (bar_rect, _) = ui.allocate_exact_size(
                                        Vec2::new(3.0, 14.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(bar_rect, 2.0, accent);
                                    ui.label(
                                        RichText::new(&toast.message)
                                            .size(12.0)
                                            .color(TEXT_PRIMARY),
                                    );
                                    if let (Some(lbl), Some(act)) =
                                        (&toast.action_label, &toast.action)
                                    {
                                        ui.add_space(6.0);
                                        if ghost_button(ui, lbl).clicked() {
                                            triggered_action = Some((idx, act.clone()));
                                        }
                                    }
                                });
                            });
                    }
                });
            });

        if let Some((idx, action)) = triggered_action {
            match action {
                ToastAction::OpenCaptures => {
                    let dir = system::captures_dir();
                    system::open_path_or_url(&dir.to_string_lossy());
                }
                ToastAction::ApplyUpdateNow => {
                    self.apply_staged_update_and_restart();
                }
            }
            if idx < self.toasts.len() {
                self.toasts.remove(idx);
            }
        }
    }

    fn draw_bottom_osd(&mut self, ctx: &egui::Context) {
        self.pointer_over_ui = false;
        if !self.osd_visible && self.is_playing {
            return;
        }

        let area_resp = egui::Area::new(egui::Id::new("bottom_osd"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -14.0))
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;

                    if let Some(tab) = self.active_tab {
                        self.draw_drawer(ui, ctx, tab);
                    }

                    self.draw_quick_dock(ui, ctx);
                });
            });

        if area_resp.response.hovered() || area_resp.response.contains_pointer() {
            self.pointer_over_ui = true;
        }
    }

    fn draw_quick_dock(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let t = i18n::texts(self.settings.language);

        Frame::NONE
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::symmetric(10, 7))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;

                    // Play / Live status button (drawn with crisp vector dot/triangle)
                    let play_label = if self.is_playing { t.live } else { t.start };
                    let play_fill = if self.is_playing {
                        Color32::from_rgb(24, 42, 30)
                    } else {
                        BG_ELEVATED
                    };
                    let play_stroke = if self.is_playing {
                        Stroke::new(1.0_f32, Color32::from_rgb(45, 95, 60))
                    } else {
                        Stroke::new(1.0_f32, BORDER_SUBTLE)
                    };
                    let play_fg = if self.is_playing {
                        LIVE_GREEN
                    } else {
                        TEXT_PRIMARY
                    };
                    let (play_rect, play_resp) =
                        ui.allocate_exact_size(Vec2::new(88.0, 28.0), egui::Sense::click());
                    let bg = if play_resp.hovered() && !self.is_playing {
                        BG_HOVER
                    } else {
                        play_fill
                    };
                    ui.painter().rect(
                        play_rect,
                        CornerRadius::same(6),
                        bg,
                        play_stroke,
                        egui::StrokeKind::Inside,
                    );
                    let icon_center =
                        egui::pos2(play_rect.left() + 14.0, play_rect.center().y);
                    if self.is_playing {
                        ui.painter().circle_filled(icon_center, 3.5, LIVE_GREEN);
                    } else {
                        let pts = vec![
                            egui::pos2(icon_center.x - 3.0, icon_center.y - 4.0),
                            egui::pos2(icon_center.x + 4.0, icon_center.y),
                            egui::pos2(icon_center.x - 3.0, icon_center.y + 4.0),
                        ];
                        ui.painter().add(egui::Shape::convex_polygon(
                            pts,
                            play_fg,
                            Stroke::NONE,
                        ));
                    }
                    ui.painter().text(
                        egui::pos2(play_rect.left() + 25.0, play_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        play_label,
                        egui::FontId::proportional(12.0),
                        play_fg,
                    );
                    if play_resp.clicked() {
                        self.start_stream(ctx);
                    }

                    if vector_icon_btn(ui, VectorIcon::Refresh, false)
                        .on_hover_text(t.reconnect_tip)
                        .clicked()
                    {
                        self.push_toast(t.toast_reconnecting, ToastKind::Info, 1400, None, None);
                        self.start_stream(ctx);
                    }

                    dock_divider(ui);

                    // 4 sober text tabs
                    let tabs = [
                        (DrawerTab::Stream, t.tab_stream),
                        (DrawerTab::Audio, t.tab_audio),
                        (DrawerTab::Image, t.tab_image),
                        (DrawerTab::System, t.tab_system),
                    ];
                    for (tab, label) in tabs {
                        let active = self.active_tab == Some(tab);
                        if tab_button(ui, label, active).clicked() {
                            self.active_tab = if active { None } else { Some(tab) };
                        }
                    }

                    dock_divider(ui);

                    // Quick right-side actions
                    if dock_btn(
                        ui,
                        if self.settings.muted { "Muet" } else { "Son" },
                        self.settings.muted,
                    )
                    .on_hover_text(t.mute)
                    .clicked()
                    {
                        self.toggle_mute(true);
                    }

                    if dock_btn(ui, "PNG", false)
                        .on_hover_text(t.screenshot_tip)
                        .clicked()
                    {
                        self.take_screenshot();
                    }

                    if dock_btn(ui, "HUD", self.settings.pin_hud)
                        .on_hover_text(t.pin_hud_tip)
                        .clicked()
                    {
                        self.toggle_pin_hud();
                    }

                    if dock_btn(ui, "Pin", self.settings.always_on_top)
                        .on_hover_text(t.always_on_top_tip)
                        .clicked()
                    {
                        self.toggle_always_on_top(ctx);
                    }

                    if vector_icon_btn(ui, VectorIcon::Fullscreen, self.is_fullscreen)
                        .on_hover_text(t.fullscreen_tip)
                        .clicked()
                    {
                        self.toggle_fullscreen(ctx);
                    }

                    dock_divider(ui);

                    // Discreet version badge (click to open System tab & check updates)
                    let ver_btn = egui::Button::new(
                        RichText::new(format!("v{CURRENT_VERSION}"))
                            .size(11.0)
                            .monospace()
                            .color(TEXT_MUTED),
                    )
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(6))
                    .min_size(Vec2::new(44.0, 26.0));
                    if ui
                        .add(ver_btn)
                        .on_hover_text(t.update_check)
                        .clicked()
                    {
                        self.active_tab = if self.active_tab == Some(DrawerTab::System) {
                            None
                        } else {
                            Some(DrawerTab::System)
                        };
                    }
                });
            });
    }

    fn draw_drawer(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, tab: DrawerTab) {
        let t = i18n::texts(self.settings.language);
        let tab_title = match tab {
            DrawerTab::Stream => t.tab_stream,
            DrawerTab::Audio => t.tab_audio,
            DrawerTab::Image => t.tab_image,
            DrawerTab::System => t.tab_system,
        };

        Frame::NONE
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(18, 14))
            .show(ui, |ui| {
                ui.set_width(640.0);

                // Minimal header
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tab_title)
                            .size(13.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if vector_icon_btn(ui, VectorIcon::Close, false)
                            .on_hover_text(t.close_panel)
                            .clicked()
                        {
                            self.active_tab = None;
                        }
                    });
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(10.0);

                match tab {
                    DrawerTab::Stream => self.draw_tab_stream(ui, ctx),
                    DrawerTab::Audio => self.draw_tab_audio(ui),
                    DrawerTab::Image => self.draw_tab_image(ui),
                    DrawerTab::System => self.draw_tab_system(ui, ctx),
                }
            });
    }

    fn draw_tab_stream(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let lang = self.settings.language;
        let t = i18n::texts(lang);
        let mut restart_needed = false;

        ui.columns(2, |cols| {
            // Video Source
            cols[0].label(RichText::new(t.video_source).size(11.5).color(TEXT_MUTED));
            cols[0].add_space(4.0);
            cols[0].horizontal(|ui| {
                let current_label = self
                    .video_devices
                    .iter()
                    .find(|d| d.id == self.settings.video_device_id)
                    .map(|d| d.label.as_str())
                    .unwrap_or(t.select_video);

                egui::ComboBox::from_id_salt("video_source_cb")
                    .width(230.0)
                    .selected_text(current_label)
                    .show_ui(ui, |ui| {
                        for dev in &self.video_devices {
                            let selected = self.settings.video_device_id == dev.id;
                            if ui.selectable_label(selected, &dev.label).clicked() {
                                self.settings.video_device_id = dev.id.clone();
                                self.settings.video_device_label = dev.label.clone();
                                self.settings.save();
                                restart_needed = true;
                            }
                        }
                    });

                if vector_icon_btn(ui, VectorIcon::Refresh, false)
                    .on_hover_text(t.refresh_devices)
                    .clicked()
                {
                    self.refresh_devices(true);
                }
            });

            // Resolution & FPS preset + detected native card modes
            cols[1].label(RichText::new(t.capture_format).size(11.5).color(TEXT_MUTED));
            cols[1].add_space(4.0);
            let selected_fmt_text = if let Some((w, h, fps)) = self.settings.custom_mode {
                format!("{w}×{h} · {fps} FPS")
            } else {
                preset_label(lang, self.settings.resolution_preset).to_string()
            };
            let detected_modes = self.capture.shared.lock().unwrap().supported_modes.clone();
            egui::ComboBox::from_id_salt("res_preset_cb")
                .width(290.0)
                .selected_text(selected_fmt_text)
                .show_ui(&mut cols[1], |ui| {
                    for &preset in ResolutionPreset::ALL {
                        let sel = self.settings.custom_mode.is_none()
                            && self.settings.resolution_preset == preset;
                        if ui
                            .selectable_label(sel, preset_label(lang, preset))
                            .clicked()
                        {
                            self.settings.custom_mode = None;
                            self.settings.resolution_preset = preset;
                            self.settings.save();
                            if self.is_playing {
                                restart_needed = true;
                            }
                        }
                    }
                    if !detected_modes.is_empty() {
                        ui.separator();
                        ui.label(
                            RichText::new(t.card_native_modes)
                                .size(10.5)
                                .color(TEXT_MUTED),
                        );
                        for mode in detected_modes.iter().take(12) {
                            let tuple = (mode.width, mode.height, mode.fps);
                            let sel = self.settings.custom_mode == Some(tuple);
                            let lbl = format!("{}×{} · {} FPS", mode.width, mode.height, mode.fps);
                            if ui.selectable_label(sel, lbl).clicked() {
                                self.settings.custom_mode = Some(tuple);
                                self.settings.save();
                                if self.is_playing {
                                    restart_needed = true;
                                }
                            }
                        }
                    }
                });
        });

        ui.add_space(12.0);

        // GPU Presentation mode
        ui.label(RichText::new(t.render_engine).size(11.5).color(TEXT_MUTED));
        ui.add_space(4.0);
        egui::ComboBox::from_id_salt("render_mode_cb")
            .width(620.0)
            .selected_text(render_mode_label(lang, self.settings.render_mode))
            .show_ui(ui, |ui| {
                for mode in [RenderMode::GpuDirect, RenderMode::VsyncSmooth] {
                    let sel = self.settings.render_mode == mode;
                    if ui
                        .selectable_label(sel, render_mode_label(lang, mode))
                        .clicked()
                    {
                        self.settings.render_mode = mode;
                        self.settings.save();
                    }
                }
            });

        ui.add_space(10.0);
        ui.label(RichText::new(t.latency_tip).size(11.0).color(TEXT_MUTED));

        if restart_needed {
            self.start_stream(ctx);
        }
    }

    fn draw_tab_audio(&mut self, ui: &mut egui::Ui) {
        let t = i18n::texts(self.settings.language);
        let mut restart_audio = false;

        ui.columns(2, |cols| {
            // Audio input
            cols[0].label(RichText::new(t.audio_source).size(11.5).color(TEXT_MUTED));
            cols[0].add_space(4.0);
            let cur_in_label = if self.settings.audio_explicit_none
                || self.settings.audio_device_id == "none"
                || self.settings.audio_device_id.is_empty()
            {
                t.no_audio
            } else {
                self.audio_inputs
                    .iter()
                    .find(|d| d.id == self.settings.audio_device_id)
                    .map(|d| d.label.as_str())
                    .unwrap_or(t.no_audio)
            };

            egui::ComboBox::from_id_salt("audio_in_cb")
                .width(290.0)
                .selected_text(cur_in_label)
                .show_ui(&mut cols[0], |ui| {
                    let is_none = self.settings.audio_explicit_none
                        || self.settings.audio_device_id == "none";
                    if ui.selectable_label(is_none, t.no_audio).clicked() {
                        self.settings.audio_device_id = "none".to_string();
                        self.settings.audio_device_label.clear();
                        self.settings.audio_explicit_none = true;
                        self.settings.save();
                        restart_audio = true;
                    }
                    for dev in &self.audio_inputs {
                        let sel = !self.settings.audio_explicit_none
                            && self.settings.audio_device_id == dev.id;
                        if ui.selectable_label(sel, &dev.label).clicked() {
                            self.settings.audio_device_id = dev.id.clone();
                            self.settings.audio_device_label = dev.label.clone();
                            self.settings.audio_explicit_none = false;
                            self.settings.save();
                            restart_audio = true;
                        }
                    }
                });

            // Audio output
            cols[1].label(RichText::new(t.audio_output).size(11.5).color(TEXT_MUTED));
            cols[1].add_space(4.0);
            let cur_out_label = if self.settings.audio_output_id == "default" {
                t.default_output
            } else {
                self.audio_outputs
                    .iter()
                    .find(|d| d.id == self.settings.audio_output_id)
                    .map(|d| d.label.as_str())
                    .unwrap_or(t.default_output)
            };

            egui::ComboBox::from_id_salt("audio_out_cb")
                .width(290.0)
                .selected_text(cur_out_label)
                .show_ui(&mut cols[1], |ui| {
                    let is_def = self.settings.audio_output_id == "default";
                    if ui.selectable_label(is_def, t.default_output).clicked() {
                        self.settings.audio_output_id = "default".to_string();
                        self.settings.audio_output_label.clear();
                        self.settings.save();
                        restart_audio = true;
                    }
                    for dev in &self.audio_outputs {
                        let sel = self.settings.audio_output_id == dev.id;
                        if ui.selectable_label(sel, &dev.label).clicked() {
                            self.settings.audio_output_id = dev.id.clone();
                            self.settings.audio_output_label = dev.label.clone();
                            self.settings.save();
                            restart_audio = true;
                        }
                    }
                });
        });

        ui.add_space(12.0);

        ui.columns(2, |cols| {
            // Volume slider
            cols[0].horizontal(|ui| {
                ui.label(RichText::new(t.volume).size(11.5).color(TEXT_MUTED));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{}%", self.settings.volume))
                            .size(11.5)
                            .monospace()
                            .color(TEXT_PRIMARY),
                    );
                });
            });
            if cols[0]
                .add(
                    egui::Slider::new(&mut self.settings.volume, 0..=100)
                        .show_value(false),
                )
                .changed()
            {
                self.audio.set_volume(self.settings.volume);
                self.settings.save();
            }

            // Mute & optional WASAPI Exclusive mode
            cols[1].add_space(6.0);
            if cols[1]
                .checkbox(&mut self.settings.muted, t.mute)
                .changed()
            {
                self.audio.set_muted(self.settings.muted);
                self.settings.save();
            }
            #[cfg(windows)]
            if cols[1]
                .checkbox(&mut self.settings.audio_exclusive, t.audio_exclusive)
                .changed()
            {
                self.settings.save();
                restart_audio = true;
            }
        });

        // Discreet live audio level meter (VU meter)
        ui.add_space(8.0);
        let level = if self.settings.muted {
            0.0
        } else {
            self.audio.level()
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(t.audio_level).size(11.0).color(TEXT_MUTED));
            let (bar_rect, _) =
                ui.allocate_exact_size(Vec2::new(560.0, 6.0), egui::Sense::hover());
            ui.painter()
                .rect_filled(bar_rect, CornerRadius::same(3), BG_ELEVATED);
            if level > 0.005 {
                let fill_w = (bar_rect.width() * level.clamp(0.0, 1.0)).max(3.0);
                let fill_rect =
                    egui::Rect::from_min_size(bar_rect.min, Vec2::new(fill_w, bar_rect.height()));
                let bar_color = if level > 0.9 {
                    ERR_RED
                } else if level > 0.72 {
                    WARN_AMBER
                } else {
                    LIVE_GREEN
                };
                ui.painter()
                    .rect_filled(fill_rect, CornerRadius::same(3), bar_color);
            }
        });

        ui.add_space(12.0);

        // Audio Delay slider + quick presets
        ui.horizontal(|ui| {
            ui.label(RichText::new(t.audio_delay).size(11.5).color(TEXT_MUTED));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{} ms", self.settings.audio_delay))
                        .size(11.5)
                        .monospace()
                        .color(TEXT_PRIMARY),
                );
                for (ms, label) in [(65, "65 ms"), (35, "35 ms"), (0, t.delay_direct)] {
                    if ghost_button(ui, label).clicked() {
                        self.settings.audio_delay = ms;
                        self.audio.set_delay_ms(ms);
                        self.settings.save();
                    }
                }
            });
        });
        if ui
            .add(
                egui::Slider::new(&mut self.settings.audio_delay, 0..=250)
                    .show_value(false),
            )
            .changed()
        {
            self.audio.set_delay_ms(self.settings.audio_delay);
            self.settings.save();
        }

        if restart_audio && self.is_playing {
            if self.settings.audio_explicit_none || self.settings.audio_device_id == "none" {
                self.audio.stop();
            } else {
                self.audio.start(
                    self.settings.audio_device_id.clone(),
                    self.settings.audio_output_id.clone(),
                    self.settings.audio_exclusive,
                );
            }
        }
    }

    fn draw_tab_image(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.language;
        let t = i18n::texts(lang);
        let mut changed = false;

        ui.columns(2, |cols| {
            cols[0].label(RichText::new(t.aspect_ratio).size(11.5).color(TEXT_MUTED));
            cols[0].add_space(4.0);
            egui::ComboBox::from_id_salt("aspect_cb")
                .width(290.0)
                .selected_text(aspect_label(lang, self.settings.aspect_mode))
                .show_ui(&mut cols[0], |ui| {
                    for mode in [AspectMode::Contain, AspectMode::Cover, AspectMode::Fill] {
                        let sel = self.settings.aspect_mode == mode;
                        if ui.selectable_label(sel, aspect_label(lang, mode)).clicked() {
                            self.settings.aspect_mode = mode;
                            changed = true;
                        }
                    }
                });

            cols[1].add_space(20.0);
            if cols[1]
                .checkbox(&mut self.settings.image.full_range, t.full_range_label)
                .changed()
            {
                changed = true;
            }
        });

        ui.add_space(12.0);

        ui.columns(2, |cols| {
            changed |= labeled_slider(
                &mut cols[0],
                t.sharpness,
                &mut self.settings.image.sharpness,
                0..=100,
                "%",
            );
            cols[0].add_space(8.0);
            changed |= labeled_slider(
                &mut cols[0],
                t.saturation,
                &mut self.settings.image.saturation,
                50..=160,
                "%",
            );

            changed |= labeled_slider(
                &mut cols[1],
                t.contrast,
                &mut self.settings.image.contrast,
                70..=140,
                "%",
            );
            cols[1].add_space(8.0);
            changed |= labeled_slider(
                &mut cols[1],
                t.brightness,
                &mut self.settings.image.brightness,
                -25..=25,
                "%",
            );
        });

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ghost_button(ui, t.reset_image).clicked() {
                    self.settings.image = ImageSettings::default();
                    changed = true;
                }
            });
        });

        if changed {
            self.settings.save();
        }
    }

    fn draw_tab_system(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let t = i18n::texts(self.settings.language);

        ui.horizontal(|ui| {
            ui.label(RichText::new(t.language).size(11.5).color(TEXT_MUTED));
            egui::ComboBox::from_id_salt("lang_cb")
                .width(130.0)
                .selected_text(match self.settings.language {
                    Language::Fr => "Français",
                    Language::En => "English",
                })
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(self.settings.language == Language::Fr, "Français")
                        .clicked()
                    {
                        self.settings.language = Language::Fr;
                        self.settings.save();
                    }
                    if ui
                        .selectable_label(self.settings.language == Language::En, "English")
                        .clicked()
                    {
                        self.settings.language = Language::En;
                        self.settings.save();
                    }
                });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("v{CURRENT_VERSION}"))
                        .size(11.5)
                        .monospace()
                        .color(TEXT_MUTED),
                );

                let (upd_lbl, upd_enabled) = match &self.update_state {
                    UpdateUiState::Checking => (t.update_checking.to_string(), false),
                    UpdateUiState::UpToDateUntil(_) => (t.no_update.to_string(), true),
                    UpdateUiState::Downloading { version, percent } => (
                        format!("{} v{version} ({:.0}%)", t.update_downloading, percent),
                        false,
                    ),
                    UpdateUiState::Ready { version, .. } => (
                        format!("{} (v{version})", t.update_restart_btn),
                        true,
                    ),
                    UpdateUiState::Idle => (t.update_check.to_string(), true),
                };

                if ui
                    .add_enabled(upd_enabled, ghost_btn_widget(&upd_lbl))
                    .clicked()
                {
                    if matches!(self.update_state, UpdateUiState::Ready { .. }) {
                        self.apply_staged_update_and_restart();
                    } else {
                        self.updater
                            .check_and_download_in_background(true, ctx.clone());
                    }
                }

                if ghost_button(ui, t.captures_folder).clicked() {
                    let dir = system::captures_dir();
                    system::open_path_or_url(&dir.to_string_lossy());
                }
            });
        });

        ui.add_space(12.0);
        ui.label(RichText::new(t.shortcuts).size(11.5).color(TEXT_MUTED));
        ui.add_space(6.0);

        let shortcuts = [
            ("F", t.sc_fullscreen),
            ("M", t.sc_mute),
            ("S", t.sc_shot),
            ("T", t.sc_stats),
            ("P", t.sc_pin),
            ("R", t.sc_reset),
            ("+ / -", t.sc_vol),
            ("H", t.sc_hide),
        ];

        egui::Grid::new("shortcuts_grid")
            .num_columns(4)
            .spacing([18.0, 6.0])
            .show(ui, |ui| {
                for (i, (key, desc)) in shortcuts.iter().enumerate() {
                    ui.horizontal(|ui| {
                        Frame::NONE
                            .fill(BG_ELEVATED)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(6, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(*key)
                                        .size(11.0)
                                        .monospace()
                                        .color(TEXT_PRIMARY),
                                );
                            });
                        ui.label(RichText::new(*desc).size(11.5).color(TEXT_MUTED));
                    });
                    if (i + 1) % 4 == 0 {
                        ui.end_row();
                    }
                }
            });
    }

}

impl eframe::App for CamLinkApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.dark_titlebar_applied {
            self.dark_titlebar_applied = true;
            system::apply_windows_dark_titlebar();
        }
        self.poll_hotplug(ctx);
        self.poll_capture_events();
        self.poll_updater(ctx);
        self.handle_shortcuts(ctx);
        self.update_idle_state(ctx);

        self.draw_video_surface(ctx);
        self.draw_standby(ctx);
        self.draw_telemetry_hud(ctx);
        self.draw_toasts(ctx);
        self.draw_bottom_osd(ctx);

        if self.active_tab == Some(DrawerTab::Audio) && self.is_playing {
            ctx.request_repaint_after(Duration::from_millis(50));
        }

        // Save window geometry when resized/moved
        ctx.input(|i| {
            let vp = &i.viewport();
            let maximized = vp.maximized.unwrap_or(false);
            #[cfg(not(windows))]
            {
                self.is_fullscreen = vp.fullscreen.unwrap_or(false);
            }
            let fullscreen = self.is_fullscreen;
            if !maximized && !fullscreen {
                if let Some(outer) = vp.outer_rect {
                    self.settings.window_bounds.x = Some(outer.min.x);
                    self.settings.window_bounds.y = Some(outer.min.y);
                }
                if let Some(inner) = vp.inner_rect {
                    self.settings.window_bounds.width = inner.width().max(640.0);
                    self.settings.window_bounds.height = inner.height().max(360.0);
                }
                self.settings.window_bounds.is_maximized = false;
            } else if maximized && !fullscreen {
                self.settings.window_bounds.is_maximized = true;
            }
        });
    }

    fn on_exit(&mut self) {
        self.stop_stream();
        self.settings.save();
        system::prevent_display_sleep(false);
        system::restore_timer_resolution();

        // Automatically apply any downloaded background update on exit (no reinstall wizard)
        if let UpdateUiState::Ready { staged_path, .. } = &self.update_state {
            system::apply_in_place_update(staged_path, false);
        }
    }
}

fn configure_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_SURFACE;
    visuals.panel_fill = Color32::BLACK;
    visuals.extreme_bg_color = Color32::from_rgb(10, 11, 13);
    visuals.faint_bg_color = BG_ELEVATED;

    visuals.widgets.noninteractive.bg_fill = BG_ELEVATED;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);

    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);

    visuals.widgets.hovered.bg_fill = BG_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(70, 75, 86));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);

    visuals.widgets.active.bg_fill = Color32::from_rgb(44, 48, 58);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);

    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);

    ctx.set_visuals(visuals);
}

fn hud_sep(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(1.0, 11.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 0.0, BORDER_SUBTLE);
}

fn dock_divider(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(1.0, 18.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 0.0, BORDER_SUBTLE);
}

fn primary_btn_widget(label: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).size(12.5).color(Color32::WHITE).strong())
        .fill(ACCENT)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(6))
        .min_size(Vec2::new(96.0, 30.0))
}

fn primary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(primary_btn_widget(label))
}

fn ghost_btn_widget(label: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).size(12.0).color(TEXT_PRIMARY))
        .fill(BG_ELEVATED)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(5))
        .min_size(Vec2::new(28.0, 26.0))
}

fn ghost_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(ghost_btn_widget(label))
}

fn tab_button(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let btn = egui::Button::new(
        RichText::new(label)
            .size(12.0)
            .color(if active { TEXT_PRIMARY } else { TEXT_MUTED }),
    )
    .fill(if active { BG_HOVER } else { Color32::TRANSPARENT })
    .stroke(if active {
        Stroke::new(1.0_f32, Color32::from_rgb(66, 70, 82))
    } else {
        Stroke::NONE
    })
    .corner_radius(CornerRadius::same(6))
    .min_size(Vec2::new(58.0, 28.0));
    ui.add(btn)
}

fn dock_btn(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let btn = egui::Button::new(
        RichText::new(label)
            .size(11.5)
            .color(if active { Color32::WHITE } else { TEXT_MUTED }),
    )
    .fill(if active { ACCENT } else { Color32::TRANSPARENT })
    .stroke(if active {
        Stroke::NONE
    } else {
        Stroke::new(1.0_f32, Color32::TRANSPARENT)
    })
    .corner_radius(CornerRadius::same(6))
    .min_size(Vec2::new(32.0, 28.0));
    ui.add(btn)
}

fn labeled_slider(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut i32,
    range: std::ops::RangeInclusive<i32>,
    suffix: &str,
) -> bool {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(11.5).color(TEXT_MUTED));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let prefix = if *range.start() < 0 && *value > 0 {
                "+"
            } else {
                ""
            };
            ui.label(
                RichText::new(format!("{prefix}{value}{suffix}"))
                    .size(11.5)
                    .monospace()
                    .color(TEXT_PRIMARY),
            );
        });
    });
    ui.add(egui::Slider::new(value, range).show_value(false))
        .changed()
}

#[derive(Clone, Copy)]
enum VectorIcon {
    Close,
    Refresh,
    Fullscreen,
}

fn vector_icon_btn(ui: &mut egui::Ui, icon: VectorIcon, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(28.0, 28.0), egui::Sense::click());
    let bg = if active {
        ACCENT
    } else if resp.hovered() {
        BG_HOVER
    } else {
        Color32::TRANSPARENT
    };
    let border = if active {
        Stroke::NONE
    } else if resp.hovered() {
        Stroke::new(1.0_f32, BORDER_SUBTLE)
    } else {
        Stroke::NONE
    };
    let fg = if active {
        Color32::WHITE
    } else if resp.hovered() {
        TEXT_PRIMARY
    } else {
        TEXT_MUTED
    };

    ui.painter()
        .rect(rect, CornerRadius::same(6), bg, border, egui::StrokeKind::Inside);

    let c = rect.center();
    let s = Stroke::new(1.5_f32, fg);

    match icon {
        VectorIcon::Close => {
            let d = 4.5_f32;
            ui.painter()
                .line_segment([egui::pos2(c.x - d, c.y - d), egui::pos2(c.x + d, c.y + d)], s);
            ui.painter()
                .line_segment([egui::pos2(c.x + d, c.y - d), egui::pos2(c.x - d, c.y + d)], s);
        }
        VectorIcon::Refresh => {
            let r = 5.5_f32;
            let segments = 14;
            let start_angle = -0.35_f32;
            let sweep = std::f32::consts::TAU * 0.78;
            let mut pts = Vec::with_capacity(segments + 1);
            for i in 0..=segments {
                let a = start_angle + sweep * (i as f32 / segments as f32);
                pts.push(egui::pos2(c.x + r * a.cos(), c.y + r * a.sin()));
            }
            ui.painter().add(egui::Shape::line(pts, s));
            // Small arrowhead at start_angle
            let tip = egui::pos2(c.x + r * start_angle.cos(), c.y + r * start_angle.sin());
            ui.painter()
                .line_segment([tip, egui::pos2(tip.x - 3.5, tip.y - 0.5)], s);
            ui.painter()
                .line_segment([tip, egui::pos2(tip.x + 0.5, tip.y - 3.5)], s);
        }
        VectorIcon::Fullscreen => {
            let o = 5.5_f32;
            let len = 3.5_f32;
            // Top-left
            ui.painter()
                .line_segment([egui::pos2(c.x - o, c.y - o), egui::pos2(c.x - o + len, c.y - o)], s);
            ui.painter()
                .line_segment([egui::pos2(c.x - o, c.y - o), egui::pos2(c.x - o, c.y - o + len)], s);
            // Top-right
            ui.painter()
                .line_segment([egui::pos2(c.x + o, c.y - o), egui::pos2(c.x + o - len, c.y - o)], s);
            ui.painter()
                .line_segment([egui::pos2(c.x + o, c.y - o), egui::pos2(c.x + o, c.y - o + len)], s);
            // Bottom-left
            ui.painter()
                .line_segment([egui::pos2(c.x - o, c.y + o), egui::pos2(c.x - o + len, c.y + o)], s);
            ui.painter()
                .line_segment([egui::pos2(c.x - o, c.y + o), egui::pos2(c.x - o, c.y + o - len)], s);
            // Bottom-right
            ui.painter()
                .line_segment([egui::pos2(c.x + o, c.y + o), egui::pos2(c.x + o - len, c.y + o)], s);
            ui.painter()
                .line_segment([egui::pos2(c.x + o, c.y + o), egui::pos2(c.x + o, c.y + o - len)], s);
        }
    }

    resp
}
