#[cfg(test)]
mod tests {
    use lake_deck_lib::hardware::protocol::{
        crc16_ccitt, decode_device_event, encode_frame, DeviceFrameEvent, FrameDecoder,
        CMD_OLED_FRAME_FULL, EVT_INFO, EVT_KEY_DOWN, OLED_FRAME_BYTES,
    };
    use lake_deck_lib::hardware::transport::{DeviceTransport, TransportCommand};
    use lake_deck_lib::hardware::virtual_device::VirtualDeviceTransport;
    use lake_deck_lib::media::dither::{
        diff_oled_pages, encode_bmp_1bit, get_oled_pixel, rgba_to_1bit_oled, set_oled_pixel,
    };
    use lake_deck_lib::media::renderer::{render_key_tile, render_oled_smart_grid};
    use lake_deck_lib::plugins::installer::install_plugin_archive;
    use lake_deck_lib::plugins::ws_server::PluginWsHub;
    use lake_deck_lib::state::models::{
        ActionInstance, DitherAlgorithm, ImageAdjustments, SlotConfig, VisualConfig,
    };
    use lake_deck_lib::state::store::StateStore;
    use futures_util::{SinkExt, StreamExt};
    use image::{Rgba, RgbaImage};
    use serde_json::json;
    use std::path::Path;
    use std::sync::Arc;
    use tokio::sync::broadcast;
    use tokio_tungstenite::connect_async;
    use tokio_tungstenite::tungstenite::Message;

    #[test]
    fn protocol_crc_and_resync_decoder() {
        let payload = [4u8];
        let mut frame = encode_frame(EVT_KEY_DOWN, &payload);
        // Prepend random garbage + fake sync header with bogus length
        let mut stream = vec![0x00, 0xFF, 0xAA, 0x13, 0xAA, 0x55, 0x01, 0xFF, 0xFF];
        stream.append(&mut frame);

        let mut dec = FrameDecoder::new();
        // Feed byte-by-byte to verify partial-read resilience
        let mut decoded = Vec::new();
        for b in stream {
            decoded.extend(dec.feed(&[b]));
        }
        assert_eq!(decoded.len(), 1);
        match decode_device_event(decoded[0].0, decoded[0].1.clone(), None) {
            DeviceFrameEvent::KeyDown(k) => assert_eq!(k, 4),
            other => panic!("unexpected event: {other:?}"),
        }

        // Verify CRC matches known CCITT-FALSE vector "123456789" -> 0x29B1
        assert_eq!(crc16_ccitt(b"123456789"), 0x29B1);

        // Verify INFO decoding
        let mut info_payload = vec![1, 3, 3, 1, 128, 0, 64, 0, 24, 1, 1];
        info_payload.extend_from_slice(b"LakeDeck");
        let info_frame = encode_frame(EVT_INFO, &info_payload);
        let mut dec2 = FrameDecoder::new();
        let res = dec2.feed(&info_frame);
        assert_eq!(res.len(), 1);
        match decode_device_event(res[0].0, res[0].1.clone(), Some("/dev/cu.test".into())) {
            DeviceFrameEvent::Info(i) => {
                assert_eq!(i.rows, 3);
                assert_eq!(i.cols, 3);
                assert_eq!(i.oled_w, 128);
                assert_eq!(i.oled_h, 64);
                assert_eq!(i.led_count, 24);
                assert_eq!(i.name, "LakeDeck");
            }
            other => panic!("expected Info, got {other:?}"),
        }
    }

    #[test]
    fn oled_dither_page_diff_and_bmp() {
        let img = RgbaImage::from_fn(128, 64, |x, y| {
            let v = ((x * 2 + y * 2) % 256) as u8;
            Rgba([v, v, v, 255])
        });
        for alg in [
            DitherAlgorithm::Threshold,
            DitherAlgorithm::FloydSteinberg,
            DitherAlgorithm::Atkinson,
        ] {
            let buf = rgba_to_1bit_oled(
                &img,
                &ImageAdjustments {
                    dither: alg,
                    threshold: 128,
                    ..Default::default()
                },
            );
            assert!(buf.iter().any(|&b| b != 0));
            assert!(buf.iter().any(|&b| b != 0xFF));
        }

        let mut a = [0u8; OLED_FRAME_BYTES];
        let mut b = [0u8; OLED_FRAME_BYTES];
        set_oled_pixel(&mut b, 10, 2, true); // page 0
        set_oled_pixel(&mut b, 50, 60, true); // page 7
        assert!(get_oled_pixel(&b, 10, 2));
        let (mask, delta) = diff_oled_pages(&a, &b);
        assert_eq!(mask, (1 << 0) | (1 << 7));
        assert_eq!(delta.len(), 256);

        a = b;
        let (mask_same, delta_same) = diff_oled_pages(&a, &b);
        assert_eq!(mask_same, 0);
        assert!(delta_same.is_empty());

        let bmp = encode_bmp_1bit(&b);
        assert_eq!(bmp.len(), 1086);
        assert_eq!(&bmp[0..2], b"BM");
        assert_eq!(u32::from_le_bytes([bmp[2], bmp[3], bmp[4], bmp[5]]), 1086);

        // Ensure bundled Press Start 2P & Jersey 15 render cleanly without panic
        let labels: [String; 9] = std::array::from_fn(|i| format!("K{}", i + 1));
        let smart = render_oled_smart_grid("LAKE|MAIN", &labels, 1 << 4, "Press Start 2P", "Press Start 2P");
        assert!(smart.iter().any(|&byte| byte != 0));
        let smart_j15 = render_oled_smart_grid("LAKE|MAIN", &labels, 0, "Jersey 15", "Jersey 15");
        assert!(smart_j15.iter().any(|&byte| byte != 0));

        let tile = render_key_tile(
            &VisualConfig {
                title: "PLAY".into(),
                font: "Jersey 15".into(),
                ..Default::default()
            },
            None,
            None,
        );
        assert_eq!(tile.dimensions(), (144, 144));
        let _ = CMD_OLED_FRAME_FULL;
    }

    #[test]
    fn virtual_device_and_store_roundtrip() {
        let (tx, _rx) = broadcast::channel(16);
        let vdev = VirtualDeviceTransport::new(tx);
        let mut frame = [0u8; OLED_FRAME_BYTES];
        set_oled_pixel(&mut frame, 12, 34, true);
        vdev.send(TransportCommand::OledFrameFull(Box::new(frame))).unwrap();
        assert_eq!(vdev.snapshot().framebuffer, frame);

        // Test RGB USB safety clamp (<= RGB_SAFE_VAL_LIMIT = 220)
        let cfg = lake_deck_lib::state::models::RgbConfig {
            val: 255,
            ..Default::default()
        };
        vdev.send(TransportCommand::RgbConfig(cfg)).unwrap();
        assert_eq!(
            vdev.snapshot().rgb.val,
            lake_deck_lib::state::models::RGB_SAFE_VAL_LIMIT
        );

        let dir = tempfile::tempdir().unwrap();
        let store = StateStore::init_at_dir(dir.path().to_path_buf()).unwrap();
        assert!(!store.snapshot().profiles.is_empty());
        assert!(store.state_path.exists());
        assert!(!store.list_backups().is_empty());

        // Enter folder -> slot 0 auto-Back
        let folder = store.create_folder_at(0, "SUB").unwrap();
        store.enter_folder(folder.id);
        let eff = store.effective_slots();
        match &eff[0] {
            SlotConfig::Action { action } => assert_eq!(action.action_uuid, "builtin.back"),
            _ => panic!("expected auto Back action in folder slot 0"),
        }
    }

    #[test]
    fn sample_plugin_archive_installs_cleanly() {
        let archive = Path::new("../sample-plugins/com.lake.counter.streamDeckPlugin");
        if !archive.exists() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let plugins_dir = dir.path().join("plugins");
        let logs_dir = dir.path().join("logs");
        std::fs::create_dir_all(&plugins_dir).unwrap();
        std::fs::create_dir_all(&logs_dir).unwrap();

        let installed = install_plugin_archive(archive, &plugins_dir, &logs_dir).unwrap();
        assert_eq!(installed.uuid, "com.lake.counter");
        assert_eq!(installed.manifest.actions.len(), 1);
        assert!(installed.manifest.resolve_code_path(&installed.dir).is_some());
    }

    #[tokio::test]
    async fn plugin_ws_sdk_v2_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(StateStore::init_at_dir(dir.path().to_path_buf()).unwrap());
        let act = ActionInstance {
            id: "ctx-123".into(),
            action_uuid: "com.lake.counter.step".into(),
            plugin_uuid: Some("com.lake.counter".into()),
            name: "Pixel Counter".into(),
            controller: "Keypad".into(),
            states: [VisualConfig::default(), VisualConfig::default()],
            active_state: 0,
            settings: json!({"step": 2}),
            long_press: None,
            encoder_hold: Default::default(),
        };
        store
            .set_slot(0, SlotConfig::Action { action: Box::new(act.clone()) })
            .unwrap();

        let hub = PluginWsHub::new(store.clone());
        let port = hub.start_server(0).await;

        let (mut ws, _) = connect_async(format!("ws://127.0.0.1:{port}"))
            .await
            .expect("connect WS");
        ws.send(Message::Text(
            json!({"event": "registerPlugin", "uuid": "com.lake.counter"}).to_string().into(),
        ))
        .await
        .unwrap();

        // Expect deviceDidConnect + willAppear
        let mut saw_will_appear = false;
        for _ in 0..4 {
            if let Some(Ok(Message::Text(txt))) = ws.next().await {
                if txt.contains("willAppear") {
                    saw_will_appear = true;
                    break;
                }
            }
        }
        assert!(saw_will_appear, "plugin should receive willAppear on register");

        // Send setTitle + setSettings
        ws.send(Message::Text(
            json!({
                "event": "setTitle",
                "context": "ctx-123",
                "payload": { "title": "#42" }
            })
            .to_string()
            .into(),
        ))
        .await
        .unwrap();
        ws.send(Message::Text(
            json!({
                "event": "setSettings",
                "context": "ctx-123",
                "payload": { "step": 5, "count": 42 }
            })
            .to_string()
            .into(),
        ))
        .await
        .unwrap();

        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        assert_eq!(
            store.runtime_overrides.get("ctx-123").unwrap().title.as_deref(),
            Some("#42")
        );
        assert_eq!(
            store.find_action_by_context("ctx-123").unwrap().settings["count"],
            42
        );
    }

    #[test]
    fn kmk_combo_translation_preserves_modifiers() {
        use lake_deck_lib::hardware::circuitpy::translate_combo_to_kmk;
        #[cfg(target_os = "macos")]
        assert_eq!(translate_combo_to_kmk("CmdOrCtrl+Shift+Z"), "LGUI+LSHIFT+Z");
        #[cfg(not(target_os = "macos"))]
        assert_eq!(translate_combo_to_kmk("CmdOrCtrl+Shift+Z"), "LCTRL+LSHIFT+Z");
        assert_eq!(translate_combo_to_kmk("Alt+F4"), "LALT+F4");
        assert_eq!(translate_combo_to_kmk("Ctrl+1"), "LCTRL+N1");
        assert_eq!(translate_combo_to_kmk("Ctrl+Shift+Slash"), "LCTRL+LSHIFT+SLSH");
    }

    #[test]
    fn rp2040_full_state_roundtrip_and_asset_pruning() {
        use lake_deck_lib::hardware::circuitpy::{
            load_full_state_from_rp2040, save_full_state_to_rp2040, RP2040_ASSETS_DIR,
            RP2040_STATE_FILE,
        };
        let fake_mount = tempfile::tempdir().unwrap();
        let src_assets = tempfile::tempdir().unwrap();
        let local_cache = tempfile::tempdir().unwrap();

        let icon_src = src_assets.path().join("hero.png");
        std::fs::write(&icon_src, b"fake-png-bytes-1234").unwrap();

        // Create an orphan file that should be pruned on sync
        let rp_assets = fake_mount.path().join(RP2040_ASSETS_DIR);
        std::fs::create_dir_all(&rp_assets).unwrap();
        let orphan = rp_assets.join("stale.png");
        std::fs::write(&orphan, b"old-bytes").unwrap();

        let mut st = lake_deck_lib::state::models::AppStateData::starter_default();
        if let SlotConfig::Action { action } = &mut st.profiles[0].pages[0].slots[0] {
            action.states[0].image_path = Some(icon_src.to_string_lossy().to_string());
        }
        let prof = st.profiles[0].clone();
        let frame = [0xAAu8; OLED_FRAME_BYTES];

        let report = save_full_state_to_rp2040(fake_mount.path(), &st, &prof, &frame).unwrap();
        assert_eq!(report.assets_synced, 1);
        assert!(fake_mount.path().join(RP2040_STATE_FILE).exists());
        assert!(fake_mount.path().join("config.json").exists());
        assert!(fake_mount.path().join("oled.bmp").exists());
        assert!(rp_assets.join("hero.png").exists());
        assert!(!orphan.exists(), "orphan asset should be pruned");

        // Ensure config.json preserved all pages and has led_count + brightness
        let kmk_raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(fake_mount.path().join("config.json")).unwrap())
                .unwrap();
        assert_eq!(kmk_raw["rgb"]["led_count"], 24);
        assert_eq!(kmk_raw["oled"]["brightness"], 85);
        assert_eq!(kmk_raw["layers"].as_array().unwrap().len(), prof.pages.len());

        // Reload state and verify rp2040:// URI cached locally
        let loaded = load_full_state_from_rp2040(fake_mount.path(), local_cache.path())
            .unwrap()
            .expect("should load saved state");
        if let SlotConfig::Action { action } = &loaded.profiles[0].pages[0].slots[0] {
            let p = action.states[0].image_path.as_deref().unwrap();
            assert!(p.contains("hero.png"));
            assert!(Path::new(p).exists(), "asset should be cached locally");
        } else {
            panic!("expected action at slot 0");
        }
    }

    #[test]
    fn serial_command_coalescing_keeps_latest_only() {
        use lake_deck_lib::hardware::protocol::{
            CMD_OLED_BRIGHTNESS, CMD_OLED_FRAME_FULL, CMD_OLED_FRAME_PAGES, CMD_RGB_SET_CONFIG,
        };
        use lake_deck_lib::hardware::serial_cdc::coalesce_commands_to_wire;
        use lake_deck_lib::state::models::RgbConfig;

        let mut cmds = Vec::new();
        for i in 0u8..20 {
            cmds.push(TransportCommand::OledBrightness(i * 10));
            cmds.push(TransportCommand::RgbConfig(RgbConfig {
                enabled: true,
                hue: i,
                sat: 200,
                val: 80,
                ..Default::default()
            }));
            cmds.push(TransportCommand::OledFrameFull(Box::new([i; OLED_FRAME_BYTES])));
        }
        // Overwrite page 0 after the full frame
        cmds.push(TransportCommand::OledFramePages {
            page_mask: 0x01,
            data: vec![0xFEu8; 128],
        });

        let wire = coalesce_commands_to_wire(cmds);
        let mut dec = FrameDecoder::new();
        let frames = dec.feed(&wire);

        assert_eq!(frames.len(), 3, "expected 1 brightness + 1 full OLED + 1 RGB frame");
        assert_eq!(frames[0].0, CMD_OLED_BRIGHTNESS);
        assert_eq!(frames[0].1, vec![190]);
        assert_eq!(frames[1].0, CMD_OLED_FRAME_FULL);
        assert_eq!(frames[1].1.len(), OLED_FRAME_BYTES);
        assert!(frames[1].1[..128].iter().all(|&b| b == 0xFE));
        assert!(frames[1].1[128..].iter().all(|&b| b == 19));
        assert_eq!(frames[2].0, CMD_RGB_SET_CONFIG);
        assert_eq!(frames[2].1[2], 19);

        // Partial page coalescing (pages 0 and 2 only -> 1 OledFramePages frame)
        let partial = coalesce_commands_to_wire(vec![
            TransportCommand::OledFramePages {
                page_mask: 1 << 0,
                data: vec![0x11; 128],
            },
            TransportCommand::OledFramePages {
                page_mask: 1 << 2,
                data: vec![0x22; 128],
            },
            TransportCommand::OledFramePages {
                page_mask: 1 << 0,
                data: vec![0x33; 128],
            },
        ]);
        let mut dec2 = FrameDecoder::new();
        let p_frames = dec2.feed(&partial);
        assert_eq!(p_frames.len(), 1);
        assert_eq!(p_frames[0].0, CMD_OLED_FRAME_PAGES);
        assert_eq!(p_frames[0].1[0], (1 << 0) | (1 << 2));
        assert_eq!(p_frames[0].1.len(), 1 + 256);
        assert!(p_frames[0].1[1..129].iter().all(|&b| b == 0x33));
        assert!(p_frames[0].1[129..257].iter().all(|&b| b == 0x22));
    }

    #[test]
    fn animator_feedback_expiry_does_not_deadlock() {
        use lake_deck_lib::hardware::manager::DeviceManager;
        use lake_deck_lib::media::animator::DisplayAnimator;
        use lake_deck_lib::state::models::DeviceModePreference;

        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(StateStore::init_at_dir(dir.path().to_path_buf()).unwrap());
        store
            .update(|st| {
                st.profiles[0].oled.feedback_overlay = true;
                st.profiles[0].oled.feedback_duration_ms = 300;
            })
            .unwrap();
        let devices = DeviceManager::new(DeviceModePreference::Virtual, None, 24);
        let animator = DisplayAnimator::new(store, devices);

        animator.show_feedback("HOTKEY", "CMD+C", None);
        animator.render_once(false);
        std::thread::sleep(std::time::Duration::from_millis(350));
        // Previously self-deadlocked here due to Rust 2021 `if let` temporary MutexGuard
        animator.render_once(false);
        animator.show_feedback("VOLUME", "UP", Some(0.5));
        animator.render_once(false);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_ansi_keycode_fast_path() {
        use lake_deck_lib::actions::input::mac_ansi_vk_for_char;
        assert_eq!(mac_ansi_vk_for_char('a'), Some(0x00));
        assert_eq!(mac_ansi_vk_for_char('c'), Some(0x08));
        assert_eq!(mac_ansi_vk_for_char('v'), Some(0x09));
        assert_eq!(mac_ansi_vk_for_char('z'), Some(0x06));
        assert_eq!(mac_ansi_vk_for_char('Z'), Some(0x06));
        assert_eq!(mac_ansi_vk_for_char('/'), Some(0x2C));
        assert_eq!(mac_ansi_vk_for_char('1'), Some(0x12));
        assert_eq!(mac_ansi_vk_for_char('0'), Some(0x1D));
        assert_eq!(mac_ansi_vk_for_char('я'), None);
    }

    #[test]
    fn rgb_extended_wire_payload_and_smart_header() {
        use lake_deck_lib::hardware::protocol::CMD_RGB_SET_CONFIG;
        use lake_deck_lib::hardware::serial_cdc::coalesce_commands_to_wire;
        use lake_deck_lib::state::models::{OledConfig, RgbConfig, RgbMode};

        let oled = OledConfig::default();
        assert_eq!(oled.nav_feedback_duration_ms, 400);
        assert_eq!(oled.feedback_duration_ms, 650);
        assert_eq!(oled.smart_grid_header_font, "Press Start 2P");

        let cfg = RgbConfig {
            enabled: true,
            mode: RgbMode::Comet,
            hue: 120,
            sat: 240,
            val: 250, // clamped to 220
            speed: 9,
            reverse: true,
            reactive_flash: true,
            breathe_center: 22,
            effect_length: 7,
            hue2: 33,
            sat2: 199,
            ..Default::default()
        };
        let wire = coalesce_commands_to_wire(vec![TransportCommand::RgbConfig(cfg)]);
        let mut dec = FrameDecoder::new();
        let frames = dec.feed(&wire);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].0, CMD_RGB_SET_CONFIG);
        assert_eq!(
            frames[0].1,
            vec![1, 7, 120, 240, 220, 9, 0b11, 22, 7, 33, 199]
        );
    }

    #[test]
    fn firmware_zip_preview_and_flash_preserves_user_state() {
        use lake_deck_lib::hardware::circuitpy::{flash_firmware_zip, inspect_firmware_zip};
        use std::io::Write;
        use zip::write::SimpleFileOptions;

        let td = tempfile::tempdir().unwrap();
        let zip_path = td.path().join("fw.zip");
        let mount = td.path().join("CIRCUITPY");
        let backups = td.path().join("backups");
        std::fs::create_dir_all(&mount).unwrap();

        // Seed existing firmware + user state
        std::fs::write(mount.join("code.py"), b"# old code").unwrap();
        std::fs::write(mount.join("lake_host.py"), b"# old host").unwrap();
        std::fs::write(mount.join("lake_rgb.py"), b"# old rgb").unwrap();
        std::fs::write(mount.join("lake_state.json"), b"{\"keep\":\"yes\"}").unwrap();

        {
            let f = std::fs::File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = SimpleFileOptions::default();
            zw.start_file("firmware/code.py", opts).unwrap();
            zw.write_all(b"# new code v1.2").unwrap();
            zw.start_file("firmware/lake_host.py", opts).unwrap();
            zw.write_all(b"# new host v1.2").unwrap();
            zw.start_file("firmware/lake_rgb.py", opts).unwrap();
            zw.write_all(b"# new rgb v1.2").unwrap();
            zw.start_file("firmware/lake_state.json", opts).unwrap();
            zw.write_all(b"{\"overwrite\":\"NO\"}").unwrap();
            zw.start_file("__MACOSX/._code.py", opts).unwrap();
            zw.write_all(b"junk").unwrap();
            zw.finish().unwrap();
        }

        let prev = inspect_firmware_zip(&zip_path).unwrap();
        assert!(prev.valid);
        assert_eq!(prev.stripped_prefix.as_deref(), Some("firmware"));
        assert_eq!(prev.files.len(), 3);
        assert_eq!(prev.skipped_protected, vec!["lake_state.json".to_string()]);

        let rep = flash_firmware_zip(&mount, &zip_path, &backups).unwrap();
        assert_eq!(rep.files_written, 3);
        let bp = rep.backup_path.expect("backup zip should be created");
        let bz = zip::ZipArchive::new(std::fs::File::open(bp).unwrap()).unwrap();
        let backed_up: Vec<String> = bz.file_names().map(String::from).collect();
        assert!(backed_up.contains(&"lake_rgb.py".to_string()));
        assert_eq!(std::fs::read_to_string(mount.join("code.py")).unwrap(), "# new code v1.2");
        assert_eq!(std::fs::read_to_string(mount.join("lake_host.py")).unwrap(), "# new host v1.2");
        assert_eq!(std::fs::read_to_string(mount.join("lake_rgb.py")).unwrap(), "# new rgb v1.2");
        assert_eq!(
            std::fs::read_to_string(mount.join("lake_state.json")).unwrap(),
            "{\"keep\":\"yes\"}",
            "user state must never be overwritten by firmware zip"
        );
    }

    #[tokio::test]
    async fn pages_add_rename_and_switch_page_three_page_cycle() {
        use lake_deck_lib::actions::audio::AudioWorker;
        use lake_deck_lib::actions::executor::ActionExecutor;
        use lake_deck_lib::hardware::circuitpy::build_kmk_config_json;
        use lake_deck_lib::hardware::manager::DeviceManager;
        use lake_deck_lib::media::animator::DisplayAnimator;
        use lake_deck_lib::state::models::DeviceModePreference;

        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(StateStore::init_at_dir(dir.path().to_path_buf()).unwrap());
        assert_eq!(store.active_profile().pages.len(), 2);

        let added_idx = store.add_page("PAGE 3").unwrap();
        assert_eq!(added_idx, 2);
        assert_eq!(store.active_profile().pages.len(), 3);
        assert_eq!(store.active_page_index(), 2);

        store.rename_page(2, "STREAM").unwrap();
        assert_eq!(store.active_profile().pages[2].name, "STREAM");

        let next_page_action = ActionInstance::new_builtin(
            "builtin.switch_page",
            "Next Page",
            "PAGE>",
            "#222233",
            json!({"mode": "next"}),
        );
        // Set on slot 8 of Page 1 (idx 0), Page 2 (idx 1), Page 3 (idx 2)
        for p_idx in 0..3 {
            store.switch_page(p_idx).unwrap();
            store
                .set_slot(
                    8,
                    SlotConfig::Action {
                        action: Box::new(next_page_action.clone()),
                    },
                )
                .unwrap();
        }

        let devices = DeviceManager::new(DeviceModePreference::Virtual, None, 24);
        let animator = DisplayAnimator::new(store.clone(), devices.clone());
        let audio = AudioWorker::start();
        let ws_hub = PluginWsHub::new(store.clone());
        let executor = ActionExecutor::new(store.clone(), devices, animator, audio, ws_hub);

        store.switch_page(0).unwrap();
        executor.execute_action(&next_page_action, Some(8)).await;
        assert_eq!(store.active_page_index(), 1, "page 1 -> page 2");

        executor.execute_action(&next_page_action, Some(8)).await;
        assert_eq!(store.active_page_index(), 2, "page 2 -> page 3 (not wrap to 1)");

        executor.execute_action(&next_page_action, Some(8)).await;
        assert_eq!(store.active_page_index(), 0, "page 3 -> page 1 wrap");

        let kmk = build_kmk_config_json(&store.active_profile(), 24);
        let layers = kmk["layers"].as_array().expect("kmk layers array");
        assert_eq!(layers.len(), 3);
        assert_eq!(layers[1]["keys"][8]["type"], "layer");
        assert_eq!(layers[1]["keys"][8]["value"], "2");
    }

    #[test]
    fn smart_grid_header_shows_active_page_or_folder() {
        use lake_deck_lib::media::animator::resolve_smart_grid_header;

        assert_eq!(
            resolve_smart_grid_header("", "LAKE Default", "PAGE 3", None),
            "PAGE 3"
        );
        assert_eq!(
            resolve_smart_grid_header("", "LAKE Default", "MAIN", None),
            "MAIN"
        );
        assert_eq!(
            resolve_smart_grid_header("", "LAKE Default", "MAIN", Some("TOOLS")),
            "TOOLS"
        );
        assert_eq!(
            resolve_smart_grid_header("LakeDeck", "LAKE Default", "MAIN", Some("TOOLS")),
            "TOOLS"
        );
        assert_eq!(
            resolve_smart_grid_header("LakeDeck", "LAKE Default", "MAIN", None),
            "LakeDeck"
        );
        assert_eq!(
            resolve_smart_grid_header("{profile}|{page}", "LAKE Default", "PAGE 3", None),
            "LAKE Default|PAGE 3"
        );
        assert_eq!(
            resolve_smart_grid_header("{profile}|{page}", "LAKE Default", "MAIN", Some("TOOLS")),
            "LAKE Default|TOOLS"
        );
    }

    #[tokio::test]
    async fn encoder_button_bounce_is_debounced() {
        use lake_deck_lib::actions::audio::AudioWorker;
        use lake_deck_lib::actions::executor::ActionExecutor;
        use lake_deck_lib::hardware::manager::DeviceManager;
        use lake_deck_lib::media::animator::DisplayAnimator;
        use lake_deck_lib::state::models::DeviceModePreference;

        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(StateStore::init_at_dir(dir.path().to_path_buf()).unwrap());
        let toggle = ActionInstance::new_builtin(
            "builtin.multi_action_switch",
            "Toggle Test",
            "TOG",
            "#223344",
            json!({"steps_a": [], "steps_b": []}),
        );
        let toggle_id = toggle.id.clone();
        store
            .update(|st| {
                st.profiles[0].encoder.press = Some(toggle);
            })
            .unwrap();

        let devices = DeviceManager::new(DeviceModePreference::Virtual, None, 24);
        let animator = DisplayAnimator::new(store.clone(), devices.clone());
        let audio = AudioWorker::start();
        let ws_hub = PluginWsHub::new(store.clone());
        let executor = ActionExecutor::new(store.clone(), devices, animator, audio, ws_hub);

        // Simulate rapid mechanical bounce on a single encoder click:
        executor.handle_encoder_button(true);
        executor.handle_encoder_button(false);
        executor.handle_encoder_button(true);
        executor.handle_encoder_button(false);
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        assert_eq!(
            store.find_action_by_context(&toggle_id).unwrap().active_state,
            1,
            "bounced second press within 80ms must be ignored so toggle does not revert"
        );

        // After debounce window, a real second press toggles back to state 0:
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        executor.handle_encoder_button(true);
        executor.handle_encoder_button(false);
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        assert_eq!(
            store.find_action_by_context(&toggle_id).unwrap().active_state,
            0,
            "second deliberate press after 80ms must execute"
        );
    }

    #[test]
    fn oled_rotation_90_180_270_rotates_source_before_fit() {
        use image::{Rgba, RgbaImage};
        use lake_deck_lib::media::dither::{get_oled_pixel, rgba_to_1bit_oled, rotate_image_deg};
        use lake_deck_lib::state::models::CropMode;

        // Asymmetric 64x128 portrait image with a bright block in the top-left corner
        let mut src = RgbaImage::from_pixel(64, 128, Rgba([0, 0, 0, 255]));
        for y in 0..16 {
            for x in 0..16 {
                src.put_pixel(x, y, Rgba([255, 255, 255, 255]));
            }
        }
        assert_eq!(rotate_image_deg(&src, 0).dimensions(), (64, 128));
        assert_eq!(rotate_image_deg(&src, 90).dimensions(), (128, 64));
        assert_eq!(rotate_image_deg(&src, 180).dimensions(), (64, 128));
        assert_eq!(rotate_image_deg(&src, 270).dimensions(), (128, 64));

        let mk_adj = |rotation: u16| ImageAdjustments {
            dither: DitherAlgorithm::Threshold,
            threshold: 128,
            crop_mode: CropMode::Stretch,
            rotation,
            blue_zone_only: false,
            ..Default::default()
        };

        let f0 = rgba_to_1bit_oled(&src, &mk_adj(0));
        assert!(get_oled_pixel(&f0, 4, 2)); // top-left

        let f90 = rgba_to_1bit_oled(&src, &mk_adj(90));
        assert!(get_oled_pixel(&f90, 120, 4)); // rotated 90 CW -> top-right

        let f180 = rgba_to_1bit_oled(&src, &mk_adj(180));
        assert!(get_oled_pixel(&f180, 120, 60)); // rotated 180 -> bottom-right

        let f270 = rgba_to_1bit_oled(&src, &mk_adj(270));
        assert!(get_oled_pixel(&f270, 4, 60)); // rotated 270 CW -> bottom-left
    }

    #[test]
    fn oled_blue_zone_only_keeps_yellow_bar_blank() {
        use image::{Rgba, RgbaImage};
        use lake_deck_lib::media::dither::rgba_to_1bit_oled;
        use lake_deck_lib::state::models::CropMode;

        // Solid white 128x64 image — even with Stretch & Floyd-Steinberg, pages 0..1 must stay 0
        let white = RgbaImage::from_pixel(128, 64, Rgba([255, 255, 255, 255]));
        let adj = ImageAdjustments {
            dither: DitherAlgorithm::FloydSteinberg,
            crop_mode: CropMode::Stretch,
            ..Default::default()
        };
        assert!(adj.blue_zone_only, "blue_zone_only should default to true");

        let frame = rgba_to_1bit_oled(&white, &adj);
        assert!(
            frame[..256].iter().all(|&b| b == 0),
            "yellow zone (pages 0..1, y=0..15) must remain completely empty"
        );
        assert!(
            frame[256..].iter().all(|&b| b == 0xFF),
            "blue zone (pages 2..7, y=16..63) must be filled"
        );
    }

    #[test]
    fn updater_parses_repos_versions_and_picks_assets() {
        use lake_deck_lib::system::updater::{
            extract_version_from_text, is_allowed_github_url, is_newer_version,
            normalize_github_repo, parse_version, pick_release_assets, ReleaseAssetInfo,
        };

        assert_eq!(
            normalize_github_repo("https://github.com/kostya/Macropad-Lake.git").unwrap(),
            "kostya/Macropad-Lake"
        );
        assert_eq!(
            normalize_github_repo("kostya/Macropad-Lake/").unwrap(),
            "kostya/Macropad-Lake"
        );
        assert!(normalize_github_repo("not-a-repo").is_err());

        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("1.2"), Some((1, 2, 0)));
        assert_eq!(
            extract_version_from_text("lake-macropad-fw-v1.3.zip"),
            Some((1, 3, 0))
        );
        assert!(is_newer_version("1.0.0", "1.1.0"));
        assert!(!is_newer_version("1.2.0", "1.2.0"));
        assert!(!is_newer_version("1.3.0", "1.2.9"));

        assert!(is_allowed_github_url("https://github.com/a/b/releases/download/v1.2/fw.zip"));
        assert!(is_allowed_github_url("https://objects.githubusercontent.com/xyz"));
        assert!(!is_allowed_github_url("http://evil.example/fw.zip"));
        assert!(!is_allowed_github_url("https://evil.example/fw.zip"));

        let assets = vec![
            ReleaseAssetInfo {
                name: "lake-macropad-fw-v1.3.zip".into(),
                download_url: "https://github.com/a/b/fw.zip".into(),
                size_bytes: 12000,
            },
            ReleaseAssetInfo {
                name: "LAKE.Deck_1.3.0_aarch64.dmg".into(),
                download_url: "https://github.com/a/b/mac-arm.dmg".into(),
                size_bytes: 10_000_000,
            },
            ReleaseAssetInfo {
                name: "LAKE.Deck_1.3.0_x64.msi".into(),
                download_url: "https://github.com/a/b/win.msi".into(),
                size_bytes: 12_000_000,
            },
            ReleaseAssetInfo {
                name: "LAKE.Deck_1.3.0_amd64.AppImage".into(),
                download_url: "https://github.com/a/b/linux.AppImage".into(),
                size_bytes: 15_000_000,
            },
        ];

        let (mac_app, mac_fw) = pick_release_assets(&assets, "macos", "aarch64");
        assert_eq!(mac_app.unwrap().name, "LAKE.Deck_1.3.0_aarch64.dmg");
        assert_eq!(mac_fw.unwrap().name, "lake-macropad-fw-v1.3.zip");

        let (win_app, _) = pick_release_assets(&assets, "windows", "x86_64");
        assert_eq!(win_app.unwrap().name, "LAKE.Deck_1.3.0_x64.msi");

        let (lin_app, _) = pick_release_assets(&assets, "linux", "x86_64");
        assert_eq!(lin_app.unwrap().name, "LAKE.Deck_1.3.0_amd64.AppImage");
    }

    #[tokio::test]
    async fn long_press_runs_arbitrary_action_and_avoids_stale_timer_race() {
        use lake_deck_lib::actions::audio::AudioWorker;
        use lake_deck_lib::actions::executor::ActionExecutor;
        use lake_deck_lib::hardware::manager::DeviceManager;
        use lake_deck_lib::media::animator::DisplayAnimator;
        use lake_deck_lib::state::models::DeviceModePreference;

        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(StateStore::init_at_dir(dir.path().to_path_buf()).unwrap());
        store
            .update(|st| {
                st.settings.long_press_ms = 200;
                st.profiles[0].rgb.enabled = true;
                st.profiles[0].rgb.val = 80;
            })
            .unwrap();

        let lp = ActionInstance::new_builtin(
            "builtin.hardware_rgb",
            "RGB Brightness +",
            "BRI+",
            "#331e3d",
            json!({"command": "brightness_delta", "delta": 25}),
        );
        let lp_id = lp.id.clone();

        let mut act = ActionInstance::new_builtin(
            "builtin.hardware_rgb",
            "RGB Toggle",
            "RGB",
            "#331e3d",
            json!({"command": "toggle"}),
        );
        act.long_press = Some(Box::new(lp));

        store
            .set_slot(0, SlotConfig::Action { action: Box::new(act) })
            .unwrap();

        // Store lookup/update must reach nested long_press actions (e.g. Multi-Action Switch)
        assert!(store.find_action_by_context(&lp_id).is_some());
        store
            .update_action_by_context(&lp_id, |a| a.active_state = 1)
            .unwrap();
        assert_eq!(store.find_action_by_context(&lp_id).unwrap().active_state, 1);

        let devices = DeviceManager::new(DeviceModePreference::Virtual, None, 24);
        let animator = DisplayAnimator::new(store.clone(), devices.clone());
        let audio = AudioWorker::start();
        let ws_hub = PluginWsHub::new(store.clone());
        let executor = ActionExecutor::new(store.clone(), devices, animator, audio, ws_hub);

        // Rapid tap 1 (50ms) -> release -> tap 2 at t=140ms (stale timer from tap 1 wakes at t=200ms)
        executor.handle_key_event(0, true);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        executor.handle_key_event(0, false);
        tokio::time::sleep(std::time::Duration::from_millis(90)).await;
        executor.handle_key_event(0, true);
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        executor.handle_key_event(0, false);
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;

        assert_eq!(
            store.active_profile().rgb.val,
            80,
            "stale timer from first short tap must NOT fire long press on second tap"
        );
        assert!(
            store.active_profile().rgb.enabled,
            "two short toggles should return rgb.enabled to true"
        );

        // Genuine long hold (260ms >= 200ms) executes RGB brightness_delta +25
        executor.handle_key_event(0, true);
        tokio::time::sleep(std::time::Duration::from_millis(260)).await;
        executor.handle_key_event(0, false);
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;

        assert_eq!(store.active_profile().rgb.val, 105);
        assert!(
            store.active_profile().rgb.enabled,
            "releasing after long press must NOT trigger short press toggle"
        );
    }

    #[tokio::test]
    async fn hold_key_and_rotate_encoder_adjusts_live_and_skips_click() {
        use lake_deck_lib::actions::audio::AudioWorker;
        use lake_deck_lib::actions::executor::ActionExecutor;
        use lake_deck_lib::hardware::manager::DeviceManager;
        use lake_deck_lib::media::animator::DisplayAnimator;
        use lake_deck_lib::state::models::{
            DeviceModePreference, EncoderHoldMode, OledMode, RgbMode,
        };

        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(StateStore::init_at_dir(dir.path().to_path_buf()).unwrap());
        store
            .update(|st| {
                st.settings.long_press_ms = 200;
                st.profiles[0].rgb.enabled = true;
                st.profiles[0].rgb.val = 80;
                st.profiles[0].rgb.mode = RgbMode::Breathing;
                st.profiles[0].oled.mode = OledMode::SmartGrid;
            })
            .unwrap();

        // K0: RGB Toggle (auto -> RgbBrightness) + Long Press that MUST be cancelled when dial turns
        let mut rgb_key = ActionInstance::new_builtin(
            "builtin.hardware_rgb",
            "RGB Toggle",
            "RGB",
            "#331e3d",
            json!({"command": "toggle"}),
        );
        rgb_key.long_press = Some(Box::new(ActionInstance::new_builtin(
            "builtin.hardware_rgb",
            "Set Static",
            "STAT",
            "#331e3d",
            json!({"command": "set_mode", "mode": "static"}),
        )));
        store
            .set_slot(0, SlotConfig::Action { action: Box::new(rgb_key) })
            .unwrap();

        // K1: OLED Cycle Mode (auto -> OledMode)
        store
            .set_slot(
                1,
                SlotConfig::Action {
                    action: Box::new(ActionInstance::new_builtin(
                        "builtin.hardware_oled",
                        "OLED Mode",
                        "OLED",
                        "#1d2b3b",
                        json!({"command": "cycle_mode"}),
                    )),
                },
            )
            .unwrap();

        // K2: Soundboard Clip (auto -> SoundVolume)
        let sfx = ActionInstance::new_builtin(
            "builtin.soundboard",
            "Airhorn",
            "SFX",
            "#3b1d2f",
            json!({"path": "", "volume": 0.85, "stop_all": false}),
        );
        let sfx_id = sfx.id.clone();
        store
            .set_slot(2, SlotConfig::Action { action: Box::new(sfx) })
            .unwrap();

        // K3: Hotkey with explicit override -> RgbHue
        let mut hue_key = ActionInstance::new_builtin(
            "builtin.hotkey",
            "Copy",
            "COPY",
            "#1f332c",
            json!({"combo": "CmdOrCtrl+C"}),
        );
        hue_key.encoder_hold = EncoderHoldMode::RgbHue;
        store
            .set_slot(3, SlotConfig::Action { action: Box::new(hue_key) })
            .unwrap();

        let devices = DeviceManager::new(DeviceModePreference::Virtual, None, 24);
        let animator = DisplayAnimator::new(store.clone(), devices.clone());
        let audio = AudioWorker::start();
        let ws_hub = PluginWsHub::new(store.clone());
        let executor = ActionExecutor::new(store.clone(), devices, animator, audio, ws_hub);

        // Hold K0 (RGB), turn encoder +2 then -1 -> 80 + 24 - 12 = 92; hold past long_press_ms
        executor.handle_key_event(0, true);
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        executor.handle_encoder_rotate(2);
        executor.handle_encoder_rotate(-1);
        tokio::time::sleep(std::time::Duration::from_millis(240)).await;
        executor.handle_key_event(0, false);
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;

        assert_eq!(store.active_profile().rgb.val, 92);
        assert!(
            store.active_profile().rgb.enabled,
            "releasing after hold+turn must NOT toggle RGB off"
        );
        assert_eq!(
            store.active_profile().rgb.mode,
            RgbMode::Breathing,
            "turning encoder while held must cancel pending long_press"
        );

        // Hold K1 (OLED Mode) + turn +1 -> CustomText
        executor.handle_key_event(1, true);
        executor.handle_encoder_rotate(1);
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        executor.handle_key_event(1, false);
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        assert_eq!(store.active_profile().oled.mode, OledMode::CustomText);

        // Hold K2 (Soundboard) + turn +2 -> volume 0.85 + 0.10 = 0.95
        executor.handle_key_event(2, true);
        executor.handle_encoder_rotate(2);
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        executor.handle_key_event(2, false);
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        let vol = store.find_action_by_context(&sfx_id).unwrap().settings["volume"]
            .as_f64()
            .unwrap();
        assert!((vol - 0.95).abs() < 0.001, "expected 0.95, got {vol}");

        // Hold K3 (explicit RgbHue override) + turn +1 -> hue 200 -> 208
        let prev_hue = store.active_profile().rgb.hue;
        executor.handle_key_event(3, true);
        executor.handle_encoder_rotate(1);
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        executor.handle_key_event(3, false);
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        assert_eq!(store.active_profile().rgb.hue, prev_hue.wrapping_add(8));
    }

    #[test]
    fn smart_grid_renders_folder_tab_and_fits_five_char_labels() {
        use lake_deck_lib::media::renderer::render_oled_smart_grid_with_folders;

        let labels: [String; 9] = [
            "PREV", "PLAY", "NEXT", "COPY", "PASTE", "UNDO", "WORK", "TOOLS", "PAGE>",
        ]
        .map(String::from);

        let frame = render_oled_smart_grid_with_folders(
            "MAIN",
            &labels,
            0,
            1 << 7,
            "Press Start 2P",
            "Press Start 2P",
        );

        // Folder cell 7 (r=2, c=1): x0 = 43, y0 = 49 -> notched 5x3 tab at top-left
        assert!(get_oled_pixel(&frame, 43, 49));
        assert!(get_oled_pixel(&frame, 47, 49));
        assert!(
            !get_oled_pixel(&frame, 44, 50),
            "folder tab interior should stay dark for hollow notch"
        );
        // Rightmost column (PAGE>, x0=85..125) must stay inside borders and contain crisp glyphs
        assert!(get_oled_pixel(&frame, 85, 55)); // left border
        assert!(get_oled_pixel(&frame, 125, 55)); // right border
        assert!(!get_oled_pixel(&frame, 84, 55)); // gap between K8 and K9
        assert!(!get_oled_pixel(&frame, 126, 55)); // outer right margin
        let mut k9_lit = 0usize;
        for y in 51..62 {
            for x in 87..124 {
                if get_oled_pixel(&frame, x, y) {
                    k9_lit += 1;
                }
            }
        }
        assert!(k9_lit > 60, "expected full PAGE> label inside K9, got {k9_lit} lit px");

        if let Ok(dump_path) = std::env::var("LAKE_DUMP_OLED") {
            let mut img = RgbaImage::from_pixel(128 * 4, 64 * 4, Rgba([5, 6, 10, 255]));
            for y in 0..64 {
                let col = if y < 16 {
                    Rgba([255, 216, 77, 255])
                } else {
                    Rgba([79, 212, 255, 255])
                };
                for x in 0..128 {
                    if get_oled_pixel(&frame, x, y) {
                        for dy in 0..4 {
                            for dx in 0..4 {
                                img.put_pixel((x * 4 + dx) as u32, (y * 4 + dy) as u32, col);
                            }
                        }
                    }
                }
            }
            img.save(dump_path).unwrap();
        }
    }

    #[tokio::test]
    async fn folder_back_release_does_not_trigger_root_slot_action() {
        use lake_deck_lib::actions::audio::AudioWorker;
        use lake_deck_lib::actions::executor::ActionExecutor;
        use lake_deck_lib::hardware::manager::DeviceManager;
        use lake_deck_lib::media::animator::DisplayAnimator;
        use lake_deck_lib::state::models::DeviceModePreference;

        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(StateStore::init_at_dir(dir.path().to_path_buf()).unwrap());
        // Put an adjustable RGB toggle (deferred to key_up!) at root K0, and a folder at root K7
        store
            .update(|st| {
                st.profiles[0].rgb.enabled = true;
            })
            .unwrap();
        store
            .set_slot(
                0,
                SlotConfig::Action {
                    action: Box::new(ActionInstance::new_builtin(
                        "builtin.hardware_rgb",
                        "RGB Toggle",
                        "RGB",
                        "#331e3d",
                        json!({"command": "toggle"}),
                    )),
                },
            )
            .unwrap();
        let folder = store.create_folder_at(7, "TOOLS").unwrap();

        let devices = DeviceManager::new(DeviceModePreference::Virtual, None, 24);
        let animator = DisplayAnimator::new(store.clone(), devices.clone());
        let audio = AudioWorker::start();
        let ws_hub = PluginWsHub::new(store.clone());
        let executor = ActionExecutor::new(store.clone(), devices, animator, audio, ws_hub);

        // Enter folder, then tap K0 (auto Back)
        store.enter_folder(folder.id);
        assert!(!store.current_breadcrumb().is_empty());

        executor.handle_key_event(0, true);
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
        executor.handle_key_event(0, false);
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;

        assert!(store.current_breadcrumb().is_empty(), "should have exited folder");
        assert!(
            store.active_profile().rgb.enabled,
            "releasing Back inside folder must NOT trigger root K0 action"
        );
    }
}
