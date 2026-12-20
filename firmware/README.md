# Прошивка LAKE Macropad 3x3 (CircuitPython + KMK)

Прошивка адаптована під розпіновку зі схеми `scheme/lake-macropad-3x3.kicad_sch` (із фактичною перепайкою A/B енкодера):
- **OLED SSD1315 (I2C, 128×64):** `SDA = GP0`, `SCL = GP1`
- **LED-кільце WS2812B (24 діоди):** `DI = GP2` (яскравість обмежена `val_limit=220`, ~86% для безпечної роботи від USB 500 mA без конденсатора/резистора)
- **Свічі 3×3 (без діодів):** `GP3..GP11` → `GND`
- **Енкодер EC11:** `A = GP13`, `B = GP12` (поміняні місцями відносно схеми), `SW = GP14`

---

## Як прошити RP2040-Zero за 5 хвилин

### Крок 1. Завантаж і залий CircuitPython
1. Скачай `.uf2` для **Waveshare RP2040-Zero**:  
   https://circuitpython.org/board/waveshare_rp2040_zero/
2. Затисни кнопку **BOOT** на RP2040-Zero і підключи його по USB-C до ПК.
3. З'явиться флешка **`RPI-RP2`** — перетягни туди скачаний `.uf2` файл.
4. Плата перезавантажиться і з'явиться як флешка **`CIRCUITPY`**.

### Крок 2. Скопіюй бібліотеки на `CIRCUITPY`
1. **KMK Firmware:** скачай архів з https://github.com/KMKfw/kmk_firmware і скопіюй папку **`kmk/`** у корінь диска **`CIRCUITPY/`**.
2. **Adafruit CircuitPython Bundle** (тієї ж версії, що й CircuitPython, наприклад `9.x`):  
   https://circuitpython.org/libraries  
   Скопіюй із папки `lib/` архіву в **`CIRCUITPY/lib/`** такі речі:
   - `neopixel.mpy`
   - `adafruit_displayio_ssd1306.mpy`
   - `adafruit_display_text/` (вся папка)
   - `adafruit_bus_device/` (вся папка)
   - `adafruit_ticks.mpy`

### Крок 3. Скопіюй наші файли
Перетягни з папки `firmware/` у корінь **`CIRCUITPY/`**:
- `code.py`
- `boot.py`
- `lake_host.py` (для Dual-Mode зв'язку з десктопним додатком **LAKE Deck** через USB CDC Data + автоматичний KMK fallback)
- `lake_rgb.py` (движок анімацій RGB-кільця WS2812B)
- `config.json` (стартовий автономний конфіг)

Макропад одразу запрацює! Коли **LAKE Deck** запущений — плата автоматично переходить у Live Host Mode (приймає кадри/GIF на OLED, керує RGB, передає події кнопок і енкодера). Якщо додаток закрити (>12 с без heartbeat) — макропад без перезавантаження повертається в автономний KMK-режим. Якщо OLED перевернутий — зміни `flip=False` на `flip=True` у `code.py`. Якщо енкодер крутиться в інший бік — зміни `False` на `True` у рядку `(board.GP13, board.GP12, board.GP14, False)`.
