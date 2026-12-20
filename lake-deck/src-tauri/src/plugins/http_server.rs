use crate::actions::executor::ActionExecutor;
use crate::hardware::manager::DeviceManager;
use crate::media::animator::DisplayAnimator;
use crate::plugins::process::PluginProcessManager;
use crate::state::store::StateStore;
use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use std::fs;
use std::path::Path as FsPath;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use tokio::net::TcpListener;
use tower_http::cors::CorsLayer;

#[derive(Clone)]
pub struct HttpApiState {
    pub store: Arc<StateStore>,
    pub devices: Arc<DeviceManager>,
    pub animator: Arc<DisplayAnimator>,
    pub executor: Arc<ActionExecutor>,
    pub plugins: Arc<PluginProcessManager>,
    pub ws_port: u16,
    pub app_handle: Option<AppHandle>,
}

pub async fn start_http_server(preferred_port: u16, state: HttpApiState) -> u16 {
    let app = Router::new()
        // Plugin assets & Property Inspector bridge (Axum 0.8 {param} syntax!)
        .route("/plugins/{uuid}/{*path}", get(serve_plugin_asset))
        .route("/assets/{filename}", get(serve_managed_asset))
        .route("/pi/{uuid}/{context}", get(serve_property_inspector))
        // Local Control API (CLI & external automation)
        .route("/api/v1/status", get(api_status))
        .route("/api/v1/profiles", get(api_profiles))
        .route("/api/v1/profile/switch", post(api_switch_profile))
        .route("/api/v1/page/switch", post(api_switch_page))
        .route("/api/v1/brightness", post(api_brightness))
        .route("/api/v1/sleep", post(api_sleep))
        .route("/api/v1/trigger", post(api_trigger))
        .layer(CorsLayer::permissive())
        .with_state(state);

    let listener = match TcpListener::bind(("127.0.0.1", preferred_port)).await {
        Ok(l) => l,
        Err(_) => TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind ephemeral HTTP port"),
    };
    let port = listener.local_addr().unwrap().port();
    tracing::info!("Plugin HTTP + Local Control API listening on http://127.0.0.1:{port}");
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    port
}

fn is_safe_rel_path(rel: &str) -> bool {
    !rel.is_empty()
        && !rel.contains("..")
        && !rel.starts_with('/')
        && !rel.starts_with('\\')
        && !rel.contains(':')
}

async fn serve_plugin_asset(
    State(st): State<HttpApiState>,
    Path((uuid, rel_path)): Path<(String, String)>,
) -> Response {
    if !is_safe_rel_path(&rel_path) {
        return (StatusCode::FORBIDDEN, "Forbidden").into_response();
    }
    let Some(plugin) = st.plugins.installed.get(&uuid) else {
        return (StatusCode::NOT_FOUND, "Plugin not found").into_response();
    };
    let full = plugin.dir.join(rel_path.trim_start_matches('/'));
    if !full.exists() || !full.is_file() {
        return (StatusCode::NOT_FOUND, "Asset not found").into_response();
    }
    match fs::read(&full) {
        Ok(bytes) => {
            let mime = mime_from_path(&full);
            ([(header::CONTENT_TYPE, mime)], bytes).into_response()
        }
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "Read error").into_response(),
    }
}

async fn serve_property_inspector(
    State(st): State<HttpApiState>,
    Path((uuid, context)): Path<(String, String)>,
) -> Response {
    let Some(plugin) = st.plugins.installed.get(&uuid) else {
        return (StatusCode::NOT_FOUND, "Plugin not found").into_response();
    };
    let action = st.store.find_action_by_context(&context);
    let action_uuid = action
        .as_ref()
        .map(|a| a.action_uuid.as_str())
        .unwrap_or("");
    let Some(pi_rel) = plugin.manifest.resolve_pi_path(action_uuid) else {
        return Html("<html><body style='background:#161422;color:#9892b0;font-family:monospace;padding:16px'>No Property Inspector for this action.</body></html>").into_response();
    };
    if !is_safe_rel_path(&pi_rel) {
        return (StatusCode::FORBIDDEN, "Forbidden").into_response();
    }
    let full = plugin.dir.join(pi_rel.trim_start_matches('/'));
    let Ok(raw_html) = fs::read_to_string(&full) else {
        return (StatusCode::NOT_FOUND, "Property Inspector HTML not found").into_response();
    };

    let pi_dir = std::path::Path::new(&pi_rel)
        .parent()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    let base_href = if pi_dir.is_empty() {
        format!("/plugins/{uuid}/")
    } else {
        format!("/plugins/{uuid}/{pi_dir}/")
    };

    let info_json = st.plugins.build_info_json();
    let action_info_json = json!({
        "action": action_uuid,
        "context": context,
        "device": "lake-macropad-3x3",
        "payload": {
            "settings": action.as_ref().map(|a| a.settings.clone()).unwrap_or_else(|| json!({})),
            "coordinates": { "column": 0, "row": 0 }
        }
    })
    .to_string();

    let pi_uuid = format!("pi:{context}");
    let injected = format!(
        r#"<base href="{base_href}">
<script>
(function() {{
  const __info = {info_json};
  const __actionInfo = {action_info_json};
  function __lakeBootPI() {{
    if (typeof window.connectElgatoStreamDeckSocket === 'function') {{
      window.connectElgatoStreamDeckSocket({ws_port}, {pi_uuid_js}, 'registerPropertyInspector', JSON.stringify(__info), JSON.stringify(__actionInfo));
    }}
  }}
  if (document.readyState === 'loading') {{
    document.addEventListener('DOMContentLoaded', () => setTimeout(__lakeBootPI, 30));
  }} else {{
    setTimeout(__lakeBootPI, 30);
  }}
}})();
</script>"#,
        base_href = base_href,
        info_json = info_json,
        action_info_json = action_info_json,
        ws_port = st.ws_port,
        pi_uuid_js = serde_json::to_string(&pi_uuid).unwrap_or_default()
    );

    let html = if raw_html.contains("</head>") {
        raw_html.replacen("</head>", &format!("{injected}\n</head>"), 1)
    } else {
        format!("{injected}\n{raw_html}")
    };
    Html(html).into_response()
}

async fn serve_managed_asset(
    State(st): State<HttpApiState>,
    Path(filename): Path<String>,
) -> Response {
    if filename.contains("..") || filename.contains('/') || filename.contains('\\') {
        return (StatusCode::FORBIDDEN, "Forbidden").into_response();
    }
    let full = st.store.assets_dir.join(&filename);
    if !full.exists() || !full.is_file() {
        return (StatusCode::NOT_FOUND, "Asset not found").into_response();
    }
    match fs::read(&full) {
        Ok(bytes) => {
            let mime = mime_from_path(&full);
            ([(header::CONTENT_TYPE, mime)], bytes).into_response()
        }
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "Read error").into_response(),
    }
}

fn mime_from_path(path: &FsPath) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        _ => "application/octet-stream",
    }
}

async fn api_status(State(st): State<HttpApiState>) -> impl IntoResponse {
    let prof = st.store.active_profile();
    let page_idx = st.store.active_page_index();
    let dev = st.devices.status();
    Json(json!({
        "ok": true,
        "device": dev,
        "active_profile": { "id": prof.id, "name": prof.name },
        "active_page": {
            "index": page_idx,
            "name": prof.pages.get(page_idx).map(|p| p.name.clone()).unwrap_or_default(),
            "count": prof.pages.len()
        },
        "plugins_installed": st.plugins.list().len(),
        "ws_port": st.ws_port,
    }))
}

async fn api_profiles(State(st): State<HttpApiState>) -> impl IntoResponse {
    let snap = st.store.snapshot();
    let list: Vec<_> = snap
        .profiles
        .into_iter()
        .map(|p| json!({ "id": p.id, "name": p.name, "pages": p.pages.len() }))
        .collect();
    Json(json!({ "ok": true, "profiles": list, "active_profile_id": snap.active_profile_id }))
}

#[derive(Deserialize)]
struct SwitchProfileBody {
    id: Option<String>,
    name: Option<String>,
}

async fn api_switch_profile(
    State(st): State<HttpApiState>,
    Json(body): Json<SwitchProfileBody>,
) -> impl IntoResponse {
    let snap = st.store.snapshot();
    let target = body.id.or_else(|| {
        body.name.and_then(|n| {
            snap.profiles
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(&n))
                .map(|p| p.id.clone())
        })
    });
    let Some(pid) = target else {
        return (StatusCode::NOT_FOUND, Json(json!({"ok": false, "error": "Profile not found"})));
    };
    match st.store.switch_profile(&pid) {
        Ok(prof) => {
            st.devices.set_brightness(prof.oled.brightness);
            st.devices.set_flip(prof.oled.flip);
            st.devices.set_rgb(prof.rgb.clone());
            st.animator.render_once(false);
            if let Some(ref app) = st.app_handle {
                let _ = app.emit("state-updated", ());
            }
            (StatusCode::OK, Json(json!({"ok": true, "profile": prof.name})))
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({"ok": false, "error": e.to_string()}))),
    }
}

#[derive(Deserialize)]
struct SwitchPageBody {
    page: Option<usize>,
    delta: Option<isize>,
}

async fn api_switch_page(
    State(st): State<HttpApiState>,
    Json(body): Json<SwitchPageBody>,
) -> impl IntoResponse {
    let count = st.store.active_profile().pages.len().max(1);
    let cur = st.store.active_page_index() as isize;
    let target = if let Some(p) = body.page {
        p
    } else if let Some(d) = body.delta {
        (cur + d).rem_euclid(count as isize) as usize
    } else {
        (cur as usize + 1) % count
    };
    match st.store.switch_page(target) {
        Ok(idx) => {
            st.animator.render_once(false);
            if let Some(ref app) = st.app_handle {
                let _ = app.emit("state-updated", ());
            }
            Json(json!({"ok": true, "page": idx}))
        }
        Err(e) => Json(json!({"ok": false, "error": e.to_string()})),
    }
}

#[derive(Deserialize)]
struct BrightnessBody {
    brightness: u8,
}

async fn api_brightness(
    State(st): State<HttpApiState>,
    Json(body): Json<BrightnessBody>,
) -> impl IntoResponse {
    let b = body.brightness.min(100);
    st.devices.set_brightness(b);
    let _ = st.store.update(|s| {
        if let Some(p) = s.profiles.iter_mut().find(|p| p.id == s.active_profile_id) {
            p.oled.brightness = b;
        }
    });
    if let Some(ref app) = st.app_handle {
        let _ = app.emit("state-updated", ());
    }
    Json(json!({"ok": true, "brightness": b}))
}

#[derive(Deserialize)]
struct SleepBody {
    #[allow(dead_code)]
    sleeping: bool,
}

async fn api_sleep(
    State(st): State<HttpApiState>,
    Json(_body): Json<SleepBody>,
) -> impl IntoResponse {
    st.devices.set_sleeping(false);
    st.animator.render_once(true);
    Json(json!({"ok": true, "sleeping": false, "disabled": true}))
}

#[derive(Deserialize)]
struct TriggerBody {
    key: Option<u8>,
    encoder_delta: Option<i8>,
    encoder_press: Option<bool>,
}

async fn api_trigger(
    State(st): State<HttpApiState>,
    Json(body): Json<TriggerBody>,
) -> impl IntoResponse {
    if let Some(k) = body.key {
        st.executor.handle_key_event(k, true);
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
        st.executor.handle_key_event(k, false);
    }
    if let Some(d) = body.encoder_delta {
        st.executor.handle_encoder_rotate(d);
    }
    if body.encoder_press == Some(true) {
        st.executor.handle_encoder_button(true);
        st.executor.handle_encoder_button(false);
    }
    Json(json!({"ok": true}))
}
