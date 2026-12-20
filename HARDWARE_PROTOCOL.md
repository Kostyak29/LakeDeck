# LAKE Macropad 3×3 — Hardware Audit & Wire Protocol (`LAKE Host Protocol v1`)

Документ описує точну апаратну конфігурацію **LAKE Macropad 3×3**, підтверджену за файлами проєкту:
- [`scheme/lake-macropad-3x3.kicad_sch`](scheme/lake-macropad-3x3.kicad_sch)
- [`scheme/lake-macropad-3x3.kicad_pcb`](scheme/lake-macropad-3x3.kicad_pcb) (rev 2.1, 70×50 мм перфборд)
- [`firmware/boot.py`](firmware/boot.py), [`firmware/code.py`](firmware/code.py), [`firmware/lake_host.py`](firmware/lake_host.py), [`firmware/lake_rgb.py`](firmware/lake_rgb.py), [`firmware/config.json`](firmware/config.json)
- 3D-рендери [`renders/v2_diffuser_08_iso.png`](renders/v2_diffuser_08_iso.png), [`renders/v2_diffuser_08_top.png`](renders/v2_diffuser_08_top.png)

---

## 1. Апаратна конфігурація

| Вузол | Модель / специфікація | Підключення (RP2040-Zero) | Живлення | Фізичне розташування |
|---|---|---|---|---|
| **MCU** | Waveshare **RP2040-Zero** (USB-C FS 12 Mbps, CircuitPython + KMK) | — | USB `5V` → `3V3` LDO | Усередині корпусу |
| **USB ID** | `manufacturer="LAKE DIY"`, `product="LAKE Macropad 3x3"` | RP2040 USB (default VID `0x2E8A` / CircuitPython `0x239A`) | — | Задня стінка USB-C |
| **Кнопки 3×3** | 9× MX-свічів, **direct-pin без діодів**, active-low (`INPUT_PULLUP`), без вбудованих LCD | `GP3..GP11` (`KEY_1..KEY_9` → `GND`) | — | **Ліва частина** (`K1..K3` верхній ряд, `K4..K6` середній, `K7..K9` нижній) |
| **Енкодер** | 1× **EC11** з кнопкою | `A=GP13`, `B=GP12` (переставлені відносно схеми), `SW=GP14` (`C`/`S2` → `GND`) | — | **Справа зверху** (над OLED) |
| **OLED дисплей** | 1× **0.96" SSD1315** (SSD1306-сумісний), I2C0 `0x3C`, **128×64, 1-bit monochrome**, двозонний | `SDA=GP0`, `SCL=GP1` | `+3V3` | **Справа знизу** (під енкодером) |
| **RGB кільце** | **WS2812B** (4-pin: `5V`, `DI`, `GND`, `DO`); за замовчуванням **24 LED** (конфігурується в Settings: `16`/`24`/custom) | `DI=GP2` | `+5V` | Під свічами (кільце) |
| **Вільні GPIO** | — | `GP15`, `GP26`, `GP27`, `GP28`, `GP29` | — | Резерв |

> **Важливо щодо живлення WS2812B (PCB rev 2.1):** резистор `R1 (330 Ω)` і конденсатор `C1 (100 µF)` опущені в ревізії плати 2.1. Тому яскравість кільця **жорстко обмежена до `val <= 220` (~86%)** як у прошивці (`val_limit=220`), так і в хост-додатку **LAKE Deck**, для безпечної роботи від USB 500 mA (з запасом ~14% під піки без `C1`).

### Двозонний дисплей SSD1315 (128×64)

- **Верхні 16 пікселів** (`y = 0..15`, сторінки `0..1`): **жовтий люмінофор** (`#ffd84d`) — заголовок профілю/сторінки/папки/сповіщень.
- **Нижні 48 пікселів** (`y = 16..63`, сторінки `2..7`): **блакитний люмінофор** (`#4fd4ff`) — сітка підписів `3×3`, іконки/GIF, текст, індикатор енкодера.
- **Нативний формат буфера кадру:** `1024` байти (`8 сторінок × 128 колонок`). Один байт задає 8 вертикальних пікселів у колонці `x`, де `bit 0` — верхній піксель сторінки (`y = page * 8 + bit`).
  - Індекс байта: `idx = (y / 8) * 128 + x`, маска біта: `1 << (y % 8)`.

### Розходження кількості LED (`24` vs `16`)
У `scheme/lake-macropad-3x3.kicad_sch` (`WCMCU-2812B-24`), `firmware/code.py` (`num_pixels=24`) і `firmware/README.md` зафіксовано **24 LED**, тоді як у `ref_models/ring/` збережено 3D-модель `Neopixel WS2812B Ring 16 Pixel.STEP`. За замовчуванням використовується **24 LED**, а у Settings додатку передбачено перемикач кількості світлодіодів.

---

## 2. Транспорт: Dual-Mode USB CDC Data (`LAKE Host Protocol v1`)

Прошивка підтримує два режими без перезавантаження:
1. **`STANDALONE` (KMK Fallback):** якщо хост-додаток не підключений або heartbeat не надходить понад **12.0 с**, плата працює як автономна USB HID клавіатура за файлом `config.json` (і опціонально `oled.bmp`).
2. **`HOST` (Live Mode):** при підключенні **LAKE Deck** через другий USB CDC порт (`usb_cdc.data`, `console=True, data=True` у `boot.py`) хост надсилає `SET_MODE(1)` та підтримує heartbeat `PING` кожні 2 с. У цьому режимі:
   - плата **не генерує** власні HID-клавіші, а шле сирі події натискань/енкодера хосту;
   - хост у реальному часі транслює кадри OLED (повні або delta-сторінки), яскравість, сон, фліп та налаштування RGB;
   - при закритті додатку або відключенні кабелю (>12 с без RX) прошивка автоматично повертається в `STANDALONE`.

### Формат пакету

```text
+--------+--------+------+--------+--------+--------------------+--------+--------+
| 0xAA   | 0x55   | cmd  | len_lo | len_hi | payload [0..len]   | crc_lo | crc_hi |
+--------+--------+------+--------+--------+--------------------+--------+--------+
  sync0    sync1    u8     u16 little-endian                      CRC-16 LE
```

- **Sync header:** `0xAA 0x55` (парсер стійкий до шуму та часткових читань — пропускає байти до наступного sync).
- **CRC-16/CCITT-FALSE** (`poly = 0x1021`, `init = 0xFFFF`, `refin = false`, `refout = false`, `xorout = 0x0000`, у `crc` крейті `CRC_16_IBM_3740`), рахується по послідовності `[cmd, len_lo, len_hi, payload...]`.
- **Максимальна довжина payload:** `1200` байт (достатньо для повного кадру OLED `1024` B).

---

## 3. Команди Host → Device

| Opcode | Назва | Payload | Опис |
|---|---|---|---|
| `0x01` | `PING` | порожній (`0 B`) | Heartbeat; скидає 12-секундний watchdog |
| `0x02` | `GET_INFO` | порожній (`0 B`) | Запит опису пристрою (`INFO`) |
| `0x03` | `SET_MODE` | `[mode: u8]` | `0 = STANDALONE`, `1 = HOST` (вимикає `autoreload`, щоб запис наліту на `CIRCUITPY` не перезавантажував плату) |
| `0x04` | `MARK_CONFIG_DIRTY` | порожній (`0 B`) | Позначає, що `config.json` / `oled.bmp` / `lake_state.json` оновлено на flash |
| `0x05` | `KMK_CFG_CHUNK` | `[seq: u8, total: u8, data...]` | Оновлення конфігурації standalone KMK прямо в RAM без перезавантаження |
| `0x06` | `SOFT_REBOOT` | порожній (`0 B`) | Відповідає `EVT_PONG` і виконує чистий `supervisor.reload()` (використовується після оновлення прошивки `.zip`) |
| `0x10` | `OLED_FRAME_FULL` | `[1024 B]` | Повний кадр SSD1315 (8 сторінок × 128 B) |
| `0x11` | `OLED_FRAME_PAGES` | `[page_mask: u8, N*128 B]` | Оновлення лише змінених сторінок (біт `p` = сторінка `p`, байти у порядку зростання `p=0..7`) |
| `0x12` | `OLED_BRIGHTNESS` | `[contrast: u8]` | Контраст OLED (`0x81, contrast`, `0..255`) |
| `0x13` | `OLED_POWER` | `[on: u8]` | `0` = сон (`0xAE`), `1` = пробудження (`0xAF`) |
| `0x14` | `OLED_FLIP` | `[flip: u8]` | `0` = норм (`0xA1, 0xC8`), `1` = 180° (`0xA0, 0xC0`) |
| `0x20` | `RGB_SET_CONFIG` | `[enabled: u8, mode: u8, hue: u8, sat: u8, val: u8]` або розширений `[..., speed: u8 (1..10), flags: u8 (bit0=reverse, bit1=reactive_flash), breathe_center_x10: u8 (10..27), effect_length: u8 (1..12), hue2: u8, sat2: u8]` (`11 B`) | Режими кільця: `0=static`, `1=breathing`, `2=swirl`, `3=rainbow`, `4=breathing_rainbow`, `5=knight`, `6=dual_gradient`, `7=comet`. Прошивка обмежує `val <= 220` |
| `0x21` | `RGB_SET_PIXELS` | `[count: u8, r0,g0,b0, ...]` | Прямий запис кольорів діодів із безпечним масштабуванням яскравості (`max_brightness <= 220/255`) |

## 4. Події Device → Host

| Opcode | Назва | Payload | Опис |
|---|---|---|---|
| `0x81` | `PONG` | `[mode: u8, uptime_ms: u32 LE]` | Відповідь на `PING` |
| `0x82` | `INFO` | `[proto_ver: u8=1, rows: u8=3, cols: u8=3, encoders: u8=1, oled_w: u16 LE=128, oled_h: u16 LE=64, led_count: u8=24, fw_major: u8, fw_minor: u8, name_utf8...]` | Паспорт пристрою |
| `0x90` | `KEY_DOWN` | `[key_idx: u8]` | Натиснуто клавішу `0..8` (`K1..K9`) |
| `0x91` | `KEY_UP` | `[key_idx: u8]` | Відпущено клавішу `0..8` |
| `0x92` | `ENC_ROTATE` | `[enc_idx: u8=0, delta: i8]` | Обертання енкодера (`-` вліво, `+` вправо) |
| `0x93` | `ENC_DOWN` | `[enc_idx: u8=0]` | Натиснуто кнопку енкодера |
| `0x94` | `ENC_UP` | `[enc_idx: u8=0]` | Відпущено кнопку енкодера |

---

## 5. Бюджет пропускної здатності OLED

| Метрика | Значення |
|---|---|
| Повний кадр | `1024 B` (+ `7 B` framing = `1031 B`) |
| USB CDC FS bulk | `< 3 ms` на повний кадр |
| I2C запис SSD1315 @ 400 kHz | `~25 ms` на повний кадр (`~3.2 ms` на одну 128 B сторінку) |
| Рекомендований FPS для GIF | **`15 FPS`** (за замовчуванням), діапазон `5–30 FPS` |
| Оптимізація | `OLED_FRAME_PAGES` + пропуск ідентичних кадрів (dirty-page diff) |

---

## 6. Повне збереження налаштувань у flash-пам'яті RP2040 (`CIRCUITPY`)

RP2040-Zero має ~1 МБ FAT-розділ `CIRCUITPY` (~567 KiB вільно). **LAKE Deck** використовує його як основне сховище всіх налаштувань:
- `lake_state.json` — повний зліпок `AppStateData` (усі профілі, сторінки, папки, sticky-кнопки, макроси, енкодер, OLED, RGB, налаштування додатку та плагінів). Локальні асети переписуються в переносимий формат `rp2040://lake_assets/<file>`.
- `lake_assets/` — дзеркало невеликих іконок/картинок/GIF (`<= 128 KiB` на файл, із захисним резервом `>= 64 KiB` вільного місця на flash; невикористані файли автоматично видаляються).
- `config.json` — автономний KMK-конфіг (усі сторінки/шари активного профілю, sticky-кнопки, модифікатори, `rgb.led_count`, `oled.brightness`, `oled.flip`, `oled.mode`).
- `oled.bmp` — нестиснутий **1-bit Windows BMP (128×64, 1086 B)**, сумісний із `displayio.OnDiskBitmap`.

Потік безперервної роботи (zero-reboot): прошивка тримає `supervisor.runtime.autoreload = False`, тому запис файлів на `CIRCUITPY` ніколи не перезавантажує плату. Після редагування (trailing debounce 2000 мс) хост шле оновлений `config.json` прямо в RAM командою `KMK_CFG_CHUNK (0x05)` і паралельно оновлює `lake_state.json`, `config.json` та `oled.bmp` на flash. При закритті додатку або таймауті heartbeat (>12 с) прошивка без перезавантаження повертає GP0/GP1 дисплею KMK та працює з уже оновленим конфігом у RAM.

---

## 7. Правила `udev` для Linux (без root)

Створіть файл `/etc/udev/rules.d/99-lake-macropad.rules`:

```udev
# RP2040-Zero (LAKE Macropad 3x3) — CircuitPython / Raspberry Pi VID:PID
SUBSYSTEM=="tty", ATTRS{idVendor}=="2e8a", MODE="0666", GROUP="plugdev"
SUBSYSTEM=="tty", ATTRS{idVendor}=="239a", MODE="0666", GROUP="plugdev"
SUBSYSTEM=="usb", ATTRS{idVendor}=="2e8a", MODE="0666", GROUP="plugdev"
SUBSYSTEM=="usb", ATTRS{idVendor}=="239a", MODE="0666", GROUP="plugdev"
```

Перезавантаження правил:

```bash
sudo udevadm control --reload-rules && sudo udevadm trigger
```
