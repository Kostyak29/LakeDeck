# ==============================================================================
# LakeDeck — JSON-driven KMK Firmware (Zero-Reboot Live Host Mode)
# ==============================================================================
# Disable CircuitPython auto-reload FIRST so saving lake_state.json / config.json
# / oled.bmp from LAKE Deck NEVER restarts the macropad!
import supervisor
try:
    supervisor.runtime.autoreload = False
except Exception:
    pass

import gc
import json
import os
import sys
import time
import board
import busio

# Show dual-zone OLED boot logo ("ЛЕЙК") immediately while KMK loads
_boot_logo_ts = None
try:
    _b_flip = False
    _b_bri = 85
    try:
        with open("config.json", "r") as _f:
            _o = json.load(_f).get("oled", {})
            _b_flip = bool(_o.get("flip", False))
            _b_bri = int(_o.get("brightness", 85))
    except Exception:
        pass
    from lake_boot import show_boot_logo as _show_boot_logo
    _boot_logo_ts = _show_boot_logo(flip=_b_flip, brightness=_b_bri)
    del _show_boot_logo
    sys.modules.pop("lake_boot", None)
except Exception as _bl_err:
    print("Boot logo skipped:", _bl_err)
gc.collect()

# Import LakeHostModule early while heap is unfragmented (avoids MemoryError on RP2040)
_LakeHostModule = None
try:
    from lake_host import LakeHostModule as _LakeHostModule
except Exception as _lh_err:
    print("LakeHost import error:", _lh_err)
gc.collect()

from kmk.kmk_keyboard import KMKKeyboard
from kmk.keys import KC
from kmk.scanners.keypad import KeysScanner
from kmk.modules.layers import Layers
from kmk.modules.encoder import EncoderHandler
from kmk.modules.macros import Macros
from kmk.extensions.media_keys import MediaKeys
from kmk.extensions.RGB import RGB, AnimationModes

# --- Load user config.json ---
def load_config():
    try:
        with open("config.json", "r") as f:
            return json.load(f)
    except Exception as e:
        print("Config load error, using fallback:", e)
        return {
            "rgb": {"enabled": True, "mode": "breathing", "hue": 200, "sat": 235, "val": 80, "led_count": 24},
            "oled": {"mode": "auto", "flip": False, "brightness": 85, "header": "LakeDeck", "lines": ["Ready", "", ""]},
            "layers": [{
                "name": "BASE",
                "keys": [{"label": f"K{i+1}", "type": "key", "value": f"F{13+i}"} for i in range(9)],
                "encoder": {"left": "VOLD", "right": "VOLU", "press": "MUTE"},
            }],
        }

cfg = load_config()

def parse_kc(code_str):
    if not code_str:
        return KC.NO
    s = str(code_str).strip()
    if "+" in s:
        parts = [p.strip() for p in s.split("+") if p.strip()]
        kc = getattr(KC, parts[-1], KC.NO)
        for mod in reversed(parts[:-1]):
            mod_fn = getattr(KC, mod, None)
            if mod_fn is not None:
                kc = mod_fn(kc)
        return kc
    return getattr(KC, s, KC.NO)

def build_action(item):
    t = item.get("type", "key")
    v = item.get("value", "")
    if t == "layer":
        try:
            return KC.TO(int(v))
        except Exception:
            return KC.NO
    if t == "macro":
        return KC.MACRO(str(v))
    return parse_kc(v)

# --- 1. Init KMK Keyboard ---
keyboard = KMKKeyboard()
keyboard.modules.append(Layers())
keyboard.modules.append(Macros())
keyboard.extensions.append(MediaKeys())

# --- 2. Direct-pin 3x3 Switches (GP3..GP11, no diodes) ---
keyboard.matrix = KeysScanner(
    pins=[
        board.GP3,  board.GP4,  board.GP5,
        board.GP6,  board.GP7,  board.GP8,
        board.GP9,  board.GP10, board.GP11,
    ],
    value_when_pressed=False,
    pull=True,
    interval=0.004,
)

# --- 3. EC11 Rotary Encoder (A=GP13, B=GP12 swapped vs schematic, SW=GP14, inverted) ---
encoder_handler = EncoderHandler()
keyboard.modules.append(encoder_handler)
encoder_handler.pins = ((board.GP13, board.GP12, board.GP14, True),)

# --- 4. WS2812B LED Ring on GP2 ---
rgb_cfg = cfg.get("rgb", {})
mode_map = {
    "static": AnimationModes.STATIC,
    "breathing": AnimationModes.BREATHING,
    "swirl": AnimationModes.SWIRL,
    "rainbow": AnimationModes.RAINBOW,
    "breathing_rainbow": AnimationModes.BREATHING_RAINBOW,
    "knight": AnimationModes.KNIGHT,
    "dual_gradient": AnimationModes.USER,
    "comet": AnimationModes.USER,
}
led_count = max(1, min(64, int(rgb_cfg.get("led_count", 24))))
rgb_val = min(220, max(0, int(rgb_cfg.get("val", 80))))
if not rgb_cfg.get("enabled", True):
    rgb_val = 0

rgb = RGB(
    pixel_pin=board.GP2,
    num_pixels=led_count,
    val_limit=220,
    hue_default=int(rgb_cfg.get("hue", 200)) % 256,
    sat_default=min(255, max(0, int(rgb_cfg.get("sat", 235)))),
    val_default=rgb_val,
    animation_mode=mode_map.get(rgb_cfg.get("mode", "breathing"), AnimationModes.BREATHING),
    animation_speed=max(1, min(10, int(rgb_cfg.get("speed", 3)))),
    breathe_center=max(10, min(27, int(rgb_cfg.get("breathe_center", 14)))) / 10.0,
    knight_effect_length=max(1, min(12, int(rgb_cfg.get("effect_length", 4)))),
    reverse_animation=bool(rgb_cfg.get("reverse", False)),
    refresh_rate=20,
)
keyboard.extensions.append(rgb)

# --- 5. OLED SSD1315 128x64 (Yellow top 16px, Blue bottom 48px) ---
oled_cfg = cfg.get("oled", {})
layers_cfg = cfg.get("layers", [])
i2c_bus = None
display = None

def _build_oled_entries(o_cfg, l_cfg):
    entries = []
    oled_mode = o_cfg.get("mode", "auto")
    if oled_mode == "image" and "oled.bmp" in os.listdir("/"):
        from kmk.extensions.display import ImageEntry
        entries.append(ImageEntry(image="oled.bmp", x=0, y=0))
    elif oled_mode == "text":
        from kmk.extensions.display import TextEntry
        hdr = str(o_cfg.get("header", "LakeDeck"))[:20]
        entries.append(TextEntry(text=hdr, x=max(0, (128 - len(hdr) * 6) // 2), y=3))
        lines = o_cfg.get("lines", ["", "", ""])
        for idx, y_pos in enumerate((20, 34, 48)):
            txt = str(lines[idx])[:21] if idx < len(lines) else ""
            if txt:
                entries.append(TextEntry(text=txt, x=max(0, (128 - len(txt) * 6) // 2), y=y_pos))
    else:
        from kmk.extensions.display import TextEntry
        smart_tpl = str(o_cfg.get("smart_header", "")).strip()
        for li, lyr in enumerate(l_cfg):
            lyr_name = str(lyr.get("name", f"L{li}"))[:10]
            if smart_tpl:
                hdr = (
                    smart_tpl.replace("{page}", lyr_name)
                    .replace("{profile}", "LAKE")
                    .replace("{time_s}", "")
                    .replace("{time}", "")
                    .strip()
                )[:20]
            else:
                hdr = lyr_name
            if not hdr:
                hdr = lyr_name
            entries.append(TextEntry(text=hdr, x=max(0, (128 - len(hdr) * 6) // 2), y=3, layer=li))
            klist = lyr.get("keys", [])
            for r in range(3):
                row_lbls = []
                for c in range(3):
                    idx = r * 3 + c
                    lbl = str(klist[idx].get("label", ""))[:5] if idx < len(klist) else ""
                    row_lbls.append(lbl + " " * (6 - len(lbl)))
                line_txt = ("".join(row_lbls)).rstrip()
                entries.append(TextEntry(text=line_txt, x=10, y=20 + r * 14, layer=li))
    return entries

try:
    from kmk.extensions.display import Display
    from kmk.extensions.display.ssd1306 import SSD1306

    # Keep boot logo visible briefly (~1.4s total including KMK import time)
    if _boot_logo_ts is not None:
        _rem = 1.4 - (time.monotonic() - _boot_logo_ts)
        if _rem > 0:
            time.sleep(_rem)

    i2c_bus = busio.I2C(scl=board.GP1, sda=board.GP0, frequency=400000)
    oled_driver = SSD1306(i2c=i2c_bus, device_address=0x3C)
    entries = _build_oled_entries(oled_cfg, layers_cfg)
    oled_brightness = min(1.0, max(0.05, float(oled_cfg.get("brightness", 85)) / 100.0))
    display = Display(
        display=oled_driver,
        width=128,
        height=64,
        flip=bool(oled_cfg.get("flip", False)),
        brightness=oled_brightness,
        dim_time=60,
        dim_target=0.2,
        off_time=600,
        entries=entries,
    )
    keyboard.extensions.append(display)
except Exception as e:
    print("OLED init skipped:", e)

lake_host = None

# --- 6. Live-updatable Keymap, Encoder & RGB helper ---
def apply_kmk_config(new_cfg):
    try:
        l_cfg = new_cfg.get("layers", [])
        if l_cfg:
            new_keymap = []
            new_enc = []
            for lyr in l_cfg:
                klist = lyr.get("keys", [])
                new_keymap.append([build_action(klist[i]) if i < len(klist) else KC.NO for i in range(9)])
                ec = lyr.get("encoder", {})
                new_enc.append(((
                    parse_kc(ec.get("left", "NO")),
                    parse_kc(ec.get("right", "NO")),
                    parse_kc(ec.get("press", "NO")),
                ),))
            keyboard.keymap = new_keymap
            encoder_handler.map = new_enc

        r_cfg = new_cfg.get("rgb")
        if r_cfg is not None:
            if lake_host is not None:
                lake_host.apply_rgb_from_dict(r_cfg)
            else:
                enabled = bool(r_cfg.get("enabled", True))
                val = min(220, max(0, int(r_cfg.get("val", 80)))) if enabled else 0
                rgb.hue = int(r_cfg.get("hue", 200)) % 256
                rgb.sat = min(255, max(0, int(r_cfg.get("sat", 235))))
                rgb.val = val
                rgb.animation_speed = max(1, min(10, int(r_cfg.get("speed", 3))))
                rgb.breathe_center = max(10, min(27, int(r_cfg.get("breathe_center", 14)))) / 10.0
                rgb.knight_effect_length = max(1, min(12, int(r_cfg.get("effect_length", 4))))
                rgb.reverse_animation = bool(r_cfg.get("reverse", False))
                target_mode = mode_map.get(r_cfg.get("mode", "breathing"), AnimationModes.BREATHING)
                if target_mode == AnimationModes.USER:
                    target_mode = AnimationModes.BREATHING
                rgb.animation_mode = target_mode if enabled else AnimationModes.OFF
                rgb.enable = enabled
                if rgb.pixels is not None:
                    if not enabled:
                        rgb.set_rgb_fill((0, 0, 0))
                        for p in rgb.pixels:
                            p.show()
                    elif rgb.animation_mode == AnimationModes.STATIC:
                        rgb.set_hsv_fill(rgb.hue, rgb.sat, rgb.val)
                        for p in rgb.pixels:
                            p.show()

        o_cfg = new_cfg.get("oled")
        if o_cfg is not None and display is not None:
            display.flip = bool(o_cfg.get("flip", False))
            display.brightness = min(1.0, max(0.05, float(o_cfg.get("brightness", 85)) / 100.0))
            if l_cfg:
                if lake_host is not None and lake_host.mode == 1:
                    # Defer KMK TextEntry rebuild until returning to standalone mode (saves heap & stalls)
                    lake_host._pending_oled_cfg = (o_cfg, l_cfg)
                else:
                    try:
                        display.entries = _build_oled_entries(o_cfg, l_cfg)
                        display.prev_layer = None
                    except Exception:
                        pass
    except Exception as e:
        print("apply_kmk_config error:", e)

apply_kmk_config(cfg)

# --- 7. Dual-Mode Host Protocol v1 (USB CDC Data + Live RAM KMK Updates) ---
try:
    if _LakeHostModule is None:
        gc.collect()
        from lake_host import LakeHostModule as _LakeHostModule

    def _rebuild_kmk_oled(o_cfg, l_cfg):
        if display is not None:
            display.entries = _build_oled_entries(o_cfg, l_cfg)

    gc.collect()
    lake_host = _LakeHostModule(
        rgb=rgb,
        encoder_handler=encoder_handler,
        display=display,
        led_count=led_count,
        apply_cfg_fn=apply_kmk_config,
        rebuild_oled_fn=_rebuild_kmk_oled,
    )
    lake_host.apply_rgb_from_dict(cfg.get("rgb", {}))
    keyboard.modules.insert(0, lake_host)
except Exception as e:
    print("LakeHost module skipped:", e)

gc.collect()
if __name__ == "__main__":
    keyboard.go()
