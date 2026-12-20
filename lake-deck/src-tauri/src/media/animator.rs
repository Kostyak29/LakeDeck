use crate::hardware::manager::DeviceManager;
use crate::hardware::protocol::OLED_FRAME_BYTES;
use crate::media::dither::rgba_to_1bit_oled;
use crate::media::renderer::{
    decode_gif_frames, is_gif_source, render_oled_custom_text, render_oled_feedback,
    render_oled_from_image_source, render_oled_screensaver_frame,
    render_oled_smart_grid_with_folders,
};
use crate::state::models::{ImageAdjustments, OledMode, SlotConfig, KEY_COUNT};
use crate::state::store::StateStore;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

#[derive(Clone)]
struct FeedbackOverlay {
    title: String,
    subtitle: String,
    progress: Option<f32>,
    expires_at: Instant,
}

struct CachedGifOled {
    source: String,
    adj: ImageAdjustments,
    frames: Vec<([u8; OLED_FRAME_BYTES], u32)>,
    index: usize,
    next_at: Instant,
}

type StaticOledCache = Option<(String, ImageAdjustments, [u8; OLED_FRAME_BYTES])>;

pub struct DisplayAnimator {
    store: Arc<StateStore>,
    devices: Arc<DeviceManager>,
    feedback: Mutex<Option<FeedbackOverlay>>,
    screensaver_active: Mutex<bool>,
    oled_gif_cache: Mutex<Option<CachedGifOled>>,
    static_oled_cache: Mutex<StaticOledCache>,
    tick: Mutex<u64>,
    notify: Arc<Notify>,
    force_full: AtomicBool,
}

pub fn resolve_smart_grid_header(
    template: &str,
    profile_name: &str,
    page_name: &str,
    folder_name: Option<&str>,
) -> String {
    let current = folder_name.unwrap_or(page_name);
    let tpl = template.trim();
    if tpl.is_empty() {
        return current.to_string();
    }
    if folder_name.is_some() && !tpl.contains("{page}") && !tpl.contains("{folder}") {
        return current.to_string();
    }
    let now_local = chrono::Local::now();
    let expanded = tpl
        .replace("{profile}", profile_name)
        .replace("{page}", current)
        .replace("{folder}", folder_name.unwrap_or(""))
        .replace("{time_s}", &now_local.format("%H:%M:%S").to_string())
        .replace("{time}", &now_local.format("%H:%M").to_string());
    if expanded.trim().is_empty() {
        current.to_string()
    } else {
        expanded
    }
}

impl DisplayAnimator {
    pub fn new(store: Arc<StateStore>, devices: Arc<DeviceManager>) -> Arc<Self> {
        Arc::new(Self {
            store,
            devices,
            feedback: Mutex::new(None),
            screensaver_active: Mutex::new(false),
            oled_gif_cache: Mutex::new(None),
            static_oled_cache: Mutex::new(None),
            tick: Mutex::new(0),
            notify: Arc::new(Notify::new()),
            force_full: AtomicBool::new(false),
        })
    }

    pub fn request_render(&self, force_full: bool) {
        if force_full {
            self.force_full.store(true, Ordering::SeqCst);
        }
        self.notify.notify_one();
    }

    pub fn show_feedback(&self, title: impl Into<String>, subtitle: impl Into<String>, progress: Option<f32>) {
        let prof = self.store.active_profile();
        if !prof.oled.feedback_overlay {
            return;
        }
        let dur = Duration::from_millis(prof.oled.feedback_duration_ms.clamp(150, 5000));
        *self.feedback.lock().unwrap() = Some(FeedbackOverlay {
            title: title.into(),
            subtitle: subtitle.into(),
            progress,
            expires_at: Instant::now() + dur,
        });
        self.request_render(false);
    }

    pub fn show_nav_feedback(&self, title: impl Into<String>, subtitle: impl Into<String>) {
        let prof = self.store.active_profile();
        if !prof.oled.feedback_overlay {
            return;
        }
        let dur = Duration::from_millis(prof.oled.nav_feedback_duration_ms.clamp(150, 3000));
        *self.feedback.lock().unwrap() = Some(FeedbackOverlay {
            title: title.into(),
            subtitle: subtitle.into(),
            progress: None,
            expires_at: Instant::now() + dur,
        });
        self.request_render(false);
    }

    pub fn set_screensaver(&self, active: bool) {
        let changed = {
            let mut g = self.screensaver_active.lock().unwrap();
            let prev = *g;
            *g = active;
            prev != active
        };
        if changed {
            self.request_render(false);
        }
    }

    pub fn is_screensaver(&self) -> bool {
        *self.screensaver_active.lock().unwrap()
    }

    pub fn render_once(&self, force_full: bool) {
        self.render_internal(force_full);
        self.notify.notify_one();
    }

    fn render_internal(&self, force_full: bool) {
        if self.devices.is_sleeping() {
            return;
        }

        // 1. Feedback overlay takes priority (drop mutex guard BEFORE rendering or clearing!)
        let active_fb = {
            let mut guard = self.feedback.lock().unwrap();
            match guard.as_ref() {
                Some(fb) if Instant::now() < fb.expires_at => Some(fb.clone()),
                Some(_) => {
                    *guard = None;
                    None
                }
                None => None,
            }
        };
        if let Some(fb) = active_fb {
            let frame = render_oled_feedback(&fb.title, &fb.subtitle, fb.progress);
            self.devices.push_oled_frame(&frame, force_full);
            return;
        }

        let prof = self.store.active_profile();

        // 2. Screensaver mode (either automatic idle or explicitly selected)
        if self.is_screensaver() || prof.oled.mode == OledMode::Screensaver {
            if let Some(ref src) = prof.oled.screensaver_media_path {
                if !src.is_empty() {
                    if let Some(frame) = self.next_gif_or_static_oled(src, &prof.oled.adjustments) {
                        self.devices.push_oled_frame(&frame, force_full);
                        return;
                    }
                }
            }
            let mut t = self.tick.lock().unwrap();
            let frame = render_oled_screensaver_frame(*t);
            *t = t.wrapping_add(1);
            self.devices.push_oled_frame(&frame, force_full);
            return;
        }

        // 3. Profile OLED mode
        let frame = match prof.oled.mode {
            OledMode::CustomText => {
                render_oled_custom_text(&prof.oled.header, &prof.oled.lines, &prof.oled.font)
            }
            OledMode::Media => {
                if let Some(ref src) = prof.oled.media_path {
                    if !src.is_empty() {
                        if let Some(f) = self.next_gif_or_static_oled(src, &prof.oled.adjustments) {
                            f
                        } else {
                            self.smart_grid_frame(&prof)
                        }
                    } else {
                        self.smart_grid_frame(&prof)
                    }
                } else {
                    self.smart_grid_frame(&prof)
                }
            }
            OledMode::SmartGrid | OledMode::Screensaver => self.smart_grid_frame(&prof),
        };

        self.devices.push_oled_frame(&frame, force_full);
    }

    fn next_wait_duration(&self) -> Option<Duration> {
        if self.devices.is_sleeping() {
            return None;
        }

        let now = Instant::now();
        let fb_expires = self.feedback.lock().unwrap().as_ref().map(|fb| fb.expires_at);
        if let Some(expires_at) = fb_expires {
            if expires_at > now {
                return Some(expires_at.saturating_duration_since(now));
            }
        }

        let prof = self.store.active_profile();
        if self.is_screensaver() || prof.oled.mode == OledMode::Screensaver {
            if let Some(ref src) = prof.oled.screensaver_media_path {
                if !src.is_empty() {
                    if !is_gif_source(src) {
                        return None;
                    }
                    return self.gif_wait_for(src, now);
                }
            }
            let fps = self.store.settings().oled_fps_limit.clamp(5, 30) as u64;
            return Some(Duration::from_millis((1000 / fps).max(33)));
        }

        if prof.oled.mode == OledMode::Media {
            if let Some(ref src) = prof.oled.media_path {
                if !src.is_empty() && is_gif_source(src) {
                    return self.gif_wait_for(src, now);
                }
            }
        }

        if prof.oled.mode == OledMode::SmartGrid && prof.oled.smart_grid_header.contains("{time") {
            return Some(Duration::from_secs(1));
        }

        None
    }

    fn gif_wait_for(&self, source: &str, now: Instant) -> Option<Duration> {
        let guard = self.oled_gif_cache.lock().unwrap();
        let cache = guard.as_ref()?;
        if cache.source != source || cache.frames.len() <= 1 {
            return None;
        }
        Some(
            cache
                .next_at
                .saturating_duration_since(now)
                .max(Duration::from_millis(16)),
        )
    }

    fn smart_grid_frame(&self, prof: &crate::state::models::Profile) -> [u8; OLED_FRAME_BYTES] {
        let page_idx = self.store.active_page_index();
        let page_name = prof
            .pages
            .get(page_idx)
            .map(|p| p.name.as_str())
            .unwrap_or("P1");
        let crumbs = self.store.current_breadcrumb();
        let hdr = resolve_smart_grid_header(
            &prof.oled.smart_grid_header,
            &prof.name,
            page_name,
            crumbs.last().map(|(_, fname)| fname.as_str()),
        );
        let slots = self.store.effective_slots();
        let mut folder_mask = 0u16;
        let labels: [String; KEY_COUNT] = std::array::from_fn(|i| match slots.get(i) {
            Some(SlotConfig::Action { action }) => self
                .store
                .runtime_overrides
                .get(&action.id)
                .and_then(|o| o.title.clone())
                .unwrap_or_else(|| action.current_visual().title.clone()),
            Some(SlotConfig::Folder { folder }) => {
                folder_mask |= 1 << i;
                folder.name.clone()
            }
            _ => String::new(),
        });
        render_oled_smart_grid_with_folders(
            &hdr,
            &labels,
            self.store.pressed_mask(),
            folder_mask,
            &prof.oled.font,
            &prof.oled.smart_grid_header_font,
        )
    }

    fn next_gif_or_static_oled(
        &self,
        source: &str,
        adj: &ImageAdjustments,
    ) -> Option<[u8; OLED_FRAME_BYTES]> {
        if !is_gif_source(source) {
            {
                let cache = self.static_oled_cache.lock().unwrap();
                if let Some((cached_src, cached_adj, frame)) = cache.as_ref() {
                    if cached_src == source && cached_adj == adj {
                        return Some(*frame);
                    }
                }
            }
            let frame = render_oled_from_image_source(source, adj).ok()?;
            *self.static_oled_cache.lock().unwrap() = Some((source.to_string(), adj.clone(), frame));
            return Some(frame);
        }
        let mut guard = self.oled_gif_cache.lock().unwrap();
        let need_reload = match guard.as_ref() {
            Some(c) => c.source != source || c.adj != *adj,
            None => true,
        };
        if need_reload {
            let decoded = decode_gif_frames(source).ok()?;
            let pre: Vec<([u8; OLED_FRAME_BYTES], u32)> = decoded
                .into_iter()
                .map(|f| (rgba_to_1bit_oled(&f.rgba, adj), f.delay_ms))
                .collect();
            if pre.is_empty() {
                return None;
            }
            let first_delay = pre[0].1;
            *guard = Some(CachedGifOled {
                source: source.to_string(),
                adj: adj.clone(),
                frames: pre,
                index: 0,
                next_at: Instant::now() + Duration::from_millis(first_delay as u64),
            });
        }
        let cache = guard.as_mut()?;
        if Instant::now() >= cache.next_at && cache.frames.len() > 1 {
            cache.index = (cache.index + 1) % cache.frames.len();
            let fps_limit = self.store.settings().oled_fps_limit.clamp(5, 30) as u64;
            let min_frame_ms = (1000 / fps_limit).max(33);
            let delay = (cache.frames[cache.index].1 as u64).max(min_frame_ms);
            cache.next_at = Instant::now() + Duration::from_millis(delay);
        }
        Some(cache.frames[cache.index].0)
    }

    pub fn spawn_loop(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                let force = me.force_full.swap(false, Ordering::SeqCst);
                me.render_internal(force);
                match me.next_wait_duration() {
                    Some(dur) => {
                        tokio::select! {
                            _ = me.notify.notified() => {}
                            _ = tokio::time::sleep(dur.max(Duration::from_millis(16))) => {}
                        }
                    }
                    None => {
                        me.notify.notified().await;
                    }
                }
            }
        });
    }
}
