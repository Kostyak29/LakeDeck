use crate::hardware::protocol::OLED_FRAME_BYTES;
use crate::state::models::RgbConfig;
use anyhow::Result;

#[derive(Debug, Clone)]
pub enum TransportCommand {
    SetMode(u8),
    MarkConfigDirty,
    KmkConfigChunk { seq: u8, total: u8, data: Vec<u8> },
    SoftReboot,
    OledFrameFull(Box<[u8; OLED_FRAME_BYTES]>),
    OledFramePages { page_mask: u8, data: Vec<u8> },
    OledBrightness(u8),
    OledPower(bool),
    OledFlip(bool),
    RgbConfig(RgbConfig),
    RgbPixels(Vec<[u8; 3]>),
}

pub trait DeviceTransport: Send + Sync {
    fn kind(&self) -> &'static str;
    fn is_connected(&self) -> bool;
    fn send(&self, cmd: TransportCommand) -> Result<()>;
}
