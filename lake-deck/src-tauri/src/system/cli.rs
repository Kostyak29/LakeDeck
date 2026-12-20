use clap::Parser;
use serde_json::json;

pub const UDEV_RULES_CONTENT: &str = r#"# RP2040-Zero (LAKE Macropad 3x3) — CircuitPython / Raspberry Pi VID:PID
SUBSYSTEM=="tty", ATTRS{idVendor}=="2e8a", MODE="0666", GROUP="plugdev"
SUBSYSTEM=="tty", ATTRS{idVendor}=="239a", MODE="0666", GROUP="plugdev"
SUBSYSTEM=="usb", ATTRS{idVendor}=="2e8a", MODE="0666", GROUP="plugdev"
SUBSYSTEM=="usb", ATTRS{idVendor}=="239a", MODE="0666", GROUP="plugdev"
"#;

#[derive(Debug, Parser)]
#[command(name = "lake-deck", version, about = "LAKE Deck — Desktop studio for LAKE Macropad 3x3")]
pub struct CliArgs {
    /// Start minimized in system tray
    #[arg(long)]
    pub minimized: bool,

    /// Query running instance status via Local Control API
    #[arg(long)]
    pub status: bool,

    /// Switch active profile by name or ID
    #[arg(long)]
    pub profile: Option<String>,

    /// Switch active page (0-based index)
    #[arg(long)]
    pub page: Option<usize>,

    /// Set OLED brightness (0..100)
    #[arg(long)]
    pub brightness: Option<u8>,

    /// Put OLED display to sleep
    #[arg(long)]
    pub sleep: bool,

    /// Wake OLED display
    #[arg(long)]
    pub wake: bool,

    /// Format CLI output as JSON
    #[arg(long)]
    pub json: bool,

    /// Print Linux udev rules and exit
    #[arg(long)]
    pub udev_rules: bool,

    /// Local Control API port (default 57117)
    #[arg(long, default_value_t = 57117)]
    pub api_port: u16,
}

impl CliArgs {
    pub fn is_control_command(&self) -> bool {
        self.status
            || self.profile.is_some()
            || self.page.is_some()
            || self.brightness.is_some()
            || self.sleep
            || self.wake
            || self.udev_rules
    }
}

pub fn run_control_command(args: &CliArgs) -> Result<(), String> {
    if args.udev_rules {
        if args.json {
            println!("{}", json!({ "rules": UDEV_RULES_CONTENT }));
        } else {
            println!("{UDEV_RULES_CONTENT}");
        }
        return Ok(());
    }

    let base = format!("http://127.0.0.1:{}", args.api_port);
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(3))
        .build()
        .map_err(|e| e.to_string())?;

    if args.status {
        let resp = client
            .get(format!("{base}/api/v1/status"))
            .send()
            .map_err(|e| format!("LAKE Deck is not running on {base}: {e}"))?;
        let val: serde_json::Value = resp.json().map_err(|e| e.to_string())?;
        if args.json {
            println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
        } else {
            let prof = val["active_profile"]["name"].as_str().unwrap_or("?");
            let page = val["active_page"]["name"].as_str().unwrap_or("?");
            let tr = val["device"]["active_transport"].as_str().unwrap_or("?");
            println!("Profile: {prof} | Page: {page} | Transport: {tr}");
        }
    }

    if let Some(ref name) = args.profile {
        let resp = client
            .post(format!("{base}/api/v1/profile/switch"))
            .json(&json!({"name": name}))
            .send()
            .map_err(|e| e.to_string())?;
        let val: serde_json::Value = resp.json().map_err(|e| e.to_string())?;
        println!("{}", serde_json::to_string(&val).unwrap_or_default());
    }

    if let Some(p) = args.page {
        let resp = client
            .post(format!("{base}/api/v1/page/switch"))
            .json(&json!({"page": p}))
            .send()
            .map_err(|e| e.to_string())?;
        let val: serde_json::Value = resp.json().map_err(|e| e.to_string())?;
        println!("{}", serde_json::to_string(&val).unwrap_or_default());
    }

    if let Some(b) = args.brightness {
        let resp = client
            .post(format!("{base}/api/v1/brightness"))
            .json(&json!({"brightness": b.min(100)}))
            .send()
            .map_err(|e| e.to_string())?;
        let val: serde_json::Value = resp.json().map_err(|e| e.to_string())?;
        println!("{}", serde_json::to_string(&val).unwrap_or_default());
    }

    if args.sleep || args.wake {
        let resp = client
            .post(format!("{base}/api/v1/sleep"))
            .json(&json!({"sleeping": args.sleep}))
            .send()
            .map_err(|e| e.to_string())?;
        let val: serde_json::Value = resp.json().map_err(|e| e.to_string())?;
        println!("{}", serde_json::to_string(&val).unwrap_or_default());
    }

    Ok(())
}
