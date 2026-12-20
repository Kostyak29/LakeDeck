# ==============================================================================
# LAKE Macropad 3x3 — Dual-Mode Host Protocol v1 (USB CDC Data + KMK Fallback)
# ==============================================================================
# Packet frame: [0xAA, 0x55, cmd: u8, len_lo: u8, len_hi: u8, payload, crc_lo, crc_hi]
# CRC-16/CCITT-FALSE (poly 0x1021, init 0xFFFF) over [cmd, len_lo, len_hi, payload...]
# ==============================================================================
import json
import struct
import time
import board
import busio

try:
    import displayio
except Exception:
    displayio = None

try:
    import usb_cdc
except Exception:
    usb_cdc = None

try:
    import supervisor
except Exception:
    supervisor = None

from kmk.modules import Module
from kmk.extensions.RGB import AnimationModes
from lake_rgb import RgbFxEngine

SYNC0 = 0xAA
SYNC1 = 0x55
MAX_PAYLOAD = 1200

# Host -> Device
CMD_PING = 0x01
CMD_GET_INFO = 0x02
CMD_SET_MODE = 0x03
CMD_MARK_CONFIG_DIRTY = 0x04
CMD_KMK_CFG_CHUNK = 0x05
CMD_SOFT_REBOOT = 0x06
CMD_OLED_FRAME_FULL = 0x10
CMD_OLED_FRAME_PAGES = 0x11
CMD_OLED_BRIGHTNESS = 0x12
CMD_OLED_POWER = 0x13
CMD_OLED_FLIP = 0x14
CMD_RGB_SET_CONFIG = 0x20
CMD_RGB_SET_PIXELS = 0x21

# Device -> Host
EVT_PONG = 0x81
EVT_INFO = 0x82
EVT_KEY_DOWN = 0x90
EVT_KEY_UP = 0x91
EVT_ENC_ROTATE = 0x92
EVT_ENC_DOWN = 0x93
EVT_ENC_UP = 0x94

MODE_STANDALONE = 0
MODE_HOST = 1

HEARTBEAT_TIMEOUT_S = 12.0
VAL_LIMIT = 220  # USB 500mA safety cap (~86%) for WS2812B ring without R1/C1
OLED_ADDR = 0x3C
DEVICE_NAME = b"LAKE Macropad 3x3"
FW_MAJOR = 1
FW_MINOR = 2

# Standard SSD1315/SSD1306 128x64 initialization sequence (page addressing mode)
_SSD1315_INIT = (
    0xAE,        # Display OFF
    0xD5, 0x80,  # Clock divide ratio / oscillator frequency
    0xA8, 0x3F,  # Multiplex ratio = 64
    0xD3, 0x00,  # Display offset = 0
    0x40,        # Display start line = 0
    0x8D, 0x14,  # Charge pump ON
    0x20, 0x02,  # Memory addressing mode = Page Addressing (0x02)
    0xA1,        # Segment re-map (col 127 -> SEG0)
    0xC8,        # COM output scan direction (remapped)
    0xDA, 0x12,  # COM pins hardware config
    0x81, 0xCF,  # Contrast
    0xD9, 0xF1,  # Pre-charge period
    0xDB, 0x40,  # VCOMH deselect level
    0xA4,        # Entire display ON follows RAM
    0xA6,        # Normal (non-inverted) display
    0xAF,        # Display ON
)


def _build_crc16_table():
    tbl = []
    for i in range(256):
        c = i << 8
        for _ in range(8):
            if c & 0x8000:
                c = ((c << 1) ^ 0x1021) & 0xFFFF
            else:
                c = (c << 1) & 0xFFFF
        tbl.append(c)
    return tuple(tbl)


_CRC16_TBL = _build_crc16_table()
_SYNC_BYTES = bytes((SYNC0, SYNC1))


def crc16_ccitt(data):
    crc = 0xFFFF
    tbl = _CRC16_TBL
    for b in data:
        crc = ((crc << 8) & 0xFFFF) ^ tbl[((crc >> 8) ^ b) & 0xFF]
    return crc


def encode_frame(cmd, payload=b""):
    plen = len(payload)
    header = bytes([cmd, plen & 0xFF, (plen >> 8) & 0xFF])
    body = header + payload
    crc = crc16_ccitt(body)
    return bytes([SYNC0, SYNC1]) + body + bytes([crc & 0xFF, (crc >> 8) & 0xFF])


class _FrameParser:
    def __init__(self):
        self.buf = bytearray()

    def feed(self, chunk):
        self.buf.extend(chunk)
        buf = self.buf
        blen = len(buf)
        mv = memoryview(buf)
        pos = 0
        frames = []
        while pos < blen:
            idx = buf.find(_SYNC_BYTES, pos)
            if idx < 0:
                pos = blen - 1 if buf[blen - 1] == SYNC0 else blen
                break
            pos = idx
            if blen - pos < 7:
                break
            cmd = buf[pos + 2]
            plen = buf[pos + 3] | (buf[pos + 4] << 8)
            if plen > MAX_PAYLOAD:
                pos += 1
                continue
            total = 7 + plen
            if blen - pos < total:
                break
            body_end = pos + 5 + plen
            rx_crc = buf[body_end] | (buf[body_end + 1] << 8)
            if crc16_ccitt(mv[pos + 2 : body_end]) == rx_crc:
                frames.append((cmd, bytes(mv[pos + 5 : body_end])))
            pos += total
        if pos > 0:
            self.buf = bytearray(mv[pos:]) if pos < blen else bytearray()
        return frames


class LakeHostModule(Module):
    def __init__(self, rgb=None, encoder_handler=None, display=None, led_count=24, oled_addr=OLED_ADDR, apply_cfg_fn=None):
        self.rgb = rgb
        self.encoder_handler = encoder_handler
        self.display = display
        self.led_count = led_count
        self.oled_addr = oled_addr
        self.apply_cfg_fn = apply_cfg_fn
        self.mode = MODE_STANDALONE
        self.last_rx = 0.0
        self.boot_time = time.monotonic()
        self.parser = _FrameParser()
        self.serial = usb_cdc.data if (usb_cdc is not None and usb_cdc.data is not None) else None
        self.raw_i2c = None
        self._oled_ready = False
        self.config_dirty = False
        self._cfg_chunks = {}
        self._orig_enc_move = None
        self._orig_enc_btn = None
        self._last_enc_press_ts = 0.0
        self._enc_down_sent = False
        self._page_hdr = bytearray((0x00, 0xB0, 0x00, 0x10))
        self._page_pkt = bytearray(129)
        self._page_pkt[0] = 0x40
        self._cmd_pkt = bytearray(32)
        self._cmd_mv = memoryview(self._cmd_pkt)
        self.rgb_fx = RgbFxEngine(rgb, VAL_LIMIT)
        # Keep auto-reload permanently disabled so USB flash writes never restart the macropad
        if supervisor is not None and hasattr(supervisor, "runtime"):
            try:
                supervisor.runtime.autoreload = False
            except Exception:
                pass

    def _try_i2c_lock(self):
        if self.raw_i2c is None:
            return False
        t0 = time.monotonic()
        while not self.raw_i2c.try_lock():
            if time.monotonic() - t0 > 0.01:
                return False
        return True

    def _oled_cmd(self, cmds):
        if not self._try_i2c_lock():
            return False
        try:
            n = len(cmds)
            if 1 + n <= len(self._cmd_pkt):
                self._cmd_pkt[0] = 0x00
                for i in range(n):
                    self._cmd_pkt[1 + i] = cmds[i]
                self.raw_i2c.writeto(self.oled_addr, self._cmd_mv[: 1 + n])
            else:
                pkt = bytearray(1 + n)
                pkt[0] = 0x00
                pkt[1:] = cmds
                self.raw_i2c.writeto(self.oled_addr, pkt)
            return True
        except Exception:
            return False
        finally:
            self.raw_i2c.unlock()

    def _oled_write_pages_batch(self, pages_map):
        if not pages_map or not self._try_i2c_lock():
            return
        hdr = self._page_hdr
        pkt = self._page_pkt
        addr = self.oled_addr
        i2c = self.raw_i2c
        try:
            for p in sorted(pages_map):
                hdr[1] = 0xB0 + (p & 0x07)
                i2c.writeto(addr, hdr)
                pkt[1:] = pages_map[p]
                i2c.writeto(addr, pkt)
        except Exception:
            pass
        finally:
            i2c.unlock()

    def _acquire_raw_oled(self, keyboard):
        if self.raw_i2c is not None:
            return
        # Remove display extension so KMK stops calling before_matrix_scan -> dim() on released displayio
        if self.display is not None:
            try:
                if self.display in keyboard.extensions:
                    keyboard.extensions.remove(self.display)
            except Exception:
                pass
            try:
                if displayio is not None:
                    displayio.release_displays()
            except Exception:
                pass
            try:
                self.display.display.deinit()
            except Exception:
                pass
        for freq in (1000000, 400000):
            i2c = None
            try:
                i2c = busio.I2C(scl=board.GP1, sda=board.GP0, frequency=freq)
                self.raw_i2c = i2c
                if self._oled_cmd(_SSD1315_INIT):
                    self._oled_ready = True
                    return
            except Exception as e:
                print("Raw OLED acquire error at", freq, ":", e)
            if i2c is not None:
                try:
                    i2c.deinit()
                except Exception:
                    pass
            self.raw_i2c = None
            self._oled_ready = False

    def _release_raw_oled(self, keyboard):
        if self.raw_i2c is not None:
            try:
                self.raw_i2c.deinit()
            except Exception:
                pass
            self.raw_i2c = None
        self._oled_ready = False
        # Hand GP0/GP1 cleanly back to KMK Display / displayio
        if self.display is not None:
            try:
                new_i2c = busio.I2C(scl=board.GP1, sda=board.GP0, frequency=400000)
                self.display.display.i2c = new_i2c
                self.display.display.during_bootup(128, 64, 180 if self.display.flip else 0)
                self.display.prev_layer = None
                if self.display not in keyboard.extensions:
                    keyboard.extensions.append(self.display)
            except Exception as e:
                print("OLED restore error:", e)

    def _ensure_oled_ready(self, keyboard):
        if self.raw_i2c is None or not self._oled_ready:
            self._acquire_raw_oled(keyboard)

    def _send(self, cmd, payload=b""):
        if self.serial is None:
            return
        try:
            self.serial.write(encode_frame(cmd, payload))
        except Exception:
            pass

    def _set_mode(self, new_mode, keyboard):
        if new_mode == self.mode:
            return
        self.mode = new_mode
        if new_mode == MODE_HOST:
            self._acquire_raw_oled(keyboard)
        else:
            # Never call supervisor.reload() — standalone keymap/RGB/OLED are already live in RAM!
            self._release_raw_oled(keyboard)
            self.config_dirty = False

    def _rgb_show(self):
        self.rgb_fx.show()

    def apply_rgb_config(
        self,
        enabled,
        mode_idx,
        hue,
        sat,
        val,
        speed=3,
        flags=0,
        breathe_center_x10=14,
        effect_length=4,
        hue2=138,
        sat2=220,
    ):
        self.rgb_fx.apply(enabled, mode_idx, hue, sat, val, speed, flags, breathe_center_x10, effect_length, hue2, sat2)

    def apply_rgb_from_dict(self, r_cfg):
        self.rgb_fx.apply_dict(r_cfg)

    def _handle_command(self, cmd, payload, keyboard):
        self.last_rx = time.monotonic()

        if cmd == CMD_PING:
            uptime_ms = int((time.monotonic() - self.boot_time) * 1000) & 0xFFFFFFFF
            self._send(EVT_PONG, struct.pack("<BI", self.mode, uptime_ms))
            return

        if cmd == CMD_GET_INFO:
            info = struct.pack(
                "<BBBBHHBBB",
                1,          # proto_ver
                3,          # rows
                3,          # cols
                1,          # encoders
                128,        # oled_w
                64,         # oled_h
                self.led_count & 0xFF,
                FW_MAJOR,
                FW_MINOR,
            ) + DEVICE_NAME
            self._send(EVT_INFO, info)
            return

        if cmd == CMD_SET_MODE and len(payload) >= 1:
            target = MODE_HOST if payload[0] == MODE_HOST else MODE_STANDALONE
            self._set_mode(target, keyboard)
            return

        if cmd == CMD_MARK_CONFIG_DIRTY:
            self.config_dirty = True
            return

        if cmd == CMD_SOFT_REBOOT:
            uptime_ms = int((time.monotonic() - self.boot_time) * 1000) & 0xFFFFFFFF
            self._send(EVT_PONG, struct.pack("<BI", self.mode, uptime_ms))
            time.sleep(0.05)
            if supervisor is not None and hasattr(supervisor, "reload"):
                supervisor.reload()
            return

        if cmd == CMD_KMK_CFG_CHUNK and len(payload) >= 2:
            seq = payload[0]
            total = payload[1]
            data = payload[2:]
            if seq == 0:
                self._cfg_chunks = {}
            self._cfg_chunks[seq] = data
            if total > 0 and len(self._cfg_chunks) >= total:
                try:
                    assembled = b"".join(self._cfg_chunks[i] for i in range(total))
                    self._cfg_chunks = {}
                    new_cfg = json.loads(assembled.decode("utf-8"))
                    if self.apply_cfg_fn is not None:
                        self.apply_cfg_fn(new_cfg)
                except Exception as e:
                    print("KMK live cfg error:", e)
                    self._cfg_chunks = {}
            return

        if cmd == CMD_OLED_FRAME_FULL and len(payload) == 1024:
            self._ensure_oled_ready(keyboard)
            pages = {p: payload[p * 128 : (p + 1) * 128] for p in range(8)}
            self._oled_write_pages_batch(pages)
            return

        if cmd == CMD_OLED_FRAME_PAGES and len(payload) >= 1:
            self._ensure_oled_ready(keyboard)
            mask = payload[0]
            offset = 1
            pages = {}
            for p in range(8):
                if mask & (1 << p):
                    if offset + 128 <= len(payload):
                        pages[p] = payload[offset : offset + 128]
                    offset += 128
            self._oled_write_pages_batch(pages)
            return

        if cmd == CMD_OLED_BRIGHTNESS and len(payload) >= 1:
            self._ensure_oled_ready(keyboard)
            self._oled_cmd([0x81, payload[0] & 0xFF])
            return

        if cmd == CMD_OLED_POWER and len(payload) >= 1:
            self._ensure_oled_ready(keyboard)
            self._oled_cmd([0xAF if payload[0] else 0xAE])
            return

        if cmd == CMD_OLED_FLIP and len(payload) >= 1:
            self._ensure_oled_ready(keyboard)
            if payload[0]:
                self._oled_cmd([0xA0, 0xC0])
            else:
                self._oled_cmd([0xA1, 0xC8])
            return

        if cmd == CMD_RGB_SET_CONFIG and len(payload) >= 5 and self.rgb is not None:
            enabled, mode_idx, hue, sat, val = payload[0], payload[1], payload[2], payload[3], payload[4]
            if len(payload) >= 11:
                speed = payload[5]
                flags = payload[6]
                bc_x10 = payload[7]
                eff_len = payload[8]
                hue2 = payload[9]
                sat2 = payload[10]
            else:
                speed, flags, bc_x10, eff_len, hue2, sat2 = 3, 0, 14, 4, 138, 220
            self.apply_rgb_config(
                enabled != 0,
                mode_idx,
                hue,
                sat,
                val,
                speed=speed,
                flags=flags,
                breathe_center_x10=bc_x10,
                effect_length=eff_len,
                hue2=hue2,
                sat2=sat2,
            )
            return

        if cmd == CMD_RGB_SET_PIXELS and len(payload) >= 1 and self.rgb is not None:
            count = payload[0]
            scale = VAL_LIMIT / 255.0
            try:
                self.rgb.animation_mode = AnimationModes.OFF
                for i in range(min(count, self.led_count)):
                    off = 1 + i * 3
                    if off + 2 < len(payload):
                        r = int(payload[off] * scale)
                        g = int(payload[off + 1] * scale)
                        b = int(payload[off + 2] * scale)
                        self.rgb.set_rgb((r, g, b), i)
                self._rgb_show()
            except Exception:
                pass

    def during_bootup(self, keyboard):
        # Hook encoder events so we intercept rotations/presses cleanly in HOST mode
        if self.encoder_handler is not None:
            self._orig_enc_move = self.encoder_handler.on_move_do
            self._orig_enc_btn = self.encoder_handler.on_button_do
            mod = self

            def hooked_move(kb, encoder_id, state):
                if mod.mode == MODE_HOST:
                    direction = state.get("direction", 0)
                    if direction != 0:
                        delta = 1 if direction > 0 else -1
                        mod._send(EVT_ENC_ROTATE, struct.pack("<Bb", encoder_id & 0xFF, delta))
                    return
                if mod._orig_enc_move:
                    mod._orig_enc_move(kb, encoder_id, state)

            def hooked_button(kb, encoder_id, state):
                if mod.mode == MODE_HOST:
                    is_pressed = bool(state.get("is_pressed", False))
                    if is_pressed:
                        now = time.monotonic()
                        if (now - mod._last_enc_press_ts) < 0.06:
                            return
                        mod._last_enc_press_ts = now
                        mod._enc_down_sent = True
                        mod._send(EVT_ENC_DOWN, bytes([encoder_id & 0xFF]))
                    elif mod._enc_down_sent:
                        mod._enc_down_sent = False
                        mod._send(EVT_ENC_UP, bytes([encoder_id & 0xFF]))
                    return
                if mod._orig_enc_btn:
                    mod._orig_enc_btn(kb, encoder_id, state)

            self.encoder_handler.on_move_do = hooked_move
            self.encoder_handler.on_button_do = hooked_button

    def before_matrix_scan(self, keyboard):
        self.rgb_fx.poll_flash()

        if self.serial is None:
            return
        try:
            frames = []
            read_total = 0
            for _ in range(4):
                avail = self.serial.in_waiting
                if not avail or avail <= 0:
                    break
                to_read = min(avail, 1280, 4096 - read_total)
                if to_read <= 0:
                    break
                chunk = self.serial.read(to_read)
                if not chunk:
                    break
                read_total += len(chunk)
                decoded = self.parser.feed(chunk)
                if decoded:
                    frames.extend(decoded)
                if read_total >= 4096:
                    break

            if frames:
                pending_pages = {}
                pending_brightness = None
                pending_power = None
                pending_flip = None
                pending_rgb = None
                for cmd, payload in frames:
                    self.last_rx = time.monotonic()
                    if cmd == CMD_OLED_FRAME_FULL and len(payload) == 1024:
                        for p in range(8):
                            pending_pages[p] = payload[p * 128 : (p + 1) * 128]
                    elif cmd == CMD_OLED_FRAME_PAGES and len(payload) >= 1:
                        mask = payload[0]
                        offset = 1
                        for p in range(8):
                            if mask & (1 << p):
                                if offset + 128 <= len(payload):
                                    pending_pages[p] = payload[offset : offset + 128]
                                offset += 128
                    elif cmd == CMD_OLED_BRIGHTNESS and len(payload) >= 1:
                        pending_brightness = payload[0] & 0xFF
                    elif cmd == CMD_OLED_POWER and len(payload) >= 1:
                        pending_power = payload[0]
                    elif cmd == CMD_OLED_FLIP and len(payload) >= 1:
                        pending_flip = payload[0]
                    elif cmd == CMD_RGB_SET_CONFIG and len(payload) >= 5:
                        pending_rgb = (CMD_RGB_SET_CONFIG, payload)
                    elif cmd == CMD_RGB_SET_PIXELS and len(payload) >= 1:
                        pending_rgb = (CMD_RGB_SET_PIXELS, payload)
                    elif cmd == CMD_SET_MODE and len(payload) >= 1:
                        target = MODE_HOST if payload[0] == MODE_HOST else MODE_STANDALONE
                        if target == MODE_STANDALONE:
                            pending_pages.clear()
                            pending_brightness = None
                            pending_power = None
                            pending_flip = None
                            pending_rgb = None
                        self._set_mode(target, keyboard)
                    else:
                        self._handle_command(cmd, payload, keyboard)

                if self.mode == MODE_HOST:
                    if pending_flip is not None:
                        self._handle_command(CMD_OLED_FLIP, bytes((pending_flip,)), keyboard)
                    if pending_brightness is not None:
                        self._handle_command(CMD_OLED_BRIGHTNESS, bytes((pending_brightness,)), keyboard)
                    if pending_power is not None:
                        self._handle_command(CMD_OLED_POWER, bytes((pending_power,)), keyboard)
                    if pending_pages:
                        self._ensure_oled_ready(keyboard)
                        self._oled_write_pages_batch(pending_pages)
                if pending_rgb is not None:
                    self._handle_command(pending_rgb[0], pending_rgb[1], keyboard)
        except Exception:
            pass

        if self.mode == MODE_HOST and (time.monotonic() - self.last_rx) > HEARTBEAT_TIMEOUT_S:
            self._set_mode(MODE_STANDALONE, keyboard)

    def after_matrix_scan(self, keyboard):
        return

    def process_key(self, keyboard, key, is_pressed, int_coord):
        if is_pressed:
            self.rgb_fx.trigger_flash()
        if self.mode == MODE_HOST and int_coord is not None and 0 <= int_coord < 9:
            self._send(EVT_KEY_DOWN if is_pressed else EVT_KEY_UP, bytes([int_coord]))
            return None  # Suppress standalone HID keycode while Host Mode is active
        return key

    def before_hid_send(self, keyboard):
        return

    def after_hid_send(self, keyboard):
        return

    def on_powersave_enable(self, keyboard):
        return

    def on_powersave_disable(self, keyboard):
        return

    def deinit(self, keyboard):
        if self.raw_i2c is not None:
            try:
                self.raw_i2c.deinit()
            except Exception:
                pass
            self.raw_i2c = None


# Compatibility alias
LakeHostExtension = LakeHostModule
