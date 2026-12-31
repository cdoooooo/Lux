//! Hexgate / Lux `organizer` category UDS plugin binary: `hexgate-organizer-templatenamer`.
//!
//! Implements the pluginhost UDS HTTP contract:
//! - `GET /v1/health`                  (`protocol: "lux-uds.v1"`, `api_version: "vfs.v1"`)
//! - `GET /v1/manifest`                (`category: "organizer"`, `api_version: "vfs.v1"`)
//! - `PUT|PATCH|GET|DELETE /v1/instances/{id}`
//! - `POST /v1/instances/{id}/organizer/naming`   (custom template naming)
//! - `POST /v1/instances/{id}/actions/{action}`  (`preview_name`, `reset_templates`)
//! - `POST /v1/actions/{action}`
//! - `GET /v1/ui-assets/index.html` (and fallback paths) -> embedded sandbox template builder UI
//! - `POST /v1/lifecycle/shutdown`

mod template;

use axum::{
    Router,
    body::Body,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path as FsPath, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use template::{ComputedNaming, TemplateSet};

struct AppState {
    instances: Mutex<HashMap<String, Value>>,
    boot_id: String,
}

#[derive(Debug, Default)]
struct CliArgs {
    socket: Option<PathBuf>,
    watch_stdin: bool,
}

fn parse_args() -> CliArgs {
    let mut out = CliArgs::default();
    let mut iter = std::env::args().skip(1);
    while let Some(arg) = iter.next() {
        if arg == "-socket" || arg == "--socket" {
            out.socket = iter.next().map(PathBuf::from);
        } else if let Some(rest) = arg.strip_prefix("-socket=").or_else(|| arg.strip_prefix("--socket=")) {
            out.socket = Some(PathBuf::from(rest));
        } else if arg == "-watch-stdin" || arg == "--watch-stdin" {
            out.watch_stdin = true;
        }
    }
    out
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn build_manifest() -> Value {
    json!({
        "id": template::PLUGIN_ID,
        "category": "organizer",
        "display_name": "自定义模板命名",
        "version": template::PLUGIN_VERSION,
        "api_version": "vfs.v1",
        "description": "基于自定义模板标签的整理命名插件：支持 {title}、{en_title}、{tmdb-{tmdb_id}}、{season_episode} 等 47 个标签，电影/剧集/季目录与文件名分别模板化。",
        "capabilities": ["organizer.naming/v1"],
        "ui_entry": {
            "enabled": true,
            "entry_path": "index.html",
            "title": "命名模板编辑器",
            "description": "配置电影与剧集的目录、季目录及文件名模板",
            "height": 920,
            "permissions": []
        },
        "actions": [
            { "id": "preview_name", "title": "试算预览" },
            { "id": "reset_templates", "title": "恢复默认模板" }
        ]
    })
}

fn instance_extra(cfg_map: &HashMap<String, Value>, instance_id: &str) -> Value {
    cfg_map
        .get(instance_id)
        .and_then(|v| v.get("extra"))
        .cloned()
        .unwrap_or(Value::Null)
}

async fn health(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let count = state.instances.lock().map(|m| m.len()).unwrap_or(0);
    axum::Json(json!({
        "status": "ok",
        "plugin_id": template::PLUGIN_ID,
        "api_version": "vfs.v1",
        "protocol": "lux-uds.v1",
        "boot_id": state.boot_id,
        "instances": count
    }))
}

async fn manifest() -> impl IntoResponse {
    axum::Json(build_manifest())
}

async fn put_instance(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    axum::Json(body): axum::Json<Value>,
) -> impl IntoResponse {
    if let Ok(mut map) = state.instances.lock() {
        map.insert(id, body);
    }
    axum::Json(json!({ "ok": true }))
}

async fn patch_instance(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    axum::Json(body): axum::Json<Value>,
) -> impl IntoResponse {
    if let Ok(mut map) = state.instances.lock() {
        let entry = map.entry(id).or_insert_with(|| json!({}));
        if let (Some(base), Some(patch)) = (entry.as_object_mut(), body.as_object()) {
            for (k, v) in patch {
                if k == "extra" {
                    let mut extra = base.get("extra").and_then(Value::as_object).cloned().unwrap_or_default();
                    if let Some(extra_patch) = v.as_object() {
                        for (ek, ev) in extra_patch {
                            if ev.is_null() {
                                extra.remove(ek);
                            } else {
                                extra.insert(ek.clone(), ev.clone());
                            }
                        }
                    }
                    base.insert("extra".to_owned(), Value::Object(extra));
                } else {
                    base.insert(k.clone(), v.clone());
                }
            }
        }
    }
    axum::Json(json!({ "ok": true }))
}

async fn get_instance(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Response {
    match state.instances.lock().ok().and_then(|m| m.get(&id).cloned()) {
        Some(val) => axum::Json(val).into_response(),
        None => (StatusCode::NOT_FOUND, axum::Json(json!({ "error": "instance not found" }))).into_response(),
    }
}

async fn delete_instance(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    if let Ok(mut map) = state.instances.lock() {
        map.remove(&id);
    }
    axum::Json(json!({ "ok": true }))
}

fn naming_response_from(computed: ComputedNaming) -> Value {
    json!({
        "file_name": computed.file_name,
        "rel_dir": computed.rel_dir,
        "category": computed.category,
        "is_extra": computed.is_extra
    })
}

async fn organizer_naming(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    axum::Json(req): axum::Json<Value>,
) -> Response {
    let extra = match state.instances.lock() {
        Ok(map) => instance_extra(&map, &id),
        Err(_) => Value::Null,
    };
    let templates = TemplateSet::merge_overlays(&extra, req.get("options").unwrap_or(&Value::Null));
    let parsed = req.get("parsed").cloned().unwrap_or(Value::Null);
    let tmdb = req.get("tmdb").filter(|v| v.is_object());
    let source = req.get("source_file_name").and_then(Value::as_str).unwrap_or("");
    let media_type = req.get("media_type").and_then(Value::as_str).unwrap_or("movie");
    let default_rel_dir = req.get("default_rel_dir").and_then(Value::as_str).unwrap_or("");
    let default_file_name = req.get("default_file_name").and_then(Value::as_str).unwrap_or("output.mkv");
    let default_is_extra = req.get("default_is_extra").and_then(Value::as_bool).unwrap_or(false);

    let computed = template::compute_naming(
        &templates,
        &parsed,
        tmdb,
        source,
        media_type,
        default_rel_dir,
        default_file_name,
        default_is_extra,
    );
    axum::Json(naming_response_from(computed)).into_response()
}

fn sample_inputs(kind: &str) -> (Value, Value, String, String) {
    if kind == "tv" {
        (
            json!({
                "kind": "tv", "title": "Serenity Flow", "year": 2026,
                "season": 1, "episode": 3, "resolution": "1080p",
                "source": "NF", "release_type": "", "video_codec": "H.264",
                "audio_codec": "EAC3", "audio_channels": "5.1",
                "release_group": "XUEYUE", "ext": ".mkv",
                "raw_name": "Serenity.Flow.S01E03.1080p.NF.WEB-DL.x264.EAC3-XUEYUE.mkv"
            }),
            json!({ "tmdb_id": 251889, "title": "宁静之流", "original_title": "Serenity Flow", "year": 2026, "media_type": "tv" }),
            "Serenity.Flow.S01E03.1080p.NF.WEB-DL.x264.EAC3-XUEYUE.mkv".to_owned(),
            "国产剧/宁静之流 (2026)/Season 1".to_owned(),
        )
    } else {
        (
            json!({
                "kind": "movie", "title": "Dune Part Two", "year": 2024,
                "resolution": "2160p", "source": "WEB-DL", "release_type": "",
                "video_codec": "HEVC", "color_depth": "10-bit",
                "hdr_formats": ["DV"], "audio_codec": "TrueHD", "audio_channels": "7.1",
                "release_group": "FRAMESTRO", "ext": ".mkv",
                "raw_name": "Dune.Part.Two.2024.2160p.WEB-DL.TrueHD.7.1.x265-FRAMESTRO.mkv"
            }),
            json!({ "tmdb_id": 693134, "title": "沙丘2", "original_title": "Dune Part Two", "year": 2024, "media_type": "movie" }),
            "Dune.Part.Two.2024.2160p.WEB-DL.TrueHD.7.1.x265-FRAMESTRO.mkv".to_owned(),
            "外语电影/沙丘2 (2024)".to_owned(),
        )
    }
}

fn handle_preview_action(extra: &Value, params: &Value) -> Value {
    let override_templates = params.get("templates").cloned().unwrap_or(Value::Null);
    let templates = TemplateSet::merge_overlays(extra, &override_templates);
    let media_type = params.get("media_type").and_then(Value::as_str).unwrap_or("all");
    let mut results = Vec::new();

    if media_type == "all" || media_type.eq_ignore_ascii_case("movie") {
        let (parsed, tmdb, src, def_rel) = sample_inputs("movie");
        let base_name = template::sanitize_filename("沙丘2 (2024)");
        let fallback_file = format!("{base_name}.mkv");
        let c = template::compute_naming(&templates, &parsed, Some(&tmdb), &src, "movie", &def_rel, &fallback_file, false);
        results.push(json!({
            "label": "电影样例",
            "media_type": "movie",
            "rel_dir": c.rel_dir,
            "file_name": c.file_name
        }));
    }
    if media_type == "all" || media_type.eq_ignore_ascii_case("tv") {
        let (parsed, tmdb, src, def_rel) = sample_inputs("tv");
        let fallback_file = "Serenity Flow - S01E03.mkv".to_owned();
        let c = template::compute_naming(&templates, &parsed, Some(&tmdb), &src, "tv", &def_rel, &fallback_file, false);
        results.push(json!({
            "label": "剧集样例",
            "media_type": "tv",
            "rel_dir": c.rel_dir,
            "file_name": c.file_name
        }));
    }

    // Optional user-supplied source filename + parsed overrides for ad-hoc testing.
    if let Some(custom) = params.get("custom").filter(|v| v.is_object()) {
        let kind = if custom.get("media_type").and_then(Value::as_str) == Some("tv") { "tv" } else { "movie" };
        let (base_parsed, base_tmdb, def_src, def_rel) = sample_inputs(kind);
        let mut parsed = base_parsed;
        if let Some(src_name) = custom.get("source_file_name").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
            let cleaned = src_name.trim().to_owned();
            let title_guess = cleaned
                .rsplit_once('.')
                .map(|(stem, _)| stem)
                .unwrap_or(&cleaned)
                .split('.')
                .next()
                .unwrap_or("Sample")
                .replace(['_', '.'], " ");
            if let Some(obj) = parsed.as_object_mut() {
                obj.insert("raw_name".to_owned(), Value::String(cleaned.clone()));
                obj.insert("title".to_owned(), Value::String(title_guess));
                obj.insert("en_title".to_owned(), Value::String(String::new()));
            }
        }
        if let Some(over) = custom.get("parsed").and_then(Value::as_object) {
            if let Some(obj) = parsed.as_object_mut() {
                for (k, v) in over {
                    obj.insert(k.clone(), v.clone());
                }
            }
        }
        let is_tv = kind == "tv";
        let def_name = custom.get("default_file_name").and_then(Value::as_str).unwrap_or(if is_tv { "fallback - S01E03.mkv" } else { "fallback.mkv" });
        let c = template::compute_naming(
            &templates,
            &parsed,
            custom.get("tmdb").filter(|v| v.is_object()).or(Some(&base_tmdb)),
            custom.get("source_file_name").and_then(Value::as_str).unwrap_or(&def_src),
            kind,
            custom.get("default_rel_dir").and_then(Value::as_str).unwrap_or(&def_rel),
            def_name,
            false,
        );
        results.push(json!({
            "label": "自定义试算",
            "media_type": kind,
            "rel_dir": c.rel_dir,
            "file_name": c.file_name
        }));
    }

    json!({ "ok": true, "data": { "templates": templates, "results": results } })
}

async fn instance_action(
    State(state): State<Arc<AppState>>,
    Path((id, action)): Path<(String, String)>,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    let params = body.get("params").cloned().unwrap_or_else(|| json!({}));
    match action.as_str() {
        "preview_name" => {
            let extra = match state.instances.lock() {
                Ok(map) => instance_extra(&map, &id),
                Err(_) => Value::Null,
            };
            axum::Json(handle_preview_action(&extra, &params)).into_response()
        }
        "reset_templates" => {
            let defaults = TemplateSet::default();
            axum::Json(json!({ "ok": true, "data": { "templates": defaults } })).into_response()
        }
        _ => (
            StatusCode::NOT_FOUND,
            axum::Json(json!({ "ok": false, "error": format!("unknown action: {action}") })),
        )
            .into_response(),
    }
}

async fn global_action(
    State(state): State<Arc<AppState>>,
    Path(action): Path<String>,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    let params = body.get("params").cloned().unwrap_or_else(|| json!({}));
    match action.as_str() {
        "preview_name" => axum::Json(handle_preview_action(&Value::Null, &params)).into_response(),
        "reset_templates" => axum::Json(json!({
            "ok": true,
            "data": { "templates": TemplateSet::default() }
        }))
        .into_response(),
        _ => {
            let _ = state;
            (
                StatusCode::NOT_FOUND,
                axum::Json(json!({ "ok": false, "error": format!("unknown action: {action}") })),
            )
                .into_response()
        }
    }
}

async fn shutdown_notice() -> impl IntoResponse {
    tokio::spawn(async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        std::process::exit(0);
    });
    axum::Json(json!({ "ok": true }))
}

fn html_response() -> Response {
    let mut resp = Response::new(Body::from(include_str!("ui.html")));
    let headers = resp.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    resp
}

fn build_router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/v1/health", get(health))
        .route("/v1/manifest", get(manifest))
        .route(
            "/v1/instances/{id}",
            put(put_instance).patch(patch_instance).get(get_instance).delete(delete_instance),
        )
        .route("/v1/instances/{id}/organizer/naming", post(organizer_naming))
        .route("/v1/instances/{id}/actions/{action}", post(instance_action))
        .route("/v1/actions/{action}", post(global_action))
        .route("/v1/lifecycle/shutdown", post(shutdown_notice))
        .route("/v1/ui-assets/index.html", get(html_response))
        .route("/v1/ui-assets", get(html_response))
        .route("/v1/ui-assets/", get(html_response))
        .route("/", get(html_response))
        .fallback(html_response_fallback)
        .with_state(state)
}

async fn html_response_fallback(uri: axum::http::Uri) -> Response {
    if uri.path().starts_with("/v1/ui-assets/") {
        return html_response();
    }
    (StatusCode::NOT_FOUND, axum::Json(json!({ "error": "not found" }))).into_response()
}

async fn watch_stdin_until_eof() {
    use tokio::io::AsyncReadExt;
    let mut stdin = tokio::io::stdin();
    let mut buf = [0u8; 256];
    loop {
        match stdin.read(&mut buf).await {
            Ok(0) | Err(_) => {
                std::process::exit(0);
            }
            Ok(_) => {}
        }
    }
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            tokio::select! {
                _ = term.recv() => return,
                _ = tokio::signal::ctrl_c() => return,
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

fn build_app_state() -> Arc<AppState> {
    Arc::new(AppState {
        instances: Mutex::new(HashMap::new()),
        boot_id: format!("tn-{}-{}", std::process::id(), now_millis()),
    })
}

#[tokio::main]
async fn main() {
    let args = parse_args();
    #[cfg(unix)]
    {
        let socket = args.socket.clone().unwrap_or_else(|| PathBuf::from("templatenamer.sock"));
        if let Some(parent) = FsPath::new(&socket).parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        if FsPath::new(&socket).exists() {
            let _ = std::fs::remove_file(&socket);
        }
        let listener = match tokio::net::UnixListener::bind(&socket) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("templatenamer: failed to bind UDS socket {}: {e}", socket.display());
                std::process::exit(1);
            }
        };
        let app = build_router(build_app_state());
        if args.watch_stdin {
            tokio::spawn(watch_stdin_until_eof());
        }
        let server = axum::serve(listener, app).with_graceful_shutdown(shutdown_signal());
        if let Err(e) = server.await {
            eprintln!("templatenamer: UDS server error: {e}");
            std::process::exit(1);
        }
    }
    #[cfg(not(unix))]
    {
        eprintln!("templatenamer: organizer naming UDS plugins require a Unix-like OS");
        std::process::exit(1);
    }
}
