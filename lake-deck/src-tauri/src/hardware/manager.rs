use crate::hardware::circuitpy::{detect_circuitpy_mount, query_storage_info};
use crate::hardware::protocol::{
    DeviceInfo, DeviceStatus, HardwareEvent, Rp2040StorageInfo, MODE_STANDALONE, OLED_FRAME_BYTES,
};
use crate::hardware::serial_cdc::SerialCdcTransport;
use crate::hardware::transport::{DeviceTransport, TransportCommand};
use crate::hardware::virtual_device::VirtualDeviceTransport;
use crate::media::dither::diff_oled_pages;
use crate::state::models::{DeviceModePreference, RgbConfig};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use std::sync::{Arc, Mutex, RwLock};
use tauri::{AppHandle, Emitter};
use tokio::sync::broadcast;

#[derive(Debug, Clone, serde::Serialize)]
pub struct OledFrameEvent {
    pub frame_b64: String, // raw 1024-byte SSD1315 buffer
    pub flip: bool,
    pub brightness: u8,
    pub sleeping: bool,
}

pub struct DeviceManager {
    pub serial: SerialCdcTransport,
    pub virtual_dev: VirtualDeviceTransport,
    pub event_tx: broadcast::Sender<HardwareEvent>,
    mode_pref: RwLock<DeviceModePreference>,
    last_oled: Mutex<[u8; OLED_FRAME_BYTES]>,
    has_sent_initial: Mutex<bool>,
    brightness: RwLock<u8>,
    sleeping: RwLock<bool>,
    flip: RwLock<bool>,
    rgb: RwLock<RgbConfig>,
    led_count: RwLock<u8>,
    last_rp2040_sync_ms: RwLock<Option<i64>>,
    cached_storage: RwLock<Rp2040StorageInfo>,
    app_handle: RwLock<Option<AppHandle>>,
}

impl DeviceManager {
    pub fn new(pref: DeviceModePreference, port_override: Option<String>, led_count: u8) -> Arc<Self> {
        let (event_tx, _) = broadcast::channel(256);
        let initially_paused = pref == DeviceModePreference::Virtual;
        let serial = SerialCdcTransport::start_with_paused(
            event_tx.clone(),
            port_override,
            initially_paused,
        );
        let virtual_dev = VirtualDeviceTransport::new(event_tx.clone());
        Arc::new(Self {
            serial,
            virtual_dev,
            event_tx,
            mode_pref: RwLock::new(pref),
            last_oled: Mutex::new([0u8; OLED_FRAME_BYTES]),
            has_sent_initial: Mutex::new(false),
            brightness: RwLock::new(85),
            sleeping: RwLock::new(false),
            flip: RwLock::new(false),
            rgb: RwLock::new(RgbConfig::default()),
            led_count: RwLock::new(led_count),
            last_rp2040_sync_ms: RwLock::new(None),
            cached_storage: RwLock::new(Rp2040StorageInfo::default()),
            app_handle: RwLock::new(None),
        })
    }

    pub fn set_last_rp2040_sync_ms(&self, ts_ms: i64) {
        *self.last_rp2040_sync_ms.write().unwrap() = Some(ts_ms);
        self.cached_storage.write().unwrap().last_sync_ms = Some(ts_ms);
    }

    /// Background-only refresh (spawns `df -k`); NEVER called in UI hot path.
    pub fn refresh_storage_cache(&self) {
        let last_sync = *self.last_rp2040_sync_ms.read().unwrap();
        let info = match detect_circuitpy_mount() {
            Some(m) => query_storage_info(&m, last_sync),
            None => Rp2040StorageInfo::default(),
        };
        *self.cached_storage.write().unwrap() = info;
    }

    /// Push compact standalone KMK config JSON live into RP2040 RAM (zero reboot!).
    pub fn push_kmk_config_live(&self, json_bytes: &[u8]) {
        if !self.serial.is_connected() || json_bytes.is_empty() {
            return;
        }
        const CHUNK: usize = 900;
        let total = json_bytes.len().div_ceil(CHUNK).min(255) as u8;
        for (i, slice) in json_bytes.chunks(CHUNK).take(255).enumerate() {
            let _ = self.serial.send(TransportCommand::KmkConfigChunk {
                seq: i as u8,
                total,
                data: slice.to_vec(),
            });
        }
    }

    pub fn mark_config_dirty(&self) {
        if self.serial.is_connected() {
            let _ = self.serial.send(TransportCommand::MarkConfigDirty);
        }
    }

    pub fn set_standalone_mode(&self) {
        if self.serial.is_connected() {
            let _ = self.serial.send(TransportCommand::SetMode(MODE_STANDALONE));
        }
    }

    pub fn trigger_soft_reboot(&self) -> bool {
        if self.serial.is_connected() {
            self.serial.send(TransportCommand::SoftReboot).is_ok()
        } else {
            false
        }
    }

    /// Cleanly reboot RP2040: try framed CMD_SOFT_REBOOT on CDC data port first;
    /// if disconnected or unresponsive (e.g. frozen Python loop), fall back to REPL Ctrl-C + Ctrl-D.
    /// Triggers reconnect so HOST mode, OLED, and RGB restore automatically.
    pub async fn reboot_macropad(&self) -> Result<String, String> {
        let port_hint = self.serial.current_info().and_then(|i| i.port);
        let prev_pong = self.serial.last_pong_seq();
        let sent_cdc = self.trigger_soft_reboot();

        if sent_cdc {
            let mut acked = false;
            for _ in 0..12 {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                if self.serial.last_pong_seq() != prev_pong {
                    acked = true;
                    break;
                }
            }
            if acked {
                // Give RP2040 supervisor.reload() time to restart cleanly before re-probing
                tokio::time::sleep(std::time::Duration::from_millis(900)).await;
                self.serial.request_reconnect();
                return Ok("Macropad rebooted (USB CDC) — reconnecting...".to_string());
            }
        }

        // Fallback: interrupt & soft-reboot via CircuitPython REPL console port
        let repl_res = tokio::task::spawn_blocking(move || {
            crate::hardware::serial_cdc::reboot_via_console_port(port_hint.as_deref())
        })
        .await
        .map_err(|e| e.to_string())?;

        match repl_res {
            Ok(console_port) => {
                tokio::time::sleep(std::time::Duration::from_millis(900)).await;
                self.serial.request_reconnect();
                Ok(format!(
                    "Force-rebooted macropad via REPL ({console_port}) — reconnecting..."
                ))
            }
            Err(e) => Err(format!(
                "Could not reboot macropad ({e}). Try replugging USB-C."
            )),
        }
    }

    pub fn attach_app(&self, handle: AppHandle) {
        *self.app_handle.write().unwrap() = Some(handle);
    }

    pub fn set_mode_pref(&self, pref: DeviceModePreference) {
        self.serial.set_paused(pref == DeviceModePreference::Virtual);
        *self.mode_pref.write().unwrap() = pref;
        self.emit_status();
    }

    pub fn set_led_count(&self, count: u8) {
        *self.led_count.write().unwrap() = count;
        self.emit_status();
    }

    pub fn using_real(&self) -> bool {
        let pref = self.mode_pref.read().unwrap().clone();
        match pref {
            DeviceModePreference::Virtual => false,
            DeviceModePreference::Auto | DeviceModePreference::RealOnly => self.serial.is_connected(),
        }
    }

    pub fn status(&self) -> DeviceStatus {
        let real_connected = self.serial.is_connected();
        let pref = self.mode_pref.read().unwrap().clone();
        let use_real = self.using_real();
        let info = if use_real {
            self.serial
                .current_info()
                .unwrap_or_else(|| DeviceInfo::virtual_default(*self.led_count.read().unwrap()))
        } else {
            DeviceInfo::virtual_default(*self.led_count.read().unwrap())
        };
        let connected = match pref {
            DeviceModePreference::RealOnly => real_connected,
            _ => true,
        };
        let rp2040_storage = self.cached_storage.read().unwrap().clone();
        let mount_path = rp2040_storage.mount_path.clone();
        DeviceStatus {
            connected,
            active_transport: if use_real { "usb_cdc" } else { "virtual" }.to_string(),
            real_connected,
            port_name: self.serial.current_info().and_then(|i| i.port),
            info,
            brightness: *self.brightness.read().unwrap(),
            sleeping: *self.sleeping.read().unwrap(),
            flip: *self.flip.read().unwrap(),
            circuitpy_mount: mount_path,
            rp2040_storage,
        }
    }

    pub fn current_oled_frame(&self) -> [u8; OLED_FRAME_BYTES] {
        *self.last_oled.lock().unwrap()
    }

    pub fn is_sleeping(&self) -> bool {
        *self.sleeping.read().unwrap()
    }

    pub fn brightness(&self) -> u8 {
        *self.brightness.read().unwrap()
    }

    pub fn flip(&self) -> bool {
        *self.flip.read().unwrap()
    }

    pub fn push_oled_frame(&self, frame: &[u8; OLED_FRAME_BYTES], force_full: bool) {
        let (mask, delta_bytes, changed) = {
            let mut prev = self.last_oled.lock().unwrap();
            let mut init = self.has_sent_initial.lock().unwrap();
            if force_full || !*init {
                prev.copy_from_slice(frame);
                *init = true;
                (0xFFu8, frame.to_vec(), true)
            } else {
                let (m, d) = diff_oled_pages(&prev, frame);
                if m != 0 {
                    prev.copy_from_slice(frame);
                    (m, d, true)
                } else {
                    (0, Vec::new(), false)
                }
            }
        };

        if !changed {
            return;
        }

        // Always update virtual simulator so UI preview stays 100% live
        let _ = self
            .virtual_dev
            .send(TransportCommand::OledFrameFull(Box::new(*frame)));

        if self.using_real() {
            let cmd = if mask == 0xFF {
                TransportCommand::OledFrameFull(Box::new(*frame))
            } else {
                TransportCommand::OledFramePages {
                    page_mask: mask,
                    data: delta_bytes,
                }
            };
            let _ = self.serial.send(cmd);
        }

        let app_opt = self.app_handle.read().unwrap().clone();
        if let Some(app) = app_opt {
            let _ = app.emit(
                "oled-frame-updated",
                OledFrameEvent {
                    frame_b64: B64.encode(frame),
                    flip: self.flip(),
                    brightness: self.brightness(),
                    sleeping: self.is_sleeping(),
                },
            );
        }
    }

    pub fn set_brightness(&self, ui_pct: u8) {
        let pct = ui_pct.min(100);
        {
            let mut g = self.brightness.write().unwrap();
            if *g == pct {
                return;
            }
            *g = pct;
        }
        let contrast = ((pct as u16 * 255) / 100) as u8;
        let _ = self.virtual_dev.send(TransportCommand::OledBrightness(contrast));
        if self.using_real() {
            let _ = self.serial.send(TransportCommand::OledBrightness(contrast));
        }
        self.emit_status();
        self.emit_oled_meta();
    }

    pub fn set_sleeping(&self, _sleep: bool) {
        // Sleep mode is temporarily disabled; always keep the device awake.
        let was_sleeping = {
            let mut g = self.sleeping.write().unwrap();
            let prev = *g;
            *g = false;
            prev
        };
        if was_sleeping {
            let _ = self.virtual_dev.send(TransportCommand::OledPower(true));
            if self.using_real() {
                let _ = self.serial.send(TransportCommand::OledPower(true));
                let rgb = self.rgb.read().unwrap().clone();
                let _ = self.serial.send(TransportCommand::RgbConfig(rgb));
            }
            self.emit_status();
            self.emit_oled_meta();
        }
    }

    pub fn set_flip(&self, flip: bool) {
        {
            let mut g = self.flip.write().unwrap();
            if *g == flip {
                return;
            }
            *g = flip;
        }
        let _ = self.virtual_dev.send(TransportCommand::OledFlip(flip));
        if self.using_real() {
            let _ = self.serial.send(TransportCommand::OledFlip(flip));
        }
        self.emit_status();
        self.emit_oled_meta();
    }

    pub fn set_rgb(&self, mut cfg: RgbConfig) {
        cfg.val = cfg.clamped_val();
        *self.rgb.write().unwrap() = cfg.clone();
        let _ = self.virtual_dev.send(TransportCommand::RgbConfig(cfg.clone()));
        if self.using_real() && !self.is_sleeping() {
            let _ = self.serial.send(TransportCommand::RgbConfig(cfg));
        }
    }

    /// Restore full display & RGB state right after USB hot-plug reconnect
    pub fn restore_real_device_state(&self) {
        if !self.using_real() {
            return;
        }
        let b = ((self.brightness() as u16 * 255) / 100) as u8;
        let _ = self.serial.send(TransportCommand::OledFlip(self.flip()));
        let _ = self.serial.send(TransportCommand::OledBrightness(b));
        let _ = self.serial.send(TransportCommand::OledPower(!self.is_sleeping()));
        let frame = self.current_oled_frame();
        let _ = self
            .serial
            .send(TransportCommand::OledFrameFull(Box::new(frame)));
        let mut rgb = self.rgb.read().unwrap().clone();
        if self.is_sleeping() {
            rgb.enabled = false;
        }
        let _ = self.serial.send(TransportCommand::RgbConfig(rgb));
        self.emit_status();
    }

    pub fn emit_status(&self) {
        let app_opt = self.app_handle.read().unwrap().clone();
        if let Some(app) = app_opt {
            let _ = app.emit("device-status-changed", self.status());
        }
    }

    fn emit_oled_meta(&self) {
        let app_opt = self.app_handle.read().unwrap().clone();
        if let Some(app) = app_opt {
            let frame = self.current_oled_frame();
            let _ = app.emit(
                "oled-frame-updated",
                OledFrameEvent {
                    frame_b64: B64.encode(frame),
                    flip: self.flip(),
                    brightness: self.brightness(),
                    sleeping: self.is_sleeping(),
                },
            );
        }
    }
}
