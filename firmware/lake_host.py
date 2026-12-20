# ==============================================================================
# LakeDeck — Dual-Mode Host Protocol v1 (USB CDC Data + KMK Fallback)
# ==============================================================================
# Packet frame: [0xAA, 0x55, cmd: u8, len_lo: u8, len_hi: u8, payload, crc_lo, crc_hi]
# CRC-16/CCITT-FALSE (poly 0x1021, init 0xFFFF) over [cmd, len_lo, len_hi, payload...]
# ==============================================================================
import array
import gc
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
DEVICE_NAME = b"LakeDeck"
FW_MAJOR = 1
FW_MINOR = 3

# Proven SSD1315/SSD1306 128x64 init sequence (matches lake_boot.py, keeps display OFF until GDDRAM cleared)
_SSD1315_INIT_OFF = (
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
)
_SSD1315_RESET_WIN = (
    0x2E,              # Deactivate scroll
    0x21, 0x00, 0x7F,  # Reset column range 0..127 (left by displayio horizontal mode)
    0x22, 0x00, 0x07,  # Reset page range 0..7
    0x20, 0x02,        # Page addressing mode
    0x40,              # Display start line = 0
)


def _build_crc16_table():
    tbl = array.array("H", (0 for _ in range(256)))
    for i in range(256):
        c = i << 8
        for _ in range(8):
            if c & 0x8000:
                c = ((c << 1) ^ 0x1021) & 0xFFFF
            else:
                c = (c << 1) & 0xFFFF
        tbl[i] = c
    return tbl


_CRC16_TBL = _build_crc16_table()
_SYNC_BYTES = bytes((SYNC0, SYNC1))


def crc16_ccitt(data, start=0, end=None):
    crc = 0xFFFF
    tbl = _CRC16_TBL
    if end is None:
        end = len(data)
    for i in range(start, end):
        crc = ((crc << 8) & 0xFFFF) ^ tbl[((crc >> 8) ^ data[i]) & 0xFF]
    return crc


def encode_frame(cmd, payload=b""):
    plen = len(payload)
    header = bytes([cmd, plen & 0xFF, (plen >> 8) & 0xFF])
    body = header + payload
    crc = crc16_ccitt(body)
    return bytes([SYNC0, SYNC1]) + body + bytes([crc & 0xFF, (crc >> 8) & 0xFF])


class _FrameParser:
    def __init__(self, cap=1408):
        self.buf = bytearray(cap)
        self._mv = memoryview(self.buf)
        self._cap = cap
        self._len = 0

    def feed_cb(self, chunk, clen, cb):
        buf = self.buf
        mv = self._mv
        blen = self._len
        if blen + clen > self._cap:
            if clen >= self._cap:
                off = clen - self._cap
                for i in range(self._cap):
                    buf[i] = chunk[off + i]
                blen = 0
                clen = 0
            else:
                blen = 0
        if clen > 0:
            if clen == len(chunk):
                mv[blen : blen + clen] = chunk
            else:
                for i in range(clen):
                    buf[blen + i] = chunk[i]
            blen += clen
        pos = 0
        tbl = _CRC16_TBL
        sync = _SYNC_BYTES
        max_p = MAX_PAYLOAD
        while pos < blen:
            idx = buf.find(sync, pos, blen)
            if idx < 0:
                pos = blen - 1 if buf[blen - 1] == SYNC0 else blen
                break
            pos = idx
            if blen - pos < 7:
                break
            cmd = buf[pos + 2]
            plen = buf[pos + 3] | (buf[pos + 4] << 8)
            if plen > max_p:
                pos += 1
                continue
            total = 7 + plen
            if blen - pos < total:
                break
            body_start = pos + 2
            body_end = pos + 5 + plen
            rx_crc = buf[body_end] | (buf[body_end + 1] << 8)
            crc = 0xFFFF
            for i in range(body_start, body_end):
                crc = ((crc << 8) & 0xFFFF) ^ tbl[((crc >> 8) ^ buf[i]) & 0xFF]
            if crc == rx_crc:
                cb(cmd, buf, pos + 5, body_end)
            pos += total
        if pos >= blen:
            self._len = 0
        elif pos > 0:
            rem = blen - pos
            for i in range(rem):
                buf[i] = buf[pos + i]
            self._len = rem
        else:
            self._len = blen

    def feed(self, chunk):
        out = []
        def _collect(cmd, buf, s, e):
            out.append((cmd, bytes(buf[s:e])))
        self.feed_cb(chunk, len(chunk), _collect)
        return out if out else None


class LakeHostModule(Module):
    def __init__(
        self,
        rgb=None,
        encoder_handler=None,
        display=None,
        led_count=24,
        oled_addr=OLED_ADDR,
        apply_cfg_fn=None,
        rebuild_oled_fn=None,
    ):
        self.rgb = rgb
        self.encoder_handler = encoder_handler
        self.display = display
        self.led_count = led_count
        self.oled_addr = oled_addr
        self.apply_cfg_fn = apply_cfg_fn
        self.rebuild_oled_fn = rebuild_oled_fn
        self.mode = MODE_STANDALONE
        self.last_rx = 0.0
        self.boot_time = time.monotonic()
        self.parser = _FrameParser()
        self.serial = usb_cdc.data if (usb_cdc is not None and usb_cdc.data is not None) else None
        if self.serial is not None:
            try:
                self.serial.timeout = 0.0
                self.serial.write_timeout = 0.02
            except Exception:
                pass
        self.raw_i2c = None
        self._i2c_freq = 400000
        self._oled_ready = False
        self.config_dirty = False
        self._cfg_chunks = {}
        self._pending_oled_cfg = None
        self._orig_enc_move = None
        self._orig_enc_btn = None
        self._last_enc_press_ts = 0.0
        self._enc_down_sent = False
        self._page_hdr = bytearray((0x00, 0xB0, 0x00, 0x10))
        self._page_pkt = bytearray(129)
        self._page_pkt[0] = 0x40
        self._pending_buf = bytearray(1024)
        self._pending_mv = memoryview(self._pending_buf)
        self._dirty_mask = 0
        self._rx_buf = bytearray(256)
        self._rx_mv = memoryview(self._rx_buf)
        self._has_readinto = self.serial is not None and hasattr(self.serial, "readinto")
        self._cur_kb = None
        self._p_bri = None
        self._p_pwr = None
        self._p_flip = None
        self._p_rgb = None
        self._cmd_pkt = bytearray(36)
        self._cmd_mv = memoryview(self._cmd_pkt)
        self._last_err_ts = 0.0
        self._last_gc_ts = 0.0
        self.rgb_fx = RgbFxEngine(rgb, VAL_LIMIT)
        # Keep auto-reload permanently disabled so USB flash writes never restart the macropad
        if supervisor is not None and hasattr(supervisor, "runtime"):
            try:
                supervisor.runtime.autoreload = False
            except Exception:
                pass

    def _log_err(self, tag, err):
        now = time.monotonic()
        if (now - self._last_err_ts) >= 5.0:
            self._last_err_ts = now
            print("LH", tag, err)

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
        except Exception as e:
            self._log_err("oled_cmd", e)
            return False
        finally:
            self.raw_i2c.unlock()

    def _oled_clear_gddram(self):
        if not self._try_i2c_lock():
            return False
        hdr = self._page_hdr
        pkt = self._page_pkt
        addr = self.oled_addr
        i2c = self.raw_i2c
        for i in range(1, 129):
            pkt[i] = 0
        try:
            for p in range(8):
                hdr[1] = 0xB0 + p
                i2c.writeto(addr, hdr)
                i2c.writeto(addr, pkt)
            return True
        except Exception as e:
            self._log_err("oled_clr", e)
            return False
        finally:
            i2c.unlock()

    def _oled_write_pending_mask(self, mask):
        if not mask or not self._try_i2c_lock():
            return mask
        hdr = self._page_hdr
        pkt = self._page_pkt
        pmv = self._pending_mv
        addr = self.oled_addr
        i2c = self.raw_i2c
        remaining = mask
        try:
            if mask == 0xFF:
                # Re-assert page addressing + start line before full frames
                i2c.writeto(addr, bytes((0x00, 0x2E, 0x20, 0x02, 0x40, 0xD3, 0x00)))
            for p in range(8):
                bit = 1 << p
                if mask & bit:
                    hdr[1] = 0xB0 + p
                    i2c.writeto(addr, hdr)
                    off = p * 128
                    pkt[1:] = pmv[off : off + 128]
                    i2c.writeto(addr, pkt)
                    remaining &= ~bit
        except Exception as e:
            self._log_err("oled_pg", e)
        finally:
            i2c.unlock()
        return remaining

    def _acquire_raw_oled(self, keyboard):
        if self.raw_i2c is not None:
            return
        # Remove display extension and let any active C displayio I2C refresh finish cleanly
        if self.display is not None:
            try:
                if keyboard is not None and self.display in keyboard.extensions:
                    keyboard.extensions.remove(self.display)
            except Exception:
                pass
            try:
                inner = getattr(self.display.display, "display", None)
                if inner is not None and hasattr(inner, "auto_refresh"):
                    inner.auto_refresh = False
                if inner is not None and hasattr(inner, "root_group"):
                    inner.root_group = None
                time.sleep(0.06)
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
            time.sleep(0.02)
        # Always run SSD1315 at rated 400 kHz spec to prevent silent bit/column corruption
        i2c = None
        try:
            i2c = busio.I2C(scl=board.GP1, sda=board.GP0, frequency=400000)
            self.raw_i2c = i2c
            self._i2c_freq = 400000
            if self._oled_cmd(_SSD1315_INIT_OFF) and self._oled_cmd(_SSD1315_RESET_WIN):
                self._oled_clear_gddram()
                if self._oled_cmd((0xAF,)):
                    self._oled_ready = True
                    gc.collect()
                    print("LH oled ready 400k free:", gc.mem_free())
                    return
        except Exception as e:
            print("Raw OLED acquire error:", e)
        if i2c is not None:
            try:
                i2c.deinit()
            except Exception:
                pass
        self.raw_i2c = None
        self._oled_ready = False
        gc.collect()

    def _release_raw_oled(self, keyboard):
        self._dirty_mask = 0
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
                if self._pending_oled_cfg is not None and self.rebuild_oled_fn is not None:
                    o_cfg, l_cfg = self._pending_oled_cfg
                    self._pending_oled_cfg = None
                    self.rebuild_oled_fn(o_cfg, l_cfg)
                self.display.prev_layer = None
                if self.display not in keyboard.extensions:
                    keyboard.extensions.append(self.display)
            except Exception as e:
                print("OLED restore error:", e)
        gc.collect()

    def _ensure_oled_ready(self, keyboard):
        if self.raw_i2c is None or not self._oled_ready:
            self._acquire_raw_oled(keyboard)

    def _send(self, cmd, payload=b""):
        ser = self.serial
        if ser is None:
            return
        try:
            # Never stall key/encoder scans if host momentarily stops draining USB CDC IN
            ow = getattr(ser, "out_waiting", 0)
            if ow and ow > 256:
                return
            ser.write(encode_frame(cmd, payload))
        except Exception as e:
            self._log_err("cdc_tx", e)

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
            self._pending_mv[:] = payload
            self._dirty_mask = self._oled_write_pending_mask(0xFF)
            return

        if cmd == CMD_OLED_FRAME_PAGES and len(payload) >= 1:
            self._ensure_oled_ready(keyboard)
            mask = payload[0]
            offset = 1
            plen = len(payload)
            pmv = self._pending_mv
            wmask = 0
            for p in range(8):
                bit = 1 << p
                if mask & bit:
                    if offset + 128 <= plen:
                        poff = p * 128
                        pmv[poff : poff + 128] = payload[offset : offset + 128]
                        wmask |= bit
                    offset += 128
            self._dirty_mask = self._oled_write_pending_mask(self._dirty_mask | wmask)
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

    def _on_frame(self, cmd, buf, pstart, pend):
        self.last_rx = time.monotonic()
        plen = pend - pstart
        if cmd == CMD_OLED_FRAME_FULL and plen == 1024:
            pbuf = self._pending_buf
            for i in range(1024):
                pbuf[i] = buf[pstart + i]
            self._dirty_mask = 0xFF
        elif cmd == CMD_OLED_FRAME_PAGES and plen >= 1:
            mask = buf[pstart]
            off = pstart + 1
            pbuf = self._pending_buf
            for p in range(8):
                bit = 1 << p
                if mask & bit:
                    if off + 128 <= pend:
                        poff = p * 128
                        for i in range(128):
                            pbuf[poff + i] = buf[off + i]
                        self._dirty_mask |= bit
                    off += 128
        elif cmd == CMD_OLED_BRIGHTNESS and plen >= 1:
            self._p_bri = buf[pstart] & 0xFF
        elif cmd == CMD_OLED_POWER and plen >= 1:
            self._p_pwr = buf[pstart]
        elif cmd == CMD_OLED_FLIP and plen >= 1:
            self._p_flip = buf[pstart]
        elif cmd == CMD_RGB_SET_CONFIG and plen >= 5:
            self._p_rgb = (CMD_RGB_SET_CONFIG, bytes(buf[pstart:pend]))
        elif cmd == CMD_RGB_SET_PIXELS and plen >= 1:
            self._p_rgb = (CMD_RGB_SET_PIXELS, bytes(buf[pstart:pend]))
        elif cmd == CMD_SET_MODE and plen >= 1:
            target = MODE_HOST if buf[pstart] == MODE_HOST else MODE_STANDALONE
            if target == MODE_STANDALONE:
                self._dirty_mask = 0
                self._p_bri = None
                self._p_pwr = None
                self._p_flip = None
                self._p_rgb = None
            self._set_mode(target, self._cur_kb)
        else:
            self._handle_command(cmd, bytes(buf[pstart:pend]), self._cur_kb)

    def before_matrix_scan(self, keyboard):
        self.rgb_fx.poll_flash()

        ser = self.serial
        if ser is None:
            return
        self._cur_kb = keyboard
        try:
            avail = ser.in_waiting
            if avail and avail > 0:
                parser = self.parser
                on_frame = self._on_frame
                rx_buf = self._rx_buf
                rx_mv = self._rx_mv
                use_ri = self._has_readinto
                read_total = 0
                for _ in range(8):
                    space = parser._cap - parser._len
                    if avail <= 0 or space <= 0:
                        break
                    to_read = avail if avail < 256 else 256
                    if to_read > space:
                        to_read = space
                    if read_total + to_read > 2048:
                        to_read = 2048 - read_total
                    if to_read <= 0:
                        break
                    if use_ri:
                        n = ser.readinto(rx_mv[:to_read]) if to_read < 256 else ser.readinto(rx_buf)
                        if not n:
                            break
                        read_total += n
                        parser.feed_cb(rx_buf, n, on_frame)
                    else:
                        chunk = ser.read(to_read)
                        if not chunk:
                            break
                        read_total += len(chunk)
                        parser.feed_cb(chunk, len(chunk), on_frame)
                    if read_total >= 2048:
                        break
                    avail = ser.in_waiting

                if self.mode == MODE_HOST:
                    if self._p_flip is not None:
                        v = self._p_flip
                        self._p_flip = None
                        self._handle_command(CMD_OLED_FLIP, bytes((v,)), keyboard)
                    if self._p_bri is not None:
                        v = self._p_bri
                        self._p_bri = None
                        self._handle_command(CMD_OLED_BRIGHTNESS, bytes((v,)), keyboard)
                    if self._p_pwr is not None:
                        v = self._p_pwr
                        self._p_pwr = None
                        self._handle_command(CMD_OLED_POWER, bytes((v,)), keyboard)
                if self._p_rgb is not None:
                    r = self._p_rgb
                    self._p_rgb = None
                    self._handle_command(r[0], r[1], keyboard)
        except Exception as e:
            self._log_err("scan", e)

        if self.mode == MODE_HOST and self._dirty_mask:
            self._ensure_oled_ready(keyboard)
            if self._oled_ready:
                self._dirty_mask = self._oled_write_pending_mask(self._dirty_mask)

        now = time.monotonic()
        if self.mode == MODE_HOST and (now - self.last_rx) > HEARTBEAT_TIMEOUT_S:
            self._set_mode(MODE_STANDALONE, keyboard)
        # Opportunistic low-heap sweep (throttled) to prevent big fragmentation pauses
        if (now - self._last_gc_ts) >= 2.0 and gc.mem_free() < 10000:
            self._last_gc_ts = now
            gc.collect()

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
