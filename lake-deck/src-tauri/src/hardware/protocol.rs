use crc::{Crc, CRC_16_IBM_3740};
use serde::{Deserialize, Serialize};

pub const SYNC0: u8 = 0xAA;
pub const SYNC1: u8 = 0x55;
pub const MAX_PAYLOAD: usize = 1200;
pub const OLED_WIDTH: usize = 128;
pub const OLED_HEIGHT: usize = 64;
pub const OLED_PAGES: usize = 8;
pub const OLED_FRAME_BYTES: usize = OLED_WIDTH * OLED_PAGES; // 1024 bytes

// Host -> Device opcodes
pub const CMD_PING: u8 = 0x01;
pub const CMD_GET_INFO: u8 = 0x02;
pub const CMD_SET_MODE: u8 = 0x03;
pub const CMD_MARK_CONFIG_DIRTY: u8 = 0x04;
pub const CMD_KMK_CFG_CHUNK: u8 = 0x05;
pub const CMD_SOFT_REBOOT: u8 = 0x06;
pub const CMD_OLED_FRAME_FULL: u8 = 0x10;
pub const CMD_OLED_FRAME_PAGES: u8 = 0x11;
pub const CMD_OLED_BRIGHTNESS: u8 = 0x12;
pub const CMD_OLED_POWER: u8 = 0x13;
pub const CMD_OLED_FLIP: u8 = 0x14;
pub const CMD_RGB_SET_CONFIG: u8 = 0x20;
pub const CMD_RGB_SET_PIXELS: u8 = 0x21;

// Device -> Host opcodes
pub const EVT_PONG: u8 = 0x81;
pub const EVT_INFO: u8 = 0x82;
pub const EVT_KEY_DOWN: u8 = 0x90;
pub const EVT_KEY_UP: u8 = 0x91;
pub const EVT_ENC_ROTATE: u8 = 0x92;
pub const EVT_ENC_DOWN: u8 = 0x93;
pub const EVT_ENC_UP: u8 = 0x94;

pub const MODE_STANDALONE: u8 = 0;
pub const MODE_HOST: u8 = 1;

static CRC16: Crc<u16> = Crc::<u16>::new(&CRC_16_IBM_3740);

pub fn crc16_ccitt(data: &[u8]) -> u16 {
    CRC16.checksum(data)
}

pub fn encode_frame(cmd: u8, payload: &[u8]) -> Vec<u8> {
    let plen = payload.len();
    let mut body = Vec::with_capacity(3 + plen);
    body.push(cmd);
    body.push((plen & 0xFF) as u8);
    body.push(((plen >> 8) & 0xFF) as u8);
    body.extend_from_slice(payload);
    let crc = crc16_ccitt(&body);

    let mut frame = Vec::with_capacity(2 + body.len() + 2);
    frame.push(SYNC0);
    frame.push(SYNC1);
    frame.extend_from_slice(&body);
    frame.push((crc & 0xFF) as u8);
    frame.push(((crc >> 8) & 0xFF) as u8);
    frame
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeviceInfo {
    pub proto_ver: u8,
    pub rows: u8,
    pub cols: u8,
    pub encoders: u8,
    pub oled_w: u16,
    pub oled_h: u16,
    pub led_count: u8,
    pub fw_major: u8,
    pub fw_minor: u8,
    pub name: String,
    pub port: Option<String>,
    pub is_virtual: bool,
}

impl DeviceInfo {
    pub fn virtual_default(led_count: u8) -> Self {
        Self {
            proto_ver: 1,
            rows: 3,
            cols: 3,
            encoders: 1,
            oled_w: OLED_WIDTH as u16,
            oled_h: OLED_HEIGHT as u16,
            led_count,
            fw_major: 1,
            fw_minor: 2,
            name: "LAKE Macropad 3x3 (Virtual)".to_string(),
            port: None,
            is_virtual: true,
        }
    }

    pub fn from_payload(payload: &[u8], port: Option<String>) -> Option<Self> {
        if payload.len() < 11 {
            return None;
        }
        let oled_w = u16::from_le_bytes([payload[4], payload[5]]);
        let oled_h = u16::from_le_bytes([payload[6], payload[7]]);
        let name = String::from_utf8_lossy(&payload[11..]).trim().to_string();
        Some(Self {
            proto_ver: payload[0],
            rows: payload[1],
            cols: payload[2],
            encoders: payload[3],
            oled_w,
            oled_h,
            led_count: payload[8],
            fw_major: payload[9],
            fw_minor: payload[10],
            name: if name.is_empty() {
                "LAKE Macropad 3x3".to_string()
            } else {
                name
            },
            port,
            is_virtual: false,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Rp2040StorageInfo {
    pub available: bool,
    pub mount_path: Option<String>,
    pub has_saved_state: bool,
    pub free_bytes: u64,
    pub total_bytes: u64,
    pub last_sync_ms: Option<i64>,
    pub assets_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceStatus {
    pub connected: bool,
    pub active_transport: String, // "usb_cdc" | "virtual"
    pub real_connected: bool,
    pub port_name: Option<String>,
    pub info: DeviceInfo,
    pub brightness: u8,
    pub sleeping: bool,
    pub flip: bool,
    pub circuitpy_mount: Option<String>,
    pub rp2040_storage: Rp2040StorageInfo,
}

#[derive(Debug, Clone)]
pub enum DeviceFrameEvent {
    Pong { mode: u8, uptime_ms: u32 },
    Info(DeviceInfo),
    KeyDown(u8),
    KeyUp(u8),
    EncoderRotate { index: u8, delta: i8 },
    EncoderDown(u8),
    EncoderUp(u8),
    Unknown { cmd: u8, payload: Vec<u8> },
}

#[derive(Debug, Clone)]
pub enum HardwareEvent {
    KeyDown(u8),
    KeyUp(u8),
    EncoderRotate { index: u8, delta: i8 },
    EncoderDown(u8),
    EncoderUp(u8),
    RealConnected(DeviceInfo),
    RealDisconnected,
}

#[derive(Default)]
pub struct FrameDecoder {
    buf: Vec<u8>,
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self {
            buf: Vec::with_capacity(2048),
        }
    }

    pub fn feed(&mut self, chunk: &[u8]) -> Vec<(u8, Vec<u8>)> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        loop {
            let sync_pos = self.buf.windows(2).position(|w| w[0] == SYNC0 && w[1] == SYNC1);
            match sync_pos {
                None => {
                    if self.buf.last() == Some(&SYNC0) {
                        self.buf.drain(..self.buf.len() - 1);
                    } else {
                        self.buf.clear();
                    }
                    break;
                }
                Some(pos) if pos > 0 => {
                    self.buf.drain(..pos);
                }
                Some(_) => {}
            }

            if self.buf.len() < 7 {
                break;
            }
            let cmd = self.buf[2];
            let plen = (self.buf[3] as usize) | ((self.buf[4] as usize) << 8);
            if plen > MAX_PAYLOAD {
                self.buf.drain(..1);
                continue;
            }
            let total = 2 + 3 + plen + 2;
            if self.buf.len() < total {
                break;
            }
            let body = &self.buf[2..5 + plen];
            let rx_crc = (self.buf[5 + plen] as u16) | ((self.buf[6 + plen] as u16) << 8);
            let calc_crc = crc16_ccitt(body);
            let payload = self.buf[5..5 + plen].to_vec();
            self.buf.drain(..total);
            if rx_crc == calc_crc {
                out.push((cmd, payload));
            }
        }
        out
    }
}

pub fn decode_device_event(cmd: u8, payload: Vec<u8>, port: Option<String>) -> DeviceFrameEvent {
    match cmd {
        EVT_PONG if payload.len() >= 5 => DeviceFrameEvent::Pong {
            mode: payload[0],
            uptime_ms: u32::from_le_bytes([payload[1], payload[2], payload[3], payload[4]]),
        },
        EVT_INFO => match DeviceInfo::from_payload(&payload, port) {
            Some(info) => DeviceFrameEvent::Info(info),
            None => DeviceFrameEvent::Unknown { cmd, payload },
        },
        EVT_KEY_DOWN if !payload.is_empty() => DeviceFrameEvent::KeyDown(payload[0]),
        EVT_KEY_UP if !payload.is_empty() => DeviceFrameEvent::KeyUp(payload[0]),
        EVT_ENC_ROTATE if payload.len() >= 2 => DeviceFrameEvent::EncoderRotate {
            index: payload[0],
            delta: payload[1] as i8,
        },
        EVT_ENC_DOWN if !payload.is_empty() => DeviceFrameEvent::EncoderDown(payload[0]),
        EVT_ENC_UP if !payload.is_empty() => DeviceFrameEvent::EncoderUp(payload[0]),
        _ => DeviceFrameEvent::Unknown { cmd, payload },
    }
}
