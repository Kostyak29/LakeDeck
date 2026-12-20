# LAKE Deck — Архітектура додатку

**LAKE Deck** — кросплатформний десктопний додаток на **Rust + Tauri v2** для керування апаратним макропадом **LAKE Macropad 3×3** (RP2040-Zero + 3×3 MX + EC11 + 0.96" SSD1315 128×64 + WS2812B 24-LED) із функціональним паритетом до **Elgato Stream Deck**, **OpenDeck / OpenActionAPI**, **StreamController**, **FreeDeck** і **Boatswain**.

---

## 1. Загальна схема взаємодії

```mermaid
flowchart LR
    subgraph UI["Frontend (React + TypeScript + Vite / WebView)"]
        TopBar["TopBar (Device / Profile / Plugins / Settings)"]
        Canvas["DeviceCanvas (3x3 + EC11 + OLED 128x64)"]
        Sidebar["ActionsSidebar (Search + Categories)"]
        PI["PropertyInspector (Native / iframe PI)"]
    end

    subgraph Core["Rust Core (Tauri v2 + Tokio)"]
        IPC["Tauri IPC Commands & Events"]
        Store["StateStore (DashMap + Atomic JSON + Backups)"]
        Exec["ActionExecutor (Short/Long Press, Multi-Action)"]
        Input["InputEngine (enigo)"]
        Audio["AudioWorker (rodio std::thread)"]
        Media["Media Pipeline (image/gif/resvg/ab_glyph/dither)"]
        Anim["GIF & Screensaver Animator Task"]
        ActiveApp["ActiveApp & Idle Watcher"]
        HAL["DeviceManager (HAL)"]
        CDC["SerialCdcTransport (hot-plug thread)"]
        Sim["VirtualDeviceTransport"]
        CPY["CIRCUITPY Sync"]
        PHost["PluginHost (Process + WS + Axum HTTP)"]
    end

    HW["LAKE Macropad 3x3 (RP2040-Zero / USB CDC)"]
    Plug["3rd-party .sdPlugin (Node/Native + PI iframe)"]
    CLI["CLI / Local Scripts"]

    UI <--> IPC
    IPC <--> Store
    IPC <--> Exec
    IPC <--> HAL
    IPC <--> PHost

    HAL <--> CDC
    HAL <--> Sim
    HAL --> CPY
    CDC <--> HW

    Media --> Anim
    Anim --> HAL
    Exec --> Input
    Exec --> Audio
    Exec --> Store
    Exec --> PHost
    ActiveApp --> Store
    ActiveApp --> PHost
    ActiveApp --> HAL

    PHost <--> Plug
    PI <-->|"HTTP /pi + WS"| PHost
    CLI <-->|"HTTP /api/v1"| PHost
```

---

## 2. Структура модулів (`lake-deck/`)

```text
lake-deck/
├── package.json
├── vite.config.ts
├── tsconfig.json
├── index.html
├── src/                               # React + TypeScript Frontend
│   ├── assets/fonts/                  # Офлайн-бандл PressStart2P & Jersey15 (.ttf)
│   ├── styles/
│   │   ├── fonts.css                  # @font-face (жодних CDN)
│   │   └── theme.css                  # Dark pixel-art палітра & типографіка
│   ├── types.ts                       # Дзеркало Rust serde-схем
│   ├── api.ts                         # Типізовані обгортки Tauri invoke/listen
│   ├── components/
│   │   ├── TopBar.tsx
│   │   ├── DeviceCanvas.tsx
│   │   ├── ActionsSidebar.tsx
│   │   ├── PropertyInspector.tsx
│   │   ├── HotkeyRecorder.tsx
│   │   ├── OledRgbStudio.tsx
│   │   ├── PluginsModal.tsx
│   │   └── SettingsModal.tsx
│   ├── App.tsx
│   └── main.tsx
├── sample-plugins/
│   ├── com.lake.counter.sdPlugin/     # Еталонний SDK v2 плагін (Keypad + Encoder + PI)
│   └── com.lake.counter.streamDeckPlugin
└── src-tauri/                         # Rust Backend
    ├── Cargo.toml
    ├── build.rs
    ├── tauri.conf.json
    ├── capabilities/default.json
    ├── icons/
    ├── assets/fonts/                  # Вбудовані через include_bytes! для OLED/тайлів
    └── src/
        ├── main.rs                    # Парсинг CLI (clap) перед запуском GUI
        ├── lib.rs                     # Ініціалізація Tauri, plugins, workers, tray, IPC
        ├── state/
        │   ├── models.rs              # Профілі, сторінки, папки, дії, візуали, RGB/OLED
        │   └── store.rs               # DashMap, атомарний JSON-запис, бекапи, .lakeprofile
        ├── hardware/
        │   ├── protocol.rs            # LAKE Host Protocol v1 (framing + CRC-16)
        │   ├── transport.rs           # Trait DeviceTransport
        │   ├── serial_cdc.rs          # Потік USB CDC з hot-plug і heartbeat
        │   ├── virtual_device.rs      # Віртуальний симулятор (3x3 + EC11 + OLED + RGB)
        │   ├── circuitpy.rs           # Legacy CIRCUITPY config.json + oled.bmp sync
        │   └── manager.rs             # Оркестрація транспорту, diff сторінок, події UI
        ├── media/
        │   ├── fonts.rs               # Press Start 2P & Jersey 15 (OnceLock<FontArc>)
        │   ├── dither.rs              # Threshold, Floyd-Steinberg, Atkinson, packing, BMP
        │   ├── renderer.rs            # PNG/JPG/WebP/SVG/GIF, 3x3 тайли, шпалери, OLED-режими
        │   └── animator.rs            # Фоновий планувальник GIF (FPS-лімітер + dedup)
        ├── actions/
        │   ├── input.rs               # Обгортка enigo (гарячі клавіші + текст-макроси)
        │   ├── audio.rs               # Виділений std::thread з rodio OutputStream
        │   └── executor.rs            # Starter Pack, Short/Long Press, Multi-Action, Webhook
        ├── plugins/
        │   ├── manifest.rs            # Парсер manifest.json (SDK v2 / OpenActionAPI)
        │   ├── installer.rs           # Безпечна розпаковка .streamDeckPlugin (anti zip-slip)
        │   ├── process.rs             # Життєвий цикл процесів і логи plugins/<uuid>.log
        │   ├── ws_server.rs           # WebSocket-сервер (tokio-tungstenite)
        │   └── http_server.rs         # Axum 0.8: асети, /pi ін'єкція, Local Control API
        ├── system/
        │   ├── tray.rs                # Системний трей (меню, профілі, сон, автозапуск)
        │   ├── active_app.rs          # Опитування активного вікна ОС (350 ms)
        │   ├── idle.rs                # Монітор простою, скринсейвер і автосон
        │   └── cli.rs                 # CLI-керування через Local Control API (--json)
        └── commands.rs                # Усі Tauri IPC-команди для UI
```

---

## 3. Ключові крейти

| Призначення | Крейти |
|---|---|
| Оболонка & системна інтеграція | `tauri 2` (`tray-icon`, `image-png`), `tauri-plugin-autostart`, `tauri-plugin-single-instance`, `tauri-plugin-dialog`, `tauri-plugin-opener` |
| Async & стан | `tokio`, `dashmap`, `serde`, `serde_json`, `uuid`, `chrono`, `directories`, `tempfile`, `thiserror`, `anyhow` |
| Залізо | `serialport`, `crc` (`CRC_16_IBM_3740`) |
| Графіка & шрифти | `image`, `gif`, `resvg`, `ab_glyph`, `imageproc`, `base64` |
| Дії & медіа | `enigo`, `rodio` (у власному `!Send`-потоці), `reqwest` (`rustls-tls`) |
| Плагіни & API | `tokio-tungstenite`, `futures-util`, `axum 0.8`, `tower-http`, `zip`, `clap` |
| Логування | `tracing`, `tracing-subscriber` |

---

## 4. Модель багатопоточності (Zero UI Blocking)

- **Main / WebView thread:** виключно Tauri IPC та рендеринг UI.
- **Serial CDC Worker (`std::thread`):** блокуюче опитування `serialport`, hot-plug детекція кожні 1.5 с, `PING` кожні 2 с, асинхронний злив команд на OLED/RGB; на відключення — безпечне відновлення стану після перепідключення.
- **Audio Worker (`std::thread`):** тримає `rodio::OutputStream` (який є `!Send` на macOS CoreAudio) і обслуговує миттєве програвання Soundboard-ефектів через `mpsc::channel`.
- **GIF / OLED Animator (`tokio::spawn`):** декодує кадри заздалегідь, лімітує FPS (5–30, за замовчуванням 15), рахує `diff_oled_pages` і пропускає ідентичні кадри.
- **Active App Watcher (`tokio::spawn`, 350 ms):** відстежує активну програму (`lsappinfo` на macOS, `hyprctl`/`swaymsg`/`xdotool` на Linux, PowerShell/Win32 на Windows), перемикає прив'язані профілі та шле `applicationDidLaunch` / `applicationDidTerminate` плагінам.
- **Idle / Screensaver Task (`tokio::spawn`, 1 s):** переводить пристрій у `Screensaver` або `Sleeping` (OLED off `0xAE` + RGB dim/off) і миттєво будить при будь-якій події вводу.
- **Plugin WS + Axum HTTP (`tokio::spawn`):** WebSocket `127.0.0.1:57116` та HTTP `127.0.0.1:57117` (асети плагінів, `/pi` з автоін'єкцією `connectElgatoStreamDeckSocket`, `/api/v1/*` Local Control API).

---

## 5. Сумісність з Elgato Stream Deck SDK v2 / OpenActionAPI

- **Inbound від плагіна/PI:** `registerPlugin`, `registerPropertyInspector`, `setTitle`, `setImage`, `setState`, `setSettings`, `getSettings`, `setGlobalSettings`, `getGlobalSettings`, `sendToPropertyInspector`, `sendToPlugin`, `openUrl`, `logMessage`, `showAlert`, `showOk`, `switchToProfile`, `setFeedback`.
- **Outbound до плагіна/PI:** `willAppear`, `willDisappear`, `keyDown`, `keyUp`, `dialRotate`, `dialDown`, `dialUp`, `didReceiveSettings`, `didReceiveGlobalSettings`, `applicationDidLaunch`, `applicationDidTerminate`, `deviceDidConnect`, `deviceDidDisconnect`, `propertyInspectorDidAppear`, `propertyInspectorDidDisappear`, `sendToPropertyInspector`, `sendToPlugin`.
- **Property Inspector Bridge:** HTTP-ендпоінт `/pi/{uuid}/{context}` віддає HTML плагіна з `<base href="/plugins/{uuid}/...">` та автоін'єкцією виклику `window.connectElgatoStreamDeckSocket(wsPort, piUuid, 'registerPropertyInspector', infoJson, actionInfoJson)`.

---

## 6. Схема даних і збереження

- Конфігурація зберігається у платформовому каталозі `ProjectDirs::from("dev", "lake", "LakeDeck")`:
  - `state.json` — атомарний запис через `NamedTempFile` + `sync_all()` + `persist()`.
  - `backups/state-YYYYMMDD-HHMMSS.json` — автоматична ротація (останні 10 копій).
  - `assets/` — локальні скопійовані/імпортовані картинки, GIF і звуки.
  - `plugins/<uuid>.sdPlugin/` — розпаковані плагіни.
  - `logs/plugins/<uuid>.log` — захоплені `stdout`/`stderr` і `logMessage`.
- Експорт/імпорт профілів: одиночний ZIP-архів `.lakeprofile` (`profile.json` + усі прикріплені медіа/аудіофайли з автоматичним ремапом шляхів при імпорті).

---

## 7. Навігація та відображення на єдиному OLED 128×64

Оскільки LAKE Macropad 3×3 має **один спільний 128×64 OLED** замість 9 екранів у кнопках:
- **Smart 3×3 Grid:** жовта верхня смуга — `Профіль | Стор. / Папка`, синя зона — 3×3 сітка підписів з інверсною підсвіткою натиснутої клавіші.
- **Feedback Overlay:** короткочасне вікно після натискання/обертання енкодера (іконка/назва/шкала гучності або `OK`/`ERR`).
- **Custom Text:** 1 жовтий заголовок + 3 сині рядки, шрифти `Press Start 2P` або `Jersey 15`.
- **Image / Animated GIF:** попередній ресайз + кроп + дизеринг (`None`, `Threshold`, `Floyd-Steinberg`, `Atkinson`) + інверсія + яскравість/контраст.
- **Screensaver:** анімований піксельний годинник + стрибаючий логотип `LAKE 3x3` (або користувацький GIF/картинка).
