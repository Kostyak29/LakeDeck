use crate::hardware::protocol::{
    decode_device_event, encode_frame, DeviceFrameEvent, DeviceInfo, FrameDecoder, HardwareEvent,
    CMD_GET_INFO, CMD_KMK_CFG_CHUNK, CMD_MARK_CONFIG_DIRTY, CMD_OLED_BRIGHTNESS, CMD_OLED_FLIP,
    CMD_OLED_FRAME_FULL, CMD_OLED_FRAME_PAGES, CMD_OLED_POWER, CMD_PING, CMD_RGB_SET_CONFIG,
    CMD_RGB_SET_PIXELS, CMD_SET_MODE, CMD_SOFT_REBOOT, MODE_HOST, MODE_STANDALONE,
    OLED_FRAME_BYTES, OLED_PAGES, OLED_WIDTH,
};
use crate::hardware::transport::{DeviceTransport, TransportCommand};
use crate::state::models::RgbConfig;
use anyhow::{anyhow, Result};
use serialport::{SerialPort, SerialPortType};
use std::io::{ErrorKind, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

pub const RP2040_VID: u16 = 0x2E8A;
pub const ADAFRUIT_VID: u16 = 0x239A;

pub fn list_candidate_ports() -> Vec<String> {
    serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .map(|p| p.port_name)
        .filter(|n| {
            #[cfg(target_os = "macos")]
            {
                !n.starts_with("/dev/tty.")
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = n;
                true
            }
        })
        .collect()
}

pub struct SerialCdcTransport {
    cmd_tx: Sender<TransportCommand>,
    connected: Arc<AtomicBool>,
    info: Arc<Mutex<Option<DeviceInfo>>>,
    port_override: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    force_reconnect: Arc<AtomicBool>,
    last_pong_seq: Arc<AtomicU64>,
}

struct WorkerState {
    connected: Arc<AtomicBool>,
    info: Arc<Mutex<Option<DeviceInfo>>>,
    port_override: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    force_reconnect: Arc<AtomicBool>,
    last_pong_seq: Arc<AtomicU64>,
}

impl SerialCdcTransport {
    pub fn start(
        event_tx: broadcast::Sender<HardwareEvent>,
        initial_port_override: Option<String>,
    ) -> Self {
        Self::start_with_paused(event_tx, initial_port_override, false)
    }

    pub fn start_with_paused(
        event_tx: broadcast::Sender<HardwareEvent>,
        initial_port_override: Option<String>,
        initially_paused: bool,
    ) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<TransportCommand>();
        let connected = Arc::new(AtomicBool::new(false));
        let info = Arc::new(Mutex::new(None));
        let port_override = Arc::new(Mutex::new(initial_port_override));
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(initially_paused));
        let force_reconnect = Arc::new(AtomicBool::new(false));
        let last_pong_seq = Arc::new(AtomicU64::new(0));

        let worker_state = WorkerState {
            connected: connected.clone(),
            info: info.clone(),
            port_override: port_override.clone(),
            stop: stop.clone(),
            paused: paused.clone(),
            force_reconnect: force_reconnect.clone(),
            last_pong_seq: last_pong_seq.clone(),
        };

        thread::Builder::new()
            .name("lake-serial-cdc".to_string())
            .spawn(move || {
                worker_loop(cmd_rx, event_tx, worker_state);
            })
            .expect("spawn serial worker thread");

        Self {
            cmd_tx,
            connected,
            info,
            port_override,
            stop,
            paused,
            force_reconnect,
            last_pong_seq,
        }
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
    }

    pub fn current_info(&self) -> Option<DeviceInfo> {
        self.info.lock().unwrap().clone()
    }

    pub fn set_port_override(&self, port: Option<String>) {
        *self.port_override.lock().unwrap() = port;
    }

    pub fn last_pong_seq(&self) -> u64 {
        self.last_pong_seq.load(Ordering::SeqCst)
    }

    pub fn request_reconnect(&self) {
        self.force_reconnect.store(true, Ordering::SeqCst);
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Drop for SerialCdcTransport {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl DeviceTransport for SerialCdcTransport {
    fn kind(&self) -> &'static str {
        "usb_cdc"
    }

    fn is_connected(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }

    fn send(&self, cmd: TransportCommand) -> Result<()> {
        if !self.is_connected() {
            return Err(anyhow!("Serial device is not connected"));
        }
        self.cmd_tx
            .send(cmd)
            .map_err(|_| anyhow!("Serial worker channel closed"))
    }
}

fn split_port_num(name: &str) -> (&str, Option<u64>) {
    let trimmed = name.trim();
    let idx = trimmed
        .rfind(|c: char| !c.is_ascii_digit())
        .map(|i| i + 1)
        .unwrap_or(0);
    if idx < trimmed.len() {
        if let Ok(n) = trimmed[idx..].parse::<u64>() {
            return (&trimmed[..idx], Some(n));
        }
    }
    (trimmed, None)
}

pub fn natural_port_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (pa, na) = split_port_num(a);
    let (pb, nb) = split_port_num(b);
    if pa.eq_ignore_ascii_case(pb) {
        if let (Some(x), Some(y)) = (na, nb) {
            return x.cmp(&y).then_with(|| a.cmp(b));
        }
    }
    a.cmp(b)
}

fn candidate_ports_prioritized(override_port: Option<&str>) -> Vec<String> {
    if let Some(p) = override_port {
        if !p.trim().is_empty() {
            return vec![p.to_string()];
        }
    }
    let Ok(ports) = serialport::available_ports() else {
        return Vec::new();
    };
    let mut ranked: Vec<(u8, String, String)> = Vec::new(); // (rank, serial_or_empty, port_name)
    for p in ports {
        let name = p.port_name.clone();
        #[cfg(target_os = "macos")]
        if name.starts_with("/dev/tty.") {
            // Always prefer non-blocking /dev/cu.* callout device on macOS
            continue;
        }
        if let SerialPortType::UsbPort(usb) = p.port_type {
            let prod = usb.product.unwrap_or_default().to_lowercase();
            let mfg = usb.manufacturer.unwrap_or_default().to_lowercase();
            let sn = usb.serial_number.unwrap_or_default();
            let is_lake = prod.contains("lake") || mfg.contains("lake");
            let is_rp = usb.vid == RP2040_VID || usb.vid == ADAFRUIT_VID;
            if is_lake {
                ranked.push((0, sn, name));
            } else if is_rp {
                ranked.push((1, sn, name));
            }
        }
    }
    // When CircuitPython exposes two ports sharing one serial number (console + data), keep only the data port (higher numbered on macOS/Linux/Windows, using natural order so COM10 > COM9)
    let mut by_serial: std::collections::HashMap<String, (u8, String)> =
        std::collections::HashMap::new();
    let mut unkeyed: Vec<(u8, String)> = Vec::new();
    for (rank, sn, name) in ranked {
        if sn.is_empty() {
            unkeyed.push((rank, name));
        } else {
            by_serial
                .entry(sn)
                .and_modify(|cur| {
                    if rank < cur.0
                        || (rank == cur.0
                            && natural_port_cmp(&name, &cur.1) == std::cmp::Ordering::Greater)
                    {
                        *cur = (rank, name.clone());
                    }
                })
                .or_insert((rank, name));
        }
    }
    let mut out: Vec<(u8, String)> = by_serial.into_values().chain(unkeyed).collect();
    out.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| natural_port_cmp(&b.1, &a.1)));
    out.into_iter().map(|(_, n)| n).collect()
}

fn probe_port(port_name: &str) -> Option<(Box<dyn SerialPort>, DeviceInfo)> {
    let mut port = serialport::new(port_name, 115_200)
        .timeout(Duration::from_millis(80))
        .open()
        .ok()?;
    let _ = port.write_data_terminal_ready(true);
    let _ = port.write_all(&encode_frame(CMD_GET_INFO, &[]));
    let _ = port.flush();

    let mut decoder = FrameDecoder::new();
    let mut buf = [0u8; 256];
    let deadline = Instant::now() + Duration::from_millis(320);
    while Instant::now() < deadline {
        match port.read(&mut buf) {
            Ok(n) if n > 0 => {
                for (cmd, payload) in decoder.feed(&buf[..n]) {
                    if let DeviceFrameEvent::Info(info) =
                        decode_device_event(cmd, payload, Some(port_name.to_string()))
                    {
                        return Some((port, info));
                    }
                }
            }
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::TimedOut => {}
            Err(_) => return None,
        }
    }
    None
}

enum PendingRgb {
    Config(RgbConfig),
    Pixels(Vec<[u8; 3]>),
}

pub fn coalesce_commands_to_wire(cmds: Vec<TransportCommand>) -> Vec<u8> {
    let mut wire = Vec::new();
    let mut oled_pages: [Option<[u8; OLED_WIDTH]>; OLED_PAGES] = [None; OLED_PAGES];
    let mut latest_brightness: Option<u8> = None;
    let mut latest_power: Option<bool> = None;
    let mut latest_flip: Option<bool> = None;
    let mut latest_rgb: Option<PendingRgb> = None;

    for cmd in cmds {
        match cmd {
            TransportCommand::SetMode(mode) => {
                if mode == MODE_STANDALONE {
                    oled_pages = [None; OLED_PAGES];
                    latest_brightness = None;
                    latest_power = None;
                    latest_flip = None;
                }
                wire.extend_from_slice(&encode_frame(CMD_SET_MODE, &[mode]));
            }
            TransportCommand::MarkConfigDirty => {
                wire.extend_from_slice(&encode_frame(CMD_MARK_CONFIG_DIRTY, &[]));
            }
            TransportCommand::KmkConfigChunk { seq, total, data } => {
                let mut payload = Vec::with_capacity(2 + data.len());
                payload.push(seq);
                payload.push(total);
                payload.extend_from_slice(&data);
                wire.extend_from_slice(&encode_frame(CMD_KMK_CFG_CHUNK, &payload));
            }
            TransportCommand::SoftReboot => {
                oled_pages = [None; OLED_PAGES];
                latest_brightness = None;
                latest_power = None;
                latest_flip = None;
                wire.extend_from_slice(&encode_frame(CMD_SOFT_REBOOT, &[]));
            }
            TransportCommand::OledFrameFull(buf) => {
                if buf.len() == OLED_FRAME_BYTES {
                    for (p, slot) in oled_pages.iter_mut().enumerate() {
                        let start = p * OLED_WIDTH;
                        let mut page = [0u8; OLED_WIDTH];
                        page.copy_from_slice(&buf[start..start + OLED_WIDTH]);
                        *slot = Some(page);
                    }
                }
            }
            TransportCommand::OledFramePages { page_mask, data } => {
                let mut offset = 0usize;
                for (p, slot) in oled_pages.iter_mut().enumerate() {
                    if (page_mask & (1 << p)) != 0 {
                        if offset + OLED_WIDTH <= data.len() {
                            let mut page = [0u8; OLED_WIDTH];
                            page.copy_from_slice(&data[offset..offset + OLED_WIDTH]);
                            *slot = Some(page);
                        }
                        offset += OLED_WIDTH;
                    }
                }
            }
            TransportCommand::OledBrightness(b) => latest_brightness = Some(b),
            TransportCommand::OledPower(on) => latest_power = Some(on),
            TransportCommand::OledFlip(flip) => latest_flip = Some(flip),
            TransportCommand::RgbConfig(cfg) => latest_rgb = Some(PendingRgb::Config(cfg)),
            TransportCommand::RgbPixels(pixels) => latest_rgb = Some(PendingRgb::Pixels(pixels)),
        }
    }

    if let Some(flip) = latest_flip {
        wire.extend_from_slice(&encode_frame(CMD_OLED_FLIP, &[u8::from(flip)]));
    }
    if let Some(b) = latest_brightness {
        wire.extend_from_slice(&encode_frame(CMD_OLED_BRIGHTNESS, &[b]));
    }
    if let Some(on) = latest_power {
        wire.extend_from_slice(&encode_frame(CMD_OLED_POWER, &[u8::from(on)]));
    }

    let page_count = oled_pages.iter().filter(|p| p.is_some()).count();
    if page_count == OLED_PAGES {
        let mut full = Vec::with_capacity(OLED_FRAME_BYTES);
        for page in oled_pages.iter().flatten() {
            full.extend_from_slice(page);
        }
        wire.extend_from_slice(&encode_frame(CMD_OLED_FRAME_FULL, &full));
    } else if page_count > 0 {
        let mut mask = 0u8;
        let mut payload = Vec::with_capacity(1 + page_count * OLED_WIDTH);
        payload.push(0);
        for (p, page_opt) in oled_pages.iter().enumerate() {
            if let Some(page) = page_opt {
                mask |= 1 << p;
                payload.extend_from_slice(page);
            }
        }
        payload[0] = mask;
        wire.extend_from_slice(&encode_frame(CMD_OLED_FRAME_PAGES, &payload));
    }

    if let Some(rgb) = latest_rgb {
        match rgb {
            PendingRgb::Config(cfg) => {
                wire.extend_from_slice(&encode_frame(CMD_RGB_SET_CONFIG, &cfg.to_wire_payload()));
            }
            PendingRgb::Pixels(pixels) => {
                let count = pixels.len().min(64) as u8;
                let mut payload = Vec::with_capacity(1 + count as usize * 3);
                payload.push(count);
                for p in pixels.iter().take(count as usize) {
                    payload.extend_from_slice(p);
                }
                wire.extend_from_slice(&encode_frame(CMD_RGB_SET_PIXELS, &payload));
            }
        }
    }

    wire
}

/// Find the CircuitPython REPL console CDC port (lower-numbered sibling of the data port)
/// and send Ctrl-C Ctrl-C + Ctrl-D to break out of hung Python loops and soft-reboot the RP2040.
pub fn find_console_ports(data_port_hint: Option<&str>) -> Vec<String> {
    let Ok(ports) = serialport::available_ports() else {
        return Vec::new();
    };
    let mut ranked: Vec<(u8, String, String)> = Vec::new();
    for p in ports {
        let name = p.port_name.clone();
        #[cfg(target_os = "macos")]
        if name.starts_with("/dev/tty.") {
            continue;
        }
        if data_port_hint.is_some_and(|dp| dp.eq_ignore_ascii_case(&name)) {
            continue;
        }
        if let SerialPortType::UsbPort(usb) = p.port_type {
            let prod = usb.product.unwrap_or_default().to_lowercase();
            let mfg = usb.manufacturer.unwrap_or_default().to_lowercase();
            let sn = usb.serial_number.unwrap_or_default();
            let is_lake = prod.contains("lake") || mfg.contains("lake");
            let is_rp = usb.vid == RP2040_VID || usb.vid == ADAFRUIT_VID;
            if is_lake {
                ranked.push((0, sn, name));
            } else if is_rp {
                ranked.push((1, sn, name));
            }
        }
    }
    let mut by_serial: std::collections::HashMap<String, (u8, String)> =
        std::collections::HashMap::new();
    let mut unkeyed: Vec<(u8, String)> = Vec::new();
    for (rank, sn, name) in ranked {
        if sn.is_empty() {
            unkeyed.push((rank, name));
        } else {
            // Keep the LOWER-numbered port for each serial number (REPL console)
            by_serial
                .entry(sn)
                .and_modify(|cur| {
                    if rank < cur.0
                        || (rank == cur.0
                            && natural_port_cmp(&name, &cur.1) == std::cmp::Ordering::Less)
                    {
                        *cur = (rank, name.clone());
                    }
                })
                .or_insert((rank, name));
        }
    }
    let mut out: Vec<(u8, String)> = by_serial.into_values().chain(unkeyed).collect();
    out.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| natural_port_cmp(&a.1, &b.1)));
    out.into_iter().map(|(_, n)| n).collect()
}

pub fn reboot_via_console_port(data_port_hint: Option<&str>) -> Result<String> {
    let candidates = find_console_ports(data_port_hint);
    if candidates.is_empty() {
        return Err(anyhow!(
            "REPL console port not found. Unplug and replug USB-C cable."
        ));
    }
    let mut last_err = None;
    for port_name in candidates {
        match serialport::new(&port_name, 115_200)
            .timeout(Duration::from_millis(120))
            .open()
        {
            Ok(mut port) => {
                let _ = port.write_data_terminal_ready(true);
                port.write_all(b"\x03\x03")?;
                let _ = port.flush();
                thread::sleep(Duration::from_millis(180));
                port.write_all(b"\x04")?;
                let _ = port.flush();
                thread::sleep(Duration::from_millis(80));
                return Ok(port_name);
            }
            Err(e) => {
                last_err = Some(anyhow!("{port_name}: {e}"));
            }
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow!("Failed to open REPL console port")))
}

fn worker_loop(
    cmd_rx: Receiver<TransportCommand>,
    event_tx: broadcast::Sender<HardwareEvent>,
    st: WorkerState,
) {
    let WorkerState {
        connected,
        info: info_store,
        port_override,
        stop,
        paused,
        force_reconnect,
        last_pong_seq,
    } = st;
    while !stop.load(Ordering::SeqCst) {
        if paused.load(Ordering::SeqCst) {
            while cmd_rx.try_recv().is_ok() {}
            thread::sleep(Duration::from_millis(200));
            continue;
        }
        let ov = port_override.lock().unwrap().clone();
        let ports = candidate_ports_prioritized(ov.as_deref());
        let mut attached = None;
        for p in ports {
            if let Some(res) = probe_port(&p) {
                attached = Some(res);
                break;
            }
        }

        let Some((mut port, dev_info)) = attached else {
            // Drain stale commands while disconnected
            while cmd_rx.try_recv().is_ok() {}
            thread::sleep(Duration::from_millis(1500));
            continue;
        };

        let port_name = dev_info.port.clone();
        tracing::info!("LakeDeck connected on {:?}", port_name);
        let _ = port.write_all(&encode_frame(CMD_SET_MODE, &[MODE_HOST]));
        let _ = port.set_timeout(Duration::from_millis(2));

        *info_store.lock().unwrap() = Some(dev_info.clone());
        connected.store(true, Ordering::SeqCst);
        let _ = event_tx.send(HardwareEvent::RealConnected(dev_info));

        let mut decoder = FrameDecoder::new();
        let mut rx_buf = [0u8; 512];
        let mut pending_cmds = Vec::with_capacity(32);
        let mut last_ping = Instant::now();
        let mut alive = true;

        while alive && !stop.load(Ordering::SeqCst) {
            if force_reconnect.swap(false, Ordering::SeqCst) {
                tracing::info!("Reconnect requested for {:?}", port_name);
                break;
            }
            // Drain ALL pending outgoing commands and coalesce stale OLED/RGB/brightness frames
            pending_cmds.clear();
            loop {
                match cmd_rx.try_recv() {
                    Ok(cmd) => pending_cmds.push(cmd),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        alive = false;
                        break;
                    }
                }
            }
            if !alive {
                break;
            }
            if !pending_cmds.is_empty() {
                let wire = coalesce_commands_to_wire(std::mem::take(&mut pending_cmds));
                if !wire.is_empty() {
                    if let Err(e) = port.write_all(&wire) {
                        tracing::warn!("Serial write error: {e}");
                        break;
                    }
                }
            }

            // Heartbeat PING every 2s to keep firmware in HOST mode (no tcdrain stall)
            if last_ping.elapsed() >= Duration::from_secs(2) {
                if port.write_all(&encode_frame(CMD_PING, &[])).is_err() {
                    break;
                }
                last_ping = Instant::now();
            }

            // Read incoming hardware events
            match port.read(&mut rx_buf) {
                Ok(n) if n > 0 => {
                    for (cmd, payload) in decoder.feed(&rx_buf[..n]) {
                        match decode_device_event(cmd, payload, port_name.clone()) {
                            DeviceFrameEvent::KeyDown(k) => {
                                let _ = event_tx.send(HardwareEvent::KeyDown(k));
                            }
                            DeviceFrameEvent::KeyUp(k) => {
                                let _ = event_tx.send(HardwareEvent::KeyUp(k));
                            }
                            DeviceFrameEvent::EncoderRotate { index, delta } => {
                                let _ = event_tx.send(HardwareEvent::EncoderRotate { index, delta });
                            }
                            DeviceFrameEvent::EncoderDown(idx) => {
                                let _ = event_tx.send(HardwareEvent::EncoderDown(idx));
                            }
                            DeviceFrameEvent::EncoderUp(idx) => {
                                let _ = event_tx.send(HardwareEvent::EncoderUp(idx));
                            }
                            DeviceFrameEvent::Pong { mode, .. } => {
                                last_pong_seq.fetch_add(1, Ordering::SeqCst);
                                // If RP2040 rebooted without dropping USB CDC it comes back in STANDALONE mode:
                                // force reconnect so host re-enters HOST mode and restores OLED + RGB automatically.
                                if mode == MODE_STANDALONE {
                                    tracing::info!("RP2040 reported STANDALONE mode — reconnecting to restore HOST state");
                                    alive = false;
                                }
                            }
                            DeviceFrameEvent::Info(_) | DeviceFrameEvent::Unknown { .. } => {}
                        }
                    }
                }
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::TimedOut => {}
                Err(e) => {
                    tracing::warn!("Serial read error (hot-plug disconnect): {e}");
                    alive = false;
                }
            }
        }

        // Clean disconnect & notify host for auto-reconnect
        connected.store(false, Ordering::SeqCst);
        *info_store.lock().unwrap() = None;
        let _ = event_tx.send(HardwareEvent::RealDisconnected);
        tracing::info!("LakeDeck disconnected; polling for reconnect");
        drop(port);
        thread::sleep(Duration::from_millis(800));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Ordering;

    #[test]
    fn natural_port_cmp_handles_com10_vs_com9() {
        assert_eq!(natural_port_cmp("COM10", "COM9"), Ordering::Greater);
        assert_eq!(natural_port_cmp("COM9", "COM10"), Ordering::Less);
        assert_eq!(natural_port_cmp("COM3", "COM3"), Ordering::Equal);
        assert_eq!(
            natural_port_cmp("/dev/cu.usbmodem10", "/dev/cu.usbmodem9"),
            Ordering::Greater
        );
    }
}
