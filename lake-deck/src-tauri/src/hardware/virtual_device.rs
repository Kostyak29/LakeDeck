use crate::hardware::protocol::{HardwareEvent, OLED_FRAME_BYTES};
use crate::hardware::transport::{DeviceTransport, TransportCommand};
use crate::state::models::RgbConfig;
use anyhow::Result;
use std::sync::RwLock;
use tokio::sync::broadcast;

#[derive(Debug, Clone)]
pub struct VirtualDeviceState {
    pub framebuffer: [u8; OLED_FRAME_BYTES],
    pub brightness: u8,
    pub sleeping: bool,
    pub flip: bool,
    pub rgb: RgbConfig,
    pub mode: u8,
}

pub struct VirtualDeviceTransport {
    state: RwLock<VirtualDeviceState>,
    event_tx: broadcast::Sender<HardwareEvent>,
}

impl VirtualDeviceTransport {
    pub fn new(event_tx: broadcast::Sender<HardwareEvent>) -> Self {
        Self {
            state: RwLock::new(VirtualDeviceState {
                framebuffer: [0u8; OLED_FRAME_BYTES],
                brightness: 217,
                sleeping: false,
                flip: false,
                rgb: RgbConfig::default(),
                mode: 1,
            }),
            event_tx,
        }
    }

    pub fn snapshot(&self) -> VirtualDeviceState {
        self.state.read().unwrap().clone()
    }

    pub fn simulate_key(&self, key_idx: u8, down: bool) {
        if down {
            let _ = self.event_tx.send(HardwareEvent::KeyDown(key_idx));
        } else {
            let _ = self.event_tx.send(HardwareEvent::KeyUp(key_idx));
        }
    }

    pub fn simulate_encoder_rotate(&self, delta: i8) {
        let _ = self.event_tx.send(HardwareEvent::EncoderRotate { index: 0, delta });
    }

    pub fn simulate_encoder_press(&self, down: bool) {
        if down {
            let _ = self.event_tx.send(HardwareEvent::EncoderDown(0));
        } else {
            let _ = self.event_tx.send(HardwareEvent::EncoderUp(0));
        }
    }
}

impl DeviceTransport for VirtualDeviceTransport {
    fn kind(&self) -> &'static str {
        "virtual"
    }

    fn is_connected(&self) -> bool {
        true
    }

    fn send(&self, cmd: TransportCommand) -> Result<()> {
        let mut st = self.state.write().unwrap();
        match cmd {
            TransportCommand::SetMode(m) => st.mode = m,
            TransportCommand::MarkConfigDirty => {}
            TransportCommand::KmkConfigChunk { .. } => {}
            TransportCommand::SoftReboot => {}
            TransportCommand::OledFrameFull(buf) => {
                st.framebuffer.copy_from_slice(&buf[..]);
            }
            TransportCommand::OledFramePages { page_mask, data } => {
                let mut offset = 0;
                for p in 0..8 {
                    if (page_mask & (1 << p)) != 0 && offset + 128 <= data.len() {
                        st.framebuffer[p * 128..(p + 1) * 128]
                            .copy_from_slice(&data[offset..offset + 128]);
                        offset += 128;
                    }
                }
            }
            TransportCommand::OledBrightness(b) => st.brightness = b,
            TransportCommand::OledPower(on) => st.sleeping = !on,
            TransportCommand::OledFlip(flip) => st.flip = flip,
            TransportCommand::RgbConfig(mut cfg) => {
                cfg.val = cfg.clamped_val();
                st.rgb = cfg;
            }
            TransportCommand::RgbPixels(_) => {}
        }
        Ok(())
    }
}
