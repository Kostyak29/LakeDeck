import { invoke } from "@tauri-apps/api/core";
import type {
  ActionInstance,
  AppSettings,
  DeviceModePreference,
  EncoderConfig,
  FirmwareFlashReport,
  FirmwareZipPreview,
  FullUiSnapshot,
  OledConfig,
  OtaCheckResult,
  RgbConfig,
  VisualConfig,
  WallpaperConfig,
} from "./types";

export const api = {
  getSnapshot: () => invoke<FullUiSnapshot>("get_snapshot"),
  setDeviceMode: (mode: DeviceModePreference) =>
    invoke<FullUiSnapshot>("set_device_mode", { mode }),
  setOledBrightness: (brightness: number) =>
    invoke<FullUiSnapshot>("set_oled_brightness", { brightness }),
  setOledBrightnessLive: (brightness: number) =>
    invoke<void>("set_oled_brightness_live", { brightness }),
  updateRgbLive: (rgb: RgbConfig) =>
    invoke<void>("update_rgb_live", { rgb }),
  updateOledLive: (oled: OledConfig) =>
    invoke<void>("update_oled_live", { oled }),
  setSleeping: (sleeping: boolean) =>
    invoke<FullUiSnapshot>("set_sleeping", { sleeping }),
  syncCircuitpy: () => invoke<string>("sync_circuitpy"),
  loadFromRp2040: () => invoke<FullUiSnapshot>("load_from_rp2040"),
  refreshSerialPorts: () => invoke<string[]>("refresh_serial_ports"),
  rebootMacropad: () => invoke<string>("reboot_macropad"),
  simulateKey: (keyIdx: number, down: boolean) =>
    invoke<void>("simulate_key_event", { keyIdx, down }),
  simulateEncoderRotate: (delta: number) =>
    invoke<void>("simulate_encoder_rotate", { delta }),
  simulateEncoderPress: (down: boolean) =>
    invoke<void>("simulate_encoder_press", { down }),
  triggerSlotTest: (slotIndex: number) =>
    invoke<void>("trigger_slot_test", { slotIndex }),
  triggerSlotLongTest: (slotIndex: number) =>
    invoke<void>("trigger_slot_long_test", { slotIndex }),

  switchProfile: (profileId: string) =>
    invoke<FullUiSnapshot>("switch_profile", { profileId }),
  createProfile: (name: string) =>
    invoke<FullUiSnapshot>("create_profile", { name }),
  duplicateProfile: (profileId: string) =>
    invoke<FullUiSnapshot>("duplicate_profile", { profileId }),
  updateProfileMeta: (profileId: string, name: string, linkedApps: string[]) =>
    invoke<FullUiSnapshot>("update_profile_meta", { profileId, name, linkedApps }),
  deleteProfile: (profileId: string) =>
    invoke<FullUiSnapshot>("delete_profile", { profileId }),

  switchPage: (pageIndex: number) =>
    invoke<FullUiSnapshot>("switch_page", { pageIndex }),
  addPage: (name: string) => invoke<FullUiSnapshot>("add_page", { name }),
  deletePage: (pageIndex: number) =>
    invoke<FullUiSnapshot>("delete_page", { pageIndex }),
  renamePage: (pageIndex: number, name: string) =>
    invoke<FullUiSnapshot>("rename_page", { pageIndex, name }),

  enterFolder: (folderId: string) =>
    invoke<FullUiSnapshot>("enter_folder", { folderId }),
  exitFolder: () => invoke<FullUiSnapshot>("exit_folder"),

  setSlotAction: (slotIndex: number, action: ActionInstance) =>
    invoke<FullUiSnapshot>("set_slot_action", { slotIndex, action }),
  createFolderSlot: (slotIndex: number, name: string) =>
    invoke<FullUiSnapshot>("create_folder_slot", { slotIndex, name }),
  clearSlot: (slotIndex: number) =>
    invoke<FullUiSnapshot>("clear_slot", { slotIndex }),
  swapSlots: (from: number, to: number) =>
    invoke<FullUiSnapshot>("swap_slots", { from, to }),
  toggleStickySlot: (slotIndex: number) =>
    invoke<FullUiSnapshot>("toggle_sticky_slot", { slotIndex }),
  updateFolderVisual: (slotIndex: number, name: string, visual: VisualConfig) =>
    invoke<FullUiSnapshot>("update_folder_visual", { slotIndex, name, visual }),
  updateActionSettings: (contextId: string, action: ActionInstance) =>
    invoke<FullUiSnapshot>("update_action_settings", { contextId, action }),
  updateEncoderConfig: (encoder: EncoderConfig) =>
    invoke<FullUiSnapshot>("update_encoder_config", { encoder }),
  updateOledConfig: (oled: OledConfig) =>
    invoke<FullUiSnapshot>("update_oled_config", { oled }),
  updateRgbConfig: (rgb: RgbConfig) =>
    invoke<FullUiSnapshot>("update_rgb_config", { rgb }),
  updatePageWallpaper: (wallpaper: WallpaperConfig) =>
    invoke<FullUiSnapshot>("update_page_wallpaper", { wallpaper }),
  updateAppSettings: (settings: AppSettings) =>
    invoke<FullUiSnapshot>("update_app_settings", { settings }),

  importMediaFile: (path: string) =>
    invoke<string>("import_media_file", { path }),
  testPlayAudio: (path: string, volume: number) =>
    invoke<void>("test_play_audio", { path, volume }),
  stopAllAudio: () => invoke<void>("stop_all_audio"),
  testWebhook: (settings: Record<string, any>) =>
    invoke<string>("test_webhook", { settings }),

  exportProfile: (profileId: string, destPath: string) =>
    invoke<string>("export_profile", { profileId, destPath }),
  importProfile: (srcPath: string) =>
    invoke<FullUiSnapshot>("import_profile", { srcPath }),

  installPlugin: (archivePath: string) =>
    invoke<FullUiSnapshot>("install_plugin", { archivePath }),
  setPluginEnabled: (uuid: string, enabled: boolean) =>
    invoke<FullUiSnapshot>("set_plugin_enabled", { uuid, enabled }),
  uninstallPlugin: (uuid: string) =>
    invoke<FullUiSnapshot>("uninstall_plugin", { uuid }),
  readPluginLog: (uuid: string) =>
    invoke<string>("read_plugin_log", { uuid }),
  getUdevRules: () => invoke<string>("get_udev_rules"),
  previewFirmwareZip: (zipPath: string) =>
    invoke<FirmwareZipPreview>("preview_firmware_zip", { zipPath }),
  flashFirmwareZip: (zipPath: string) =>
    invoke<FirmwareFlashReport>("flash_firmware_zip", { zipPath }),
  checkGithubUpdates: (repo?: string) =>
    invoke<OtaCheckResult>("check_github_updates", { repo }),
  otaUpdateFirmware: (downloadUrl: string, assetName: string) =>
    invoke<FirmwareFlashReport>("ota_update_firmware", { downloadUrl, assetName }),
  otaDownloadAppUpdate: (downloadUrl: string, assetName: string) =>
    invoke<string>("ota_download_app_update", { downloadUrl, assetName }),
};
