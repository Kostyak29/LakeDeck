import math
import time
from kmk.extensions.RGB import AnimationModes, hsv_to_rgb

VAL_LIMIT = 220

MODE_MAP = {
    "static": 0,
    "breathing": 1,
    "swirl": 2,
    "rainbow": 3,
    "breathing_rainbow": 4,
    "knight": 5,
    "dual_gradient": 6,
    "comet": 7,
}


def _hsv_to_buf(buf, off, hue, sat, val):
    if sat == 0:
        buf[off] = val
        buf[off + 1] = val
        buf[off + 2] = val
        return
    h6 = 6 * (hue & 0xFF)
    frac = h6 & 0xFF
    sxt = h6 >> 8
    base = ((255 - sat) * val) >> 8
    col = (val * sat * frac) >> 16
    if sxt == 0:
        buf[off] = val
        buf[off + 1] = base + col
        buf[off + 2] = base
    elif sxt == 1:
        buf[off] = val - col
        buf[off + 1] = val
        buf[off + 2] = base
    elif sxt == 2:
        buf[off] = base
        buf[off + 1] = val
        buf[off + 2] = base + col
    elif sxt == 3:
        buf[off] = base
        buf[off + 1] = val - col
        buf[off + 2] = val
    elif sxt == 4:
        buf[off] = base + col
        buf[off + 1] = base
        buf[off + 2] = val
    else:
        buf[off] = val
        buf[off + 1] = base
        buf[off + 2] = val - col


class RgbFxEngine:
    def __init__(self, rgb, val_limit=VAL_LIMIT):
        self.rgb = rgb
        self.val_limit = val_limit
        self.enabled = True
        self.mode = 1
        self.val = 80
        self.speed = 3
        self.bc = 1.4
        self.rev = False
        self.flash = False
        self.length = 4
        self.hue2 = 138
        self.sat2 = 220
        self._pos = 0.0
        self._phase = 0.0
        self._hue = 200.0
        self._dir = 1.0
        self._last = time.monotonic()
        self._flash_until = 0.0
        self._buf = bytearray()
        self._buf_n = 0
        if self.rgb is not None:
            try:
                self.rgb.user_animation = self.tick
            except Exception:
                pass

    def _get_buf(self, rgb_ext, n):
        pixels = rgb_ext.pixels
        if pixels is None or len(pixels) != 1:
            return None, None
        np = pixels[0]
        if getattr(np, "bpp", 3) != 3 or getattr(np, "n", 0) != n:
            return None, None
        if self._buf_n != n:
            self._buf = bytearray(n * 3)
            self._buf_n = n
        return np, self._buf

    def show(self):
        if self.rgb is None or self.rgb.pixels is None:
            return
        try:
            for p in self.rgb.pixels:
                p.show()
        except Exception:
            pass

    def _breathe(self, phase):
        s = math.sin(phase * math.pi)
        base = self.bc / math.e
        den = math.e - base
        if den <= 0.05:
            return 0.0
        r = (math.exp(s) - base) / den
        return 0.0 if r < 0.0 else (1.0 if r > 1.0 else r)

    def tick(self, rgb_ext):
        n = max(1, rgb_ext.num_pixels)
        v = min(self.val_limit, max(0, int(self.val)))
        spd = max(1, min(10, int(self.speed)))
        m = self.mode
        rev = self.rev
        now = time.monotonic()
        dt = min(0.2, max(0.004, now - self._last))
        self._last = now

        if m in (1, 4):
            self._phase = (self._phase + dt * (0.08 + (spd - 1) * 0.19)) % 1.0
            bv = int(v * self._breathe(self._phase))
            if m == 4:
                hr = 12.0 + (spd - 1) * 20.0
                self._hue = (self._hue + (-hr if rev else hr) * dt) % 256.0
                rgb_ext.set_hsv_fill(int(self._hue) & 0xFF, rgb_ext.sat, bv)
            else:
                rgb_ext.set_hsv_fill(rgb_ext.hue, rgb_ext.sat, bv)
            return

        if m in (2, 3):
            hr = 16.0 + (spd - 1) * 32.0
            self._hue = (self._hue + (-hr if rev else hr) * dt) % 256.0
            hb = int(self._hue)
            if m == 2:
                np, buf = self._get_buf(rgb_ext, n)
                if np is not None:
                    sat = rgb_ext.sat
                    for i in range(n):
                        _hsv_to_buf(buf, i * 3, hb + (i * 256) // n, sat, v)
                    np[:] = buf
                else:
                    for i in range(n):
                        rgb_ext.set_hsv((hb + (i * 256) // n) & 0xFF, rgb_ext.sat, v, i)
            else:
                rgb_ext.set_hsv_fill(hb & 0xFF, rgb_ext.sat, v)
            return

        if m == 5:
            w = max(1, min(min(12, n), self.length))
            mp = float(max(0, n - w))
            if mp <= 0.0:
                rgb_ext.set_hsv_fill(rgb_ext.hue, rgb_ext.sat, v)
                return
            self._pos += self._dir * (4.0 + (spd - 1) * 5.2) * dt
            if self._pos >= mp:
                self._pos, self._dir = mp, -1.0
            elif self._pos <= 0.0:
                self._pos, self._dir = 0.0, 1.0
            pos = int(self._pos)
            np, buf = self._get_buf(rgb_ext, n)
            if np is not None:
                c = hsv_to_rgb(rgb_ext.hue, rgb_ext.sat, v)
                for i in range(n * 3):
                    buf[i] = 0
                cr, cg, cb = c[0], c[1], c[2]
                for k in range(w):
                    off = (pos + k) * 3
                    buf[off] = cr
                    buf[off + 1] = cg
                    buf[off + 2] = cb
                np[:] = buf
            else:
                rgb_ext.set_rgb_fill((0, 0, 0))
                for k in range(w):
                    rgb_ext.set_hsv(rgb_ext.hue, rgb_ext.sat, v, pos + k)
            return

        if m == 6:
            c1 = hsv_to_rgb(rgb_ext.hue, rgb_ext.sat, v)
            c2 = hsv_to_rgb(self.hue2, self.sat2, v)
            lr = 2.5 + (spd - 1) * 4.5
            self._pos = (self._pos + (-lr if rev else lr) * dt) % n
            ph = self._pos
            r1, g1, b1 = c1[0], c1[1], c1[2]
            dr, dg, db = c2[0] - r1, c2[1] - g1, c2[2] - b1
            np, buf = self._get_buf(rgb_ext, n)
            if np is not None:
                inv_n = 1.0 / n
                for i in range(n):
                    d = ((i - ph) % n) * inv_n
                    t = d * 2.0 if d < 0.5 else (1.0 - d) * 2.0
                    off = i * 3
                    buf[off] = int(r1 + dr * t)
                    buf[off + 1] = int(g1 + dg * t)
                    buf[off + 2] = int(b1 + db * t)
                np[:] = buf
            else:
                for i in range(n):
                    d = ((i - ph) % n) / float(n)
                    t = d * 2.0 if d < 0.5 else (1.0 - d) * 2.0
                    rgb_ext.set_rgb((int(r1 + dr * t), int(g1 + dg * t), int(b1 + db * t)), i)
            return

        if m == 7:
            tail = max(1, min(12, self.length))
            lr = 3.5 + (spd - 1) * 5.5
            self._pos = (self._pos + (-lr if rev else lr) * dt) % n
            head = int(self._pos) % n
            np, buf = self._get_buf(rgb_ext, n)
            if np is not None:
                for i in range(n * 3):
                    buf[i] = 0
                hue = rgb_ext.hue
                sat = rgb_ext.sat
                for k in range(tail):
                    idx = (head + k) % n if rev else (head - k) % n
                    f = 1.0 - (k / tail)
                    _hsv_to_buf(buf, idx * 3, hue, sat, int(v * f * f))
                np[:] = buf
            else:
                rgb_ext.set_rgb_fill((0, 0, 0))
                for k in range(tail):
                    idx = (head + k) % n if rev else (head - k) % n
                    f = 1.0 - (k / float(tail))
                    rgb_ext.set_hsv(rgb_ext.hue, rgb_ext.sat, int(v * f * f), idx)
            return

        rgb_ext.set_hsv_fill(rgb_ext.hue, rgb_ext.sat, v)

    def apply(self, enabled, mode_idx, hue, sat, val, speed=3, flags=0, bc_x10=14, length=4, hue2=138, sat2=220):
        if self.rgb is None:
            return
        nm = int(mode_idx)
        nr = bool(flags & 1)
        changed = (nm != self.mode) or (nr != self.rev)
        self.enabled = bool(enabled)
        self.mode = nm
        self.rev = nr
        self.flash = bool(flags & 2)
        self.length = max(1, min(12, int(length)))
        self.hue2 = int(hue2) & 0xFF
        self.sat2 = int(sat2) & 0xFF
        self.val = min(self.val_limit, max(0, int(val)))
        self.speed = max(1, min(10, int(speed)))
        self.bc = max(10, min(27, int(bc_x10))) / 10.0
        if changed:
            self._dir = -1.0 if nr else 1.0
        try:
            self.rgb.user_animation = self.tick
            self.rgb.animation_speed = self.speed
            self.rgb.breathe_center = self.bc
            self.rgb.knight_effect_length = self.length
            self.rgb.reverse_animation = self.rev
            self.rgb.hue = int(hue) & 0xFF
            self.rgb.sat = int(sat) & 0xFF
            self.rgb.val = self.val if self.enabled else 0
            self._flash_until = 0.0
            if not self.enabled:
                self.rgb.enable = False
                self.rgb.animation_mode = AnimationModes.OFF
                self.rgb.set_rgb_fill((0, 0, 0))
                self.show()
            elif nm == 0:
                self.rgb.enable = True
                self.rgb.animation_mode = AnimationModes.STATIC
                self.rgb.set_hsv_fill(self.rgb.hue, self.rgb.sat, self.val)
                self.show()
            else:
                self.rgb.enable = True
                self.rgb.animation_mode = AnimationModes.USER
        except Exception:
            pass

    def apply_dict(self, r_cfg):
        if not r_cfg:
            return
        flags = (1 if r_cfg.get("reverse", False) else 0) | (2 if r_cfg.get("reactive_flash", False) else 0)
        self.apply(
            r_cfg.get("enabled", True),
            MODE_MAP.get(str(r_cfg.get("mode", "breathing")), 1),
            r_cfg.get("hue", 200),
            r_cfg.get("sat", 235),
            r_cfg.get("val", 80),
            r_cfg.get("speed", 3),
            flags,
            r_cfg.get("breathe_center", 14),
            r_cfg.get("effect_length", 4),
            r_cfg.get("hue2", 138),
            r_cfg.get("sat2", 220),
        )

    def trigger_flash(self):
        if not self.flash or self.rgb is None:
            return
        try:
            self._flash_until = time.monotonic() + 0.16
            self.rgb.enable = False
            self.rgb.set_hsv_fill(self.hue2, self.sat2, min(self.val_limit, max(self.val, 140)))
            self.show()
        except Exception:
            pass

    def poll_flash(self):
        if self._flash_until > 0.0 and time.monotonic() >= self._flash_until:
            self._flash_until = 0.0
            if self.rgb is not None:
                try:
                    if not self.enabled:
                        self.rgb.enable = False
                        self.rgb.set_rgb_fill((0, 0, 0))
                        self.show()
                    elif self.mode == 0:
                        self.rgb.enable = True
                        self.rgb.set_hsv_fill(self.rgb.hue, self.rgb.sat, self.rgb.val)
                        self.show()
                    else:
                        self.rgb.enable = True
                except Exception:
                    pass
