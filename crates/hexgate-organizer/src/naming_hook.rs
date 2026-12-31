//! Generic organizer naming hook (`organizer.naming`).
//!
//! When a task binds a naming plugin instance via its `extra` fields
//! (`organizer_naming_plugin` + `organizer_naming_instance`), the host computes the
//! native target path first and then asks the external plugin to return a file name
//! (and optionally a relative sub-directory) under that task's destination root.
//!
//! The host keeps strict ownership of path safety:
//! - plugins never receive the destination root and never return absolute paths;
//! - returned file names may not contain path separators or traversal components;
//! - relative directories are validated segment-by-segment (`..`, `.`, empty segments
//!   and leading slashes are rejected) before being joined to the destination root.

use std::path::{Path, PathBuf};

use hexgate_core::{normalize_cloud_path, HexError, OrganizerConfig, OrganizerTaskConfig, Result};
use serde::{Deserialize, Serialize};

use crate::naming::TargetPathPlan;
use crate::parser::{MediaKind, ParsedMedia};
use crate::tmdb::TmdbMatch;

/// Protocol identifier carried in `organizer.naming` requests.
pub const ORGANIZER_NAMING_API_VERSION: &str = "organizer.naming/v1";

/// Task `extra` key for the naming plugin ID (stored in `OrganizerTaskConfig::extra`).
pub const ORGANIZER_NAMING_PLUGIN_KEY: &str = "organizer_naming_plugin";
/// Task `extra` key for the plugin instance ID.
pub const ORGANIZER_NAMING_INSTANCE_KEY: &str = "organizer_naming_instance";
/// Optional task `extra` key for opaque task-level JSON options passed to the plugin.
pub const ORGANIZER_NAMING_OPTIONS_KEY: &str = "organizer_naming_options";

/// Active binding from an organizer task to a naming plugin instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrganizerNamingBinding {
    pub plugin_id: String,
    pub instance_id: String,
}

/// Strict plugin ID check matching pluginhost's binary lookup rules (`^[a-z0-9][a-z0-9_-]{0,31}$`
/// after lowercasing and stripping an optional `org.hexgate.` prefix).
pub fn normalize_naming_plugin_id(raw: &str) -> Option<String> {
    let lower = raw.trim().to_ascii_lowercase();
    let id = lower.strip_prefix("org.hexgate.").unwrap_or(&lower);
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > 32 {
        return None;
    }
    if !(bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
        return None;
    }
    if !bytes
        .iter()
        .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    {
        return None;
    }
    Some(id.to_owned())
}

/// Extracts the active naming plugin binding from `task.extra`.
/// Returns `None` (native naming) unless both plugin ID and instance ID are valid and non-empty.
pub fn organizer_naming_binding(task: &OrganizerTaskConfig) -> Option<OrganizerNamingBinding> {
    let raw_plugin = task.extra.get(ORGANIZER_NAMING_PLUGIN_KEY)?.as_str()?;
    let plugin_id = normalize_naming_plugin_id(raw_plugin)?;
    let instance_id = task
        .extra
        .get(ORGANIZER_NAMING_INSTANCE_KEY)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 128 && !s.contains(['/', '\\', '\0']))?;
    Some(OrganizerNamingBinding {
        plugin_id,
        instance_id: instance_id.to_owned(),
    })
}

fn organizer_naming_task_options(task: &OrganizerTaskConfig) -> serde_json::Value {
    task.extra
        .get(ORGANIZER_NAMING_OPTIONS_KEY)
        .and_then(|v| serde_json::to_value(v).ok())
        .unwrap_or(serde_json::Value::Null)
}

/// JSON payload sent to `POST /v1/instances/{instance_id}/organizer/naming` on the plugin.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrganizerNamingRequest {
    pub api_version: String,
    pub instance_id: String,
    pub task_name: String,
    pub source_file_name: String,
    pub media_type: String,
    pub parsed: ParsedMedia,
    pub tmdb: Option<TmdbMatch>,
    pub default_rel_dir: String,
    pub default_file_name: String,
    pub default_category: String,
    pub default_is_extra: bool,
    pub options: serde_json::Value,
}

/// JSON response returned by the plugin.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrganizerNamingResponse {
    pub file_name: String,
    /// Optional sub-directory relative to the task's destination root. `None` keeps the
    /// host's default directory.
    #[serde(default)]
    pub rel_dir: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub is_extra: Option<bool>,
}

/// Host's native target decision for a single file before applying any plugin override.
#[derive(Debug, Clone)]
pub struct OrganizerDefaultTarget {
    pub target_dir: String,
    pub file_name: String,
    pub category: String,
    pub is_extra: bool,
}

/// Abstraction implemented by `hexgate-server`'s plugin host bridge and injected into
/// `OrganizerEngine`, `LocalOrganizer` and direct target planning.
pub trait OrganizerNamingResolver: Send + Sync {
    fn resolve_naming<'a>(
        &'a self,
        binding: &'a OrganizerNamingBinding,
        req: &'a OrganizerNamingRequest,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<OrganizerNamingResponse>> + Send + 'a,
        >,
    >;
}

fn is_tv_target(media_type: &str, parsed: &ParsedMedia) -> bool {
    media_type.eq_ignore_ascii_case("tv")
        || (media_type.is_empty() && matches!(parsed.kind, Some(MediaKind::Tv | MediaKind::Anime)))
}

fn task_dest_root<'a>(task: &'a OrganizerTaskConfig, media_type: &str, parsed: &ParsedMedia) -> Result<&'a str> {
    let is_tv = is_tv_target(media_type, parsed);
    let root = if is_tv {
        task.tv_dest_path.trim()
    } else {
        task.movie_dest_path.trim()
    };
    if root.is_empty() {
        return Err(HexError::Config(format!(
            "organizer task '{}' has no destination path for {}",
            task.name,
            if is_tv { "tv" } else { "movie" }
        )));
    }
    Ok(root)
}

/// Validates a plugin-supplied file name (no separators, control chars, or traversal names).
fn validate_plugin_file_name(raw: &str) -> Result<String> {
    if raw.trim().is_empty() || raw == "." || raw == ".." || raw.len() > 255 {
        return Err(HexError::InvalidInput(format!(
            "organizer naming plugin returned invalid file_name: {raw:?}"
        )));
    }
    if raw
        .chars()
        .any(|c| c == '/' || c == '\\' || c == '\0' || c.is_control())
    {
        return Err(HexError::InvalidInput(format!(
            "organizer naming plugin file_name contains illegal characters: {raw:?}"
        )));
    }
    Ok(raw.to_owned())
}

/// Validates a plugin-supplied relative sub-directory and returns canonical slash-joined
/// segments (non-empty, no leading `/`, no `.` or `..` segments).
fn validate_relative_subdir(raw: &str) -> Result<String> {
    let replaced = raw.trim().replace('\\', "/");
    if replaced.starts_with('/') || replaced.is_empty() {
        return Err(HexError::InvalidInput(format!(
            "organizer naming plugin rel_dir must be a non-empty relative path: {raw:?}"
        )));
    }
    let mut segments = Vec::new();
    for seg in replaced.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(HexError::InvalidInput(format!(
                "organizer naming plugin rel_dir contains illegal segment: {raw:?}"
            )));
        }
        segments.push(seg);
    }
    Ok(segments.join("/"))
}

fn default_rel_dir_cloud(default_dir: &str, norm_root: &str) -> String {
    let dir = Path::new(default_dir);
    let root = Path::new(norm_root);
    dir.strip_prefix(root)
        .ok()
        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
fn build_request(
    task: &OrganizerTaskConfig,
    binding: &OrganizerNamingBinding,
    parsed: &ParsedMedia,
    tmdb: Option<&TmdbMatch>,
    media_type: &str,
    source_file_name: &str,
    default_rel_dir: String,
    default_target: &OrganizerDefaultTarget,
) -> OrganizerNamingRequest {
    OrganizerNamingRequest {
        api_version: ORGANIZER_NAMING_API_VERSION.to_owned(),
        instance_id: binding.instance_id.clone(),
        task_name: task.name.clone(),
        source_file_name: source_file_name.to_owned(),
        media_type: if is_tv_target(media_type, parsed) { "tv" } else { "movie" }.to_owned(),
        parsed: parsed.clone(),
        tmdb: tmdb.cloned(),
        default_rel_dir,
        default_file_name: default_target.file_name.clone(),
        default_category: default_target.category.clone(),
        default_is_extra: default_target.is_extra,
        options: organizer_naming_task_options(task),
    }
}

/// Applies the bound naming plugin to a cloud destination path computed by
/// `resolve_task_target_path`. Unbound tasks (or callers without a resolver) are unchanged.
pub async fn apply_organizer_naming_cloud(
    task: &OrganizerTaskConfig,
    parsed: &ParsedMedia,
    tmdb: Option<&TmdbMatch>,
    media_type: &str,
    source_file_name: &str,
    default_plan: TargetPathPlan,
    resolver: Option<&dyn OrganizerNamingResolver>,
) -> Result<TargetPathPlan> {
    let Some(resolver) = resolver else {
        return Ok(default_plan);
    };
    let Some(binding) = organizer_naming_binding(task) else {
        return Ok(default_plan);
    };

    let dest_root = task_dest_root(task, media_type, parsed)?;
    let norm_root = normalize_cloud_path(dest_root);
    let default_dir = default_plan.target_dir.clone();
    let default_rel_dir = default_rel_dir_cloud(&default_dir, &norm_root);
    let default_file_name = default_plan.target_name.clone();
    let default_is_extra = default_plan.is_extra;
    let default_target = OrganizerDefaultTarget {
        target_dir: default_dir.clone(),
        file_name: default_file_name,
        category: default_plan.category.clone(),
        is_extra: default_is_extra,
    };

    let req = build_request(
        task,
        &binding,
        parsed,
        tmdb,
        media_type,
        source_file_name,
        default_rel_dir,
        &default_target,
    );
    let resp = resolver.resolve_naming(&binding, &req).await?;
    let file_name = validate_plugin_file_name(&resp.file_name)?;

    let target_dir = match resp.rel_dir {
        None => default_dir,
        Some(ref raw_rel) => {
            let clean_rel = validate_relative_subdir(raw_rel)?;
            if norm_root == "/" {
                format!("/{clean_rel}")
            } else {
                format!("{norm_root}/{clean_rel}")
            }
        }
    };
    // Belt-and-suspenders component containment check against the task destination root.
    Path::new(&target_dir)
        .strip_prefix(Path::new(&norm_root))
        .map_err(|_| {
            HexError::InvalidInput(format!(
                "organizer naming plugin target_dir escapes task destination root: {target_dir}"
            ))
        })?;

    let target_path = if target_dir == "/" {
        format!("/{file_name}")
    } else {
        format!("{}/{file_name}", target_dir.trim_end_matches('/'))
    };
    Ok(TargetPathPlan {
        category: resp.category.filter(|s| !s.trim().is_empty()).unwrap_or(default_plan.category),
        target_dir,
        target_name: file_name,
        target_path,
        is_extra: resp.is_extra.unwrap_or(default_plan.is_extra),
    })
}

/// Applies the global naming plugin binding (from `OrganizerConfig::extra`) to a host
/// default target path computed without a task context. Unbound configs return
/// `default_plan` unchanged and perform zero plugin RPC.
#[allow(clippy::too_many_arguments)]
pub async fn apply_organizer_naming_global_cloud(
    cfg: &OrganizerConfig,
    parsed: &ParsedMedia,
    tmdb: Option<&TmdbMatch>,
    media_type: &str,
    source_file_name: &str,
    default_plan: TargetPathPlan,
    dest_root: &str,
    resolver: Option<&dyn OrganizerNamingResolver>,
) -> Result<TargetPathPlan> {
    if resolver.is_none()
        || cfg
            .extra
            .get(ORGANIZER_NAMING_PLUGIN_KEY)
            .and_then(|v| v.as_str())
            .is_none()
    {
        return Ok(default_plan);
    }
    let task = OrganizerTaskConfig {
        name: "global-default".to_owned(),
        movie_dest_path: dest_root.to_owned(),
        tv_dest_path: dest_root.to_owned(),
        extra: cfg.extra.clone(),
        ..Default::default()
    };
    apply_organizer_naming_cloud(
        &task,
        parsed,
        tmdb,
        media_type,
        source_file_name,
        default_plan,
        resolver,
    )
    .await
}

/// Convenience wrapper for callers that compute `(target_dir, file_name)` directly
/// (e.g. direct target planning).
#[allow(clippy::too_many_arguments)]
pub async fn apply_organizer_naming_dir_and_name(
    task: &OrganizerTaskConfig,
    parsed: &ParsedMedia,
    tmdb: Option<&TmdbMatch>,
    media_type: &str,
    source_file_name: &str,
    default_dir: &str,
    default_name: &str,
    default_is_extra: bool,
    resolver: Option<&dyn OrganizerNamingResolver>,
) -> Result<(String, String)> {
    let plan = TargetPathPlan {
        category: String::new(),
        target_dir: default_dir.to_owned(),
        target_name: default_name.to_owned(),
        target_path: format!("{}/{}", default_dir.trim_end_matches('/'), default_name),
        is_extra: default_is_extra,
    };
    let out = apply_organizer_naming_cloud(
        task,
        parsed,
        tmdb,
        media_type,
        source_file_name,
        plan,
        resolver,
    )
    .await?;
    Ok((out.target_dir, out.target_name))
}

/// Applies the bound naming plugin to a local filesystem destination path, returning an
/// absolute `PathBuf` guaranteed lexically under `task`'s local destination root.
#[allow(clippy::too_many_arguments)]
pub async fn apply_organizer_naming_local(
    task: &OrganizerTaskConfig,
    parsed: &ParsedMedia,
    tmdb: Option<&TmdbMatch>,
    media_type: &str,
    source_file_name: &str,
    default_dest: &Path,
    default_is_extra: bool,
    resolver: Option<&dyn OrganizerNamingResolver>,
) -> Result<PathBuf> {
    let Some(resolver) = resolver else {
        return Ok(default_dest.to_path_buf());
    };
    let Some(binding) = organizer_naming_binding(task) else {
        return Ok(default_dest.to_path_buf());
    };

    let dest_root_str = task_dest_root(task, media_type, parsed)?;
    let dest_root = PathBuf::from(dest_root_str);
    let default_dir = default_dest.parent().unwrap_or(&dest_root).to_path_buf();
    let default_rel_dir = default_dir
        .strip_prefix(&dest_root)
        .ok()
        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    let default_file_name = default_dest
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_owned();
    let default_target = OrganizerDefaultTarget {
        target_dir: default_dir.to_string_lossy().into_owned(),
        file_name: default_file_name,
        category: String::new(),
        is_extra: default_is_extra,
    };

    let req = build_request(
        task,
        &binding,
        parsed,
        tmdb,
        media_type,
        source_file_name,
        default_rel_dir,
        &default_target,
    );
    let resp = resolver.resolve_naming(&binding, &req).await?;
    let file_name = validate_plugin_file_name(&resp.file_name)?;

    let target_dir = match resp.rel_dir {
        None => default_dir,
        Some(ref raw_rel) => {
            let clean_rel = validate_relative_subdir(raw_rel)?;
            let mut dir = dest_root.clone();
            for seg in clean_rel.split('/') {
                dir.push(seg);
            }
            dir
        }
    };
    let result = target_dir.join(&file_name);
    if !result.starts_with(&dest_root) {
        return Err(HexError::InvalidInput(format!(
            "organizer naming plugin target escapes local destination root: {}",
            result.display()
        )));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct MockResolver {
        calls: AtomicUsize,
        response: OrganizerNamingResponse,
    }

    impl OrganizerNamingResolver for MockResolver {
        fn resolve_naming<'a>(
            &'a self,
            _binding: &'a OrganizerNamingBinding,
            req: &'a OrganizerNamingRequest,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = Result<OrganizerNamingResponse>>
                    + Send
                    + 'a,
            >,
        > {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                assert_eq!(req.api_version, ORGANIZER_NAMING_API_VERSION);
                Ok(self.response.clone())
            })
        }
    }

    fn sample_task(binding: bool) -> OrganizerTaskConfig {
        let mut task = OrganizerTaskConfig {
            name: "test-task".into(),
            movie_dest_path: "媒体库/电影".into(),
            tv_dest_path: "媒体库/电视剧".into(),
            ..Default::default()
        };
        if binding {
            task.extra = serde_json::from_value(serde_json::json!({
                "organizer_naming_plugin": "org.hexgate.TemplateNamer",
                "organizer_naming_instance": "my-rules",
            }))
            .expect("string entries deserialize into extra map");
        }
        task
    }

    fn default_cloud_plan() -> TargetPathPlan {
        TargetPathPlan {
            category: "华语电影".into(),
            target_dir: "/媒体库/电影/华语电影/测试 (2026)".into(),
            target_name: "原生.mkv".into(),
            target_path: "/媒体库/电影/华语电影/测试 (2026)/原生.mkv".into(),
            is_extra: false,
        }
    }

    #[test]
    fn binding_normalizes_prefix_and_rejects_unsafe_plugin_ids() {
        let bound = organizer_naming_binding(&sample_task(true)).unwrap();
        assert_eq!(bound.plugin_id, "templatenamer");
        assert_eq!(bound.instance_id, "my-rules");

        let mut bad = sample_task(true);
        bad.extra = serde_json::from_value(serde_json::json!({
            "organizer_naming_plugin": "../evil",
            "organizer_naming_instance": "my-rules",
        }))
        .unwrap();
        assert!(organizer_naming_binding(&bad).is_none());
        assert!(organizer_naming_binding(&sample_task(false)).is_none());
    }

    #[tokio::test]
    async fn unbound_task_never_calls_plugin_and_keeps_native_plan() {
        let resolver = MockResolver {
            calls: AtomicUsize::new(0),
            response: OrganizerNamingResponse {
                file_name: "x.mkv".into(),
                rel_dir: None,
                category: None,
                is_extra: None,
            },
        };
        let task = sample_task(false);
        let parsed = crate::parser::parse_media_filename("Test.2026.1080p.mkv");
        let out = apply_organizer_naming_cloud(
            &task,
            &parsed,
            None,
            "movie",
            "Test.2026.1080p.mkv",
            default_cloud_plan(),
            Some(&resolver),
        )
        .await
        .unwrap();
        assert_eq!(out.target_name, "原生.mkv");
        assert_eq!(resolver.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn plugin_name_and_relative_dir_apply_inside_dest_root() {
        let resolver = MockResolver {
            calls: AtomicUsize::new(0),
            response: OrganizerNamingResponse {
                file_name: "Movie.2026.2160p.DTS.5.1.mkv".into(),
                rel_dir: Some("自定义分类/我的电影".into()),
                category: None,
                is_extra: None,
            },
        };
        let task = sample_task(true);
        let parsed = crate::parser::parse_media_filename("Movie.2026.mkv");
        let out = apply_organizer_naming_cloud(
            &task,
            &parsed,
            None,
            "movie",
            "Movie.2026.mkv",
            default_cloud_plan(),
            Some(&resolver),
        )
        .await
        .unwrap();
        assert_eq!(out.target_dir, "/媒体库/电影/自定义分类/我的电影");
        assert_eq!(
            out.target_path,
            "/媒体库/电影/自定义分类/我的电影/Movie.2026.2160p.DTS.5.1.mkv"
        );
        assert_eq!(out.category, "华语电影");
        assert_eq!(resolver.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn plugin_cannot_escape_dest_root_via_rel_dir_or_filename() {
        for bad_rel in [
            "../../escape",
            "/absolute",
            "a/../../b",
            "",
            "..",
            "ok/./sub",
        ] {
            let resolver = MockResolver {
                calls: AtomicUsize::new(0),
                response: OrganizerNamingResponse {
                    file_name: "ok.mkv".into(),
                    rel_dir: Some(bad_rel.into()),
                    category: None,
                    is_extra: None,
                },
            };
            let task = sample_task(true);
            let parsed = crate::parser::parse_media_filename("Movie.2026.mkv");
            assert!(
                apply_organizer_naming_cloud(
                    &task,
                    &parsed,
                    None,
                    "movie",
                    "Movie.2026.mkv",
                    default_cloud_plan(),
                    Some(&resolver),
                )
                .await
                .is_err(),
                "expected rel_dir {bad_rel:?} to be rejected"
            );
        }

        for bad_name in ["../evil.mkv", "sub/evil.mkv", "sub\\evil.mkv", "", ".", ".."] {
            let resolver = MockResolver {
                calls: AtomicUsize::new(0),
                response: OrganizerNamingResponse {
                    file_name: bad_name.into(),
                    rel_dir: None,
                    category: None,
                    is_extra: None,
                },
            };
            let task = sample_task(true);
            let parsed = crate::parser::parse_media_filename("Movie.2026.mkv");
            assert!(
                apply_organizer_naming_cloud(
                    &task,
                    &parsed,
                    None,
                    "movie",
                    "Movie.2026.mkv",
                    default_cloud_plan(),
                    Some(&resolver),
                )
                .await
                .is_err(),
                "expected file_name {bad_name:?} to be rejected"
            );
        }
    }

    #[tokio::test]
    async fn local_hook_stays_under_local_dest_root() {
        let resolver = MockResolver {
            calls: AtomicUsize::new(0),
            response: OrganizerNamingResponse {
                file_name: "Custom.S01E01.mkv".into(),
                rel_dir: Some("Show (2026)/S1".into()),
                category: None,
                is_extra: None,
            },
        };
        let mut task = sample_task(true);
        task.tv_dest_path = "/srv/media/tv".into();
        let parsed = crate::parser::parse_media_filename("Show.S01E01.1080p.mkv");
        let default_dest = PathBuf::from("/srv/media/tv/Show (2026)/Season 1/native.mkv");
        let out = apply_organizer_naming_local(
            &task,
            &parsed,
            None,
            "tv",
            "Show.S01E01.1080p.mkv",
            &default_dest,
            false,
            Some(&resolver),
        )
        .await
        .unwrap();
        assert_eq!(out, PathBuf::from("/srv/media/tv/Show (2026)/S1/Custom.S01E01.mkv"));

        let bad = MockResolver {
            calls: AtomicUsize::new(0),
            response: OrganizerNamingResponse {
                file_name: "x.mkv".into(),
                rel_dir: Some("../outside".into()),
                category: None,
                is_extra: None,
            },
        };
        assert!(
            apply_organizer_naming_local(
                &task,
                &parsed,
                None,
                "tv",
                "Show.S01E01.1080p.mkv",
                &default_dest,
                false,
                Some(&bad),
            )
            .await
            .is_err()
        );
    }
}
