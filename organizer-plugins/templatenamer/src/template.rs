//! Pure template engine ported 1:1 from the custom template logic originally developed on
//! `feat/organizer-template-naming`, decoupled from `hexgate-organizer` structs by reading
//! `serde_json::Value` (`parsed` / `tmdb` JSON fields). Zero heavy crate dependencies.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

pub const PLUGIN_ID: &str = "templatenamer";
pub const PLUGIN_VERSION: &str = "1.0.0";
pub const NAMING_API_VERSION: &str = "organizer.naming/v1";

pub const DEFAULT_MOVIE_FOLDER_TEMPLATE: &str = "{title} ({year}) {tmdb-{tmdb_id}}";
pub const DEFAULT_MOVIE_TEMPLATE: &str = "{en_title}.{year}.{resource_pix}.{web_source}.{resource_type}.{resource_effect}.{video_encode}.{color_depth}.{video_effect}.{fps}.{audio_encode}-{resource_team}{ext}";
pub const DEFAULT_TV_FOLDER_TEMPLATE: &str = "{title} ({year}) {tmdb-{tmdb_id}}";
pub const DEFAULT_TV_SEASON_FOLDER_TEMPLATE: &str = "{season_word} {season_num}";
pub const DEFAULT_TV_TEMPLATE: &str = "{en_title}.{season_episode}.{year}.{resource_pix}.{web_source}.{resource_type}.{video_encode}.{color_depth}.{video_effect}.{fps}.{audio_encode}-{resource_team}{ext}";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateSet {
    pub movie_folder_template: String,
    pub movie_template: String,
    pub tv_folder_template: String,
    pub tv_season_folder_template: String,
    pub tv_template: String,
}

impl Default for TemplateSet {
    fn default() -> Self {
        Self {
            movie_folder_template: DEFAULT_MOVIE_FOLDER_TEMPLATE.to_owned(),
            movie_template: DEFAULT_MOVIE_TEMPLATE.to_owned(),
            tv_folder_template: DEFAULT_TV_FOLDER_TEMPLATE.to_owned(),
            tv_season_folder_template: DEFAULT_TV_SEASON_FOLDER_TEMPLATE.to_owned(),
            tv_template: DEFAULT_TV_TEMPLATE.to_owned(),
        }
    }
}

impl TemplateSet {
    pub fn to_extra_json(&self) -> Value {
        serde_json::json!({
            "movie_folder_template": self.movie_folder_template,
            "movie_template": self.movie_template,
            "tv_folder_template": self.tv_folder_template,
            "tv_season_folder_template": self.tv_season_folder_template,
            "tv_template": self.tv_template,
        })
    }

    /// Extract templates from an `extra` JSON object; empty strings fall back to defaults.
    pub fn from_extra(extra: &Value) -> Self {
        Self::merge_overlays(extra, &Value::Null)
    }

    /// Merge instance `extra` first and per-task `options` overrides second.
    pub fn merge_overlays(instance_extra: &Value, task_options: &Value) -> Self {
        let mut set = Self::default();
        for source in [instance_extra, task_options] {
            let Some(obj) = source.as_object() else {
                continue;
            };
            for (field, keys) in [
                ("movie_folder_template", &["movie_folder_template", "movie_folder"][..]),
                ("movie_template", &["movie_template", "movie_file"]),
                ("tv_folder_template", &["tv_folder_template", "tv_folder"]),
                ("tv_season_folder_template", &["tv_season_folder_template", "tv_season_folder"]),
                ("tv_template", &["tv_template", "tv_file"]),
            ] {
                for key in keys {
                    if let Some(val) = obj.get(*key).and_then(Value::as_str).map(str::trim)
                        && !val.is_empty()
                    {
                        match field {
                            "movie_folder_template" => set.movie_folder_template = val.to_owned(),
                            "movie_template" => set.movie_template = val.to_owned(),
                            "tv_folder_template" => set.tv_folder_template = val.to_owned(),
                            "tv_season_folder_template" => set.tv_season_folder_template = val.to_owned(),
                            "tv_template" => set.tv_template = val.to_owned(),
                            _ => {}
                        }
                        break;
                    }
                }
            }
        }
        set
    }
}

fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn num(v: &Value, key: &str) -> Option<i64> {
    v.get(key).and_then(|val| {
        val.as_i64()
            .or_else(|| val.as_u64().and_then(|u| i64::try_from(u).ok()))
            .or_else(|| val.as_str().and_then(|t| t.trim().parse::<i64>().ok()))
    })
}

fn boolean(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn str_list(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

pub fn sanitize_filename(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for ch in input.chars() {
        match ch {
            ':' => out.push_str(" -"),
            '"' => out.push('\''),
            '/' | '\\' | '*' | '?' | '<' | '>' | '|' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn movie_base_name(title: &str, year: Option<i64>) -> String {
    let safe = sanitize_filename(title);
    match year.filter(|&y| y > 0) {
        Some(y) if !safe.is_empty() => format!("{safe} ({y})"),
        _ => safe,
    }
}

fn season_dir_name(season: i64) -> String {
    let s = if season < 0 { 1 } else { season };
    format!("Season {s}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TemplatePiece {
    Text(String),
    Tag(String),
}

fn tokenize_template(template: &str) -> Vec<TemplatePiece> {
    let mut pieces = Vec::new();
    let bytes = template.as_bytes();
    let mut text_start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            let mut depth = 0usize;
            let mut j = i;
            let mut close = None;
            while j < bytes.len() {
                match bytes[j] {
                    b'{' => depth += 1,
                    b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(j);
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            if let Some(end) = close {
                let inner = template[i + 1..end].trim();
                if !inner.is_empty() && !inner.contains('/') && !inner.contains('\\') {
                    if i > text_start {
                        pieces.push(TemplatePiece::Text(template[text_start..i].to_owned()));
                    }
                    pieces.push(TemplatePiece::Tag(inner.to_owned()));
                    i = end + 1;
                    text_start = i;
                    continue;
                }
            }
        }
        i += 1;
    }
    if text_start < template.len() {
        pieces.push(TemplatePiece::Text(template[text_start..].to_owned()));
    }
    pieces
}

fn is_trailing_template_delim(c: char) -> bool {
    matches!(c, '.' | '_' | '-' | ' ' | '\t' | '–')
}

fn pop_trailing_delimiters(out: &mut String) {
    while out.chars().last().is_some_and(is_trailing_template_delim) {
        out.pop();
    }
}

fn is_latin_script_title(input: &str) -> bool {
    let letters: Vec<char> = input.chars().filter(|c| c.is_alphabetic()).collect();
    !letters.is_empty()
        && letters.iter().any(|c| c.is_ascii_alphabetic())
        && letters
            .iter()
            .all(|c| c.is_ascii_alphabetic() || ('\u{00C0}'..='\u{024F}').contains(c))
}

fn resolve_en_title_tag(
    parsed: &Value,
    tmdb: Option<&Value>,
    display_title: &str,
    orig_title: &str,
) -> String {
    if let Some(t) = tmdb {
        let ot = s(t, "original_title").trim();
        if is_latin_script_title(ot) {
            return ot.to_owned();
        }
    }
    let parsed_t = s(parsed, "title").trim();
    if is_latin_script_title(parsed_t) {
        return parsed_t.to_owned();
    }
    let alt = s(parsed, "alternate_title").trim();
    if is_latin_script_title(alt) {
        return alt.to_owned();
    }
    if is_latin_script_title(orig_title) {
        return orig_title.trim().to_owned();
    }
    display_title.to_owned()
}

fn resolve_web_source_tag(parsed: &Value) -> String {
    let source = s(parsed, "source").trim();
    if matches!(source, "NF" | "AMZN" | "DSNP" | "ATVP") {
        return source.to_owned();
    }
    for word in s(parsed, "raw_name")
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        let mapped = match word.to_ascii_uppercase().as_str() {
            "NF" | "NETFLIX" => "NF",
            "AMZN" => "AMZN",
            "DSNP" => "DSNP",
            "ATVP" => "ATVP",
            "HMAX" => "HMAX",
            "HULU" => "HULU",
            "BILIBILI" => "BILIBILI",
            "IQIYI" => "IQIYI",
            "YOUKU" => "YOUKU",
            _ => continue,
        };
        return mapped.to_owned();
    }
    if source == "UHD" || source == "UHD BluRay" {
        "UHD".to_owned()
    } else {
        String::new()
    }
}

fn resolve_resource_type_tag(parsed: &Value) -> String {
    let source = s(parsed, "source").trim();
    match source {
        "" | "REMUX" | "NF" | "AMZN" | "DSNP" | "ATVP" => String::new(),
        "UHD BluRay" => "BluRay".to_owned(),
        other => other.to_owned(),
    }
}

fn resolve_audio_spec_tag(parsed: &Value) -> String {
    let codec = if !s(parsed, "audio_codec").trim().is_empty() {
        s(parsed, "audio_codec").trim().to_owned()
    } else {
        str_list(parsed, "audio_codecs").join(".")
    };
    let codec_dots = codec.replace(' ', ".").trim_matches('.').to_owned();
    let channels = s(parsed, "audio_channels").trim();
    if codec_dots.is_empty() {
        return channels.to_owned();
    }
    if !channels.is_empty() && !codec_dots.ends_with(channels) {
        format!("{codec_dots}.{channels}")
    } else {
        codec_dots
    }
}

fn resolve_video_effect_tag(parsed: &Value) -> String {
    let sources: Vec<String> = {
        let hf = str_list(parsed, "hdr_formats");
        if !hf.is_empty() {
            hf
        } else if !s(parsed, "hdr").trim().is_empty() {
            vec![s(parsed, "hdr").trim().to_owned()]
        } else {
            Vec::new()
        }
    };
    let mut out: Vec<&'static str> = Vec::new();
    let mut push = |item: &'static str| {
        if !out.contains(&item) {
            out.push(item);
        }
    };
    for entry in &sources {
        let upper = entry.to_ascii_uppercase();
        let tokens: Vec<&str> = upper
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '+')
            .filter(|s| !s.is_empty())
            .collect();
        if upper.contains("DOLBY VISION") || tokens.contains(&"DV") {
            push("DV");
        }
        if upper.contains("HDR10+") || tokens.contains(&"HDR10+") {
            push("HDR10+");
        } else if tokens.contains(&"HDR10") {
            push("HDR10");
        }
        if tokens.contains(&"HDR") {
            push("HDR");
        }
        if tokens.contains(&"HLG") {
            push("HLG");
        }
    }
    out.join(".")
}

fn resolve_template_tag(
    tag: &str,
    has_explicit_end: bool,
    parsed: &Value,
    tmdb: Option<&Value>,
    ext: &str,
) -> Option<String> {
    let title = tmdb
        .map(|t| s(t, "title").trim())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| s(parsed, "title").trim());
    let orig_title = tmdb
        .map(|t| s(t, "original_title").trim())
        .filter(|t| !t.is_empty())
        .or_else(|| {
            let alt = s(parsed, "alternate_title").trim();
            (!alt.is_empty()).then_some(alt)
        })
        .unwrap_or(title);
    let year = tmdb
        .and_then(|t| num(t, "year"))
        .or_else(|| num(parsed, "year"))
        .filter(|&y| y > 0)
        .map(|y| y.to_string())
        .unwrap_or_default();
    let season = num(parsed, "season").unwrap_or(1).max(0);
    let episode = num(parsed, "episode").unwrap_or(1).max(0);
    let episode_end = num(parsed, "episode_end").filter(|&end| end > episode);

    let episode_pad_str = match (episode_end, has_explicit_end) {
        (Some(end), false) => format!("{episode:02}-E{end:02}"),
        _ => format!("{episode:02}"),
    };
    let episode_raw_str = match (episode_end, has_explicit_end) {
        (Some(end), false) => format!("{episode}-E{end}"),
        _ => episode.to_string(),
    };

    let is_tv = num(parsed, "season").is_some()
        || num(parsed, "episode").is_some()
        || matches!(s(parsed, "kind"), "tv" | "anime")
        || tmdb.is_some_and(|t| s(t, "media_type").eq_ignore_ascii_case("tv"));

    let part_str = if !s(parsed, "part").is_empty() {
        s(parsed, "part").to_owned()
    } else if is_tv
        && boolean(parsed, "keep_episode_part")
        && num(parsed, "episode_part_num").unwrap_or(0) > 0
    {
        format!("part{}", num(parsed, "episode_part_num").unwrap_or(1))
    } else {
        String::new()
    };

    let tmdb_id = tmdb
        .and_then(|t| num(t, "tmdb_id"))
        .filter(|&id| id > 0)
        .or_else(|| num(parsed, "tmdb_id_hint").filter(|&id| id > 0));

    let value = match tag {
        "title" => sanitize_filename(title),
        "en_title" => sanitize_filename(&resolve_en_title_tag(parsed, tmdb, title, orig_title)),
        "original_title" => sanitize_filename(orig_title),
        "year" => year,
        "tmdb_id" => tmdb_id.map(|id| id.to_string()).unwrap_or_default(),
        "tmdb-{tmdb_id}" => tmdb_id
            .map(|id| format!("{{tmdb-{id}}}"))
            .unwrap_or_default(),
        "season" | "season_number" => season.to_string(),
        "season_word" => "Season".to_owned(),
        "season:02" | "season_num" => format!("{season:02}"),
        "season_episode" => match episode_end {
            Some(end) => format!("S{season:02}E{episode:02}-E{end:02}"),
            None => format!("S{season:02}E{episode:02}"),
        },
        "episode" => episode_raw_str,
        "episode:02" => episode_pad_str,
        "episode_num" => format!("{episode:02}"),
        "episode_end:02" => episode_end.map(|e| format!("{e:02}")).unwrap_or_default(),
        "episode_end" => episode_end.map(|e| e.to_string()).unwrap_or_default(),
        "resource_pix" | "quality" | "resolution" => s(parsed, "resolution").trim().to_owned(),
        "web_source" => resolve_web_source_tag(parsed),
        "resource_type" => resolve_resource_type_tag(parsed),
        "resource_effect" => {
            if s(parsed, "release_type").eq_ignore_ascii_case("remux") {
                "REMUX".to_owned()
            } else {
                s(parsed, "release_type").trim().to_owned()
            }
        }
        "source" => s(parsed, "source").trim().to_owned(),
        "release_type" => s(parsed, "release_type").trim().to_owned(),
        "video_encode" | "video_codec" | "codec" => s(parsed, "video_codec").trim().to_owned(),
        "audio_encode" => resolve_audio_spec_tag(parsed),
        "audio_codec" => s(parsed, "audio_codec").trim().to_owned(),
        "audio_channels" => s(parsed, "audio_channels").trim().to_owned(),
        "audio_language" => str_list(parsed, "audio_languages").join(" "),
        "subtitle" => str_list(parsed, "subtitles").join(" "),
        "color_depth" => s(parsed, "color_depth").replace("-bit", "bit").trim().to_owned(),
        "video_effect" => resolve_video_effect_tag(parsed),
        "fps" | "frame_rate" => s(parsed, "frame_rate").trim().to_owned(),
        "hdr" => {
            let hf = str_list(parsed, "hdr_formats");
            if !hf.is_empty() {
                hf.join(" ")
            } else {
                s(parsed, "hdr").trim().to_owned()
            }
        }
        "effect" => s(parsed, "effect").trim().to_owned(),
        "edition" => s(parsed, "edition").trim().to_owned(),
        "release_group" | "resource_team" => sanitize_filename(s(parsed, "release_group")),
        "part" => part_str,
        "custom" => str_list(parsed, "custom_attrs").join(" "),
        "ext" => ext.to_owned(),
        _ => return None,
    };
    Some(value)
}

fn render_template_text(
    template: &str,
    parsed: &Value,
    tmdb: Option<&Value>,
    ext: &str,
) -> String {
    let has_explicit_end = template.contains("{episode_end");
    let mut out = String::with_capacity(template.len() + 32);
    for piece in tokenize_template(template) {
        match piece {
            TemplatePiece::Text(text) => {
                for ch in text.chars() {
                    out.push(if ch == '/' || ch == '\\' { ' ' } else { ch });
                }
            }
            TemplatePiece::Tag(tag) => match resolve_template_tag(&tag, has_explicit_end, parsed, tmdb, ext) {
                Some(value) if value.trim().is_empty() => pop_trailing_delimiters(&mut out),
                Some(value) => out.push_str(value.trim()),
                None => {
                    out.push('{');
                    out.push_str(&tag);
                    out.push('}');
                }
            },
        }
    }
    out
}

fn cleanup_segment(input: &str) -> String {
    let mut s = input.to_owned();
    loop {
        let before = s.clone();
        for empty in ["()", "( )", "[]", "[ ]", "【】", "【 】", "（）", "（ ）", "{}", "{ }"] {
            s = s.replace(empty, " ");
        }
        s = s.split_whitespace().collect::<Vec<_>>().join(" ");
        s = s.replace(" .", ".");
        while s.contains("..") {
            s = s.replace("..", ".");
        }
        while s.contains("__") {
            s = s.replace("__", "_");
        }
        while s.contains("- -") {
            s = s.replace("- -", "-");
        }
        while s.contains("--") {
            s = s.replace("--", "-");
        }
        for (pat, repl) in [(".-", "."), ("-.", "."), ("._", "."), ("_.", "."), ("-_", "-"), ("_-", "-")] {
            while s.contains(pat) {
                s = s.replace(pat, repl);
            }
        }
        s = s
            .trim()
            .trim_matches(|c: char| c == '-' || c == '–' || c == '.' || c == '_' || c.is_whitespace())
            .trim()
            .to_owned();
        if s == before {
            return s;
        }
    }
}

fn render_folder_segment(template: &str, fallback: &str, parsed: &Value, tmdb: Option<&Value>, ext: &str) -> String {
    let cleaned = cleanup_segment(&render_template_text(template, parsed, tmdb, ext));
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        fallback.to_owned()
    } else {
        cleaned
    }
}

fn render_file_name(
    template: &str,
    fallback_stem: &str,
    parsed: &Value,
    tmdb: Option<&Value>,
    ext: &str,
    is_tv: bool,
) -> String {
    let mut stem_template = template.replace("{ext}", "");
    if is_tv
        && boolean(parsed, "keep_episode_part")
        && num(parsed, "episode_part_num").unwrap_or(0) > 0
        && !template.contains("{part}")
    {
        stem_template.push_str(&format!(" - part{}", num(parsed, "episode_part_num").unwrap_or(1)));
    }
    let raw = render_template_text(&stem_template, parsed, tmdb, ext);
    let mut stem = cleanup_segment(&raw);
    if stem.is_empty() || stem == "." || stem == ".." {
        stem = fallback_stem.to_owned();
    }
    format!("{stem}{ext}")
}

fn extension_with_dot(source_file_name: &str, default_file_name: &str, parsed: &Value) -> String {
    for candidate in [source_file_name, default_file_name] {
        if let Some(ext) = Path::new(candidate).extension().and_then(|e| e.to_str())
            && !ext.is_empty()
        {
            return format!(".{ext}");
        }
    }
    let pe = s(parsed, "ext").trim();
    if pe.is_empty() {
        ".mkv".to_owned()
    } else if pe.starts_with('.') {
        pe.to_owned()
    } else {
        format!(".{pe}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComputedNaming {
    pub file_name: String,
    pub rel_dir: Option<String>,
    pub category: Option<String>,
    pub is_extra: Option<bool>,
}

fn is_safe_segment(seg: &str) -> bool {
    !seg.is_empty()
        && seg != "."
        && seg != ".."
        && !seg.contains(['/', '\\', '\0'])
        && !seg.chars().any(char::is_control)
}

/// Extract category root segments from host's `default_rel_dir` so category classification
/// configured on the task remains intact, replacing only show/season/folder structure.
fn category_prefix_segments(default_rel_dir: &str, is_tv: bool, is_extra: bool) -> Vec<String> {
    let norm = default_rel_dir.replace('\\', "/");
    let segs: Vec<&str> = norm
        .split('/')
        .map(str::trim)
        .filter(|p| is_safe_segment(p))
        .collect();
    if segs.is_empty() {
        return Vec::new();
    }
    let drop = if is_tv || is_extra {
        2
    } else {
        1
    };
    let keep = segs.len().saturating_sub(drop);
    segs[..keep].iter().map(|s| (*s).to_owned()).collect()
}

#[allow(clippy::too_many_arguments)]
pub fn compute_naming(
    templates: &TemplateSet,
    parsed: &Value,
    tmdb: Option<&Value>,
    source_file_name: &str,
    media_type: &str,
    default_rel_dir: &str,
    default_file_name: &str,
    default_is_extra: bool,
) -> ComputedNaming {
    let is_tv = media_type.eq_ignore_ascii_case("tv")
        || (media_type.trim().is_empty()
            && (matches!(s(parsed, "kind"), "tv" | "anime")
                || num(parsed, "season").is_some()
                || num(parsed, "episode").is_some()));
    let ext = extension_with_dot(source_file_name, default_file_name, parsed);
    let title = tmdb
        .map(|t| s(t, "title").trim())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| s(parsed, "title").trim());
    let year = tmdb
        .and_then(|t| num(t, "year"))
        .or_else(|| num(parsed, "year"))
        .filter(|&y| y > 0);
    let season = num(parsed, "season").unwrap_or(1);

    let safe_title = sanitize_filename(title);
    let base_name = if safe_title.is_empty() {
        movie_base_name(s(parsed, "title"), year)
    } else {
        movie_base_name(title, year)
    };
    let base_name = if base_name.is_empty() {
        "Media".to_owned()
    } else {
        base_name
    };
    let default_stem = Path::new(default_file_name)
        .file_stem()
        .and_then(|st| st.to_str())
        .filter(|st| !st.is_empty())
        .unwrap_or(&base_name);

    let (sub_dir, file_name) = if is_tv {
        let show_folder = render_folder_segment(&templates.tv_folder_template, &base_name, parsed, tmdb, &ext);
        let show_folder = if is_safe_segment(&show_folder) { show_folder } else { base_name.clone() };
        if default_is_extra {
            let rel = format!("{show_folder}/extras");
            (rel, default_file_name.to_owned())
        } else {
            let season_fallback = season_dir_name(season);
            let season_folder = render_folder_segment(
                &templates.tv_season_folder_template,
                &season_fallback,
                parsed,
                tmdb,
                &ext,
            );
            let season_folder = if is_safe_segment(&season_folder) {
                season_folder
            } else {
                season_fallback
            };
            let sub = format!("{show_folder}/{season_folder}");
            let name = render_file_name(&templates.tv_template, default_stem, parsed, tmdb, &ext, true);
            (sub, name)
        }
    } else {
        let folder = render_folder_segment(&templates.movie_folder_template, &base_name, parsed, tmdb, &ext);
        let folder = if is_safe_segment(&folder) { folder } else { base_name.clone() };
        let name = render_file_name(&templates.movie_template, default_stem, parsed, tmdb, &ext, false);
        (folder, name)
    };

    // Never return a path separator in file_name or unsafe rel_dir segments.
    let safe_file_name = file_name
        .replace(['/', '\\', '\0'], " ")
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_owned();
    let file_name = if safe_file_name.is_empty() {
        default_file_name.to_owned()
    } else {
        safe_file_name
    };

    let mut rel_segments: Vec<String> = category_prefix_segments(default_rel_dir, is_tv, default_is_extra);
    let sub_segs: Vec<String> = sub_dir
        .split('/')
        .filter(|seg| is_safe_segment(seg))
        .map(str::to_owned)
        .collect();
    let rel_dir = if sub_segs.is_empty() {
        None
    } else {
        rel_segments.extend(sub_segs);
        Some(rel_segments.join("/"))
    };

    ComputedNaming {
        file_name,
        rel_dir,
        category: None,
        is_extra: if default_is_extra { Some(true) } else { None },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn movie_parsed() -> Value {
        json!({
            "kind": "movie",
            "title": "Dune Part Two",
            "alternate_title": "",
            "year": 2024,
            "season": null,
            "episode": null,
            "resolution": "2160p",
            "source": "WEB-DL",
            "release_type": "WEB-DL",
            "video_codec": "HEVC",
            "color_depth": "10-bit",
            "hdr": "Dolby Vision",
            "hdr_formats": ["DV", "HDR10+"],
            "audio_codec": "TrueHD",
            "audio_channels": "7.1",
            "audio_codecs": [],
            "frame_rate": "60fps",
            "release_group": "TESTGROUP",
            "ext": ".mkv",
            "raw_name": "Dune.Part.Two.2024.2160p.WEB-DL.DDP5.1.Atmos.H265-GRP.mkv"
        })
    }

    fn tv_parsed() -> Value {
        json!({
            "kind": "tv",
            "title": "Serenity Flow",
            "year": 2026,
            "season": 1,
            "episode": 3,
            "resolution": "1080p",
            "source": "NF",
            "video_codec": "H.264",
            "audio_codec": "EAC3",
            "audio_channels": "5.1",
            "release_group": "XUEYUE",
            "ext": ".mp4",
            "raw_name": "Serenity.Flow.S01E03.1080p.NF.WEB-DL.mkv"
        })
    }

    #[test]
    fn movie_template_renders_nested_tmdb_and_category_dir() {
        let t = TemplateSet::default();
        let tmdb = json!({ "tmdb_id": 693134, "title": "沙丘2", "original_title": "Dune Part Two", "year": 2024 });
        let out = compute_naming(
            &t,
            &movie_parsed(),
            Some(&tmdb),
            "Dune.Part.Two.2024.2160p.WEB-DL.DDP5.1.Atmos.H265-GRP.mkv",
            "movie",
            "外语电影/沙丘2 (2024)",
            "old.mkv",
            false,
        );
        assert_eq!(
            out.rel_dir.as_deref(),
            Some("外语电影/沙丘2 (2024) {tmdb-693134}")
        );
        assert_eq!(
            out.file_name,
            "Dune Part Two.2024.2160p.WEB-DL.WEB-DL.HEVC.10bit.DV.HDR10+.60fps.TrueHD.7.1-TESTGROUP.mkv"
        );
        assert!(!out.file_name.contains('/'));
    }

    #[test]
    fn tv_template_elides_missing_web_delimiters_and_resolves_tags() {
        let t = TemplateSet::default();
        let tmdb = json!({ "tmdb_id": 999, "title": "宁静之流", "original_title": "宁静之流", "year": 2026 });
        let out = compute_naming(
            &t,
            &tv_parsed(),
            Some(&tmdb),
            "Serenity.Flow.S01E03.1080p.NF.WEB-DL.mkv",
            "tv",
            "国产剧/宁静之流 (2026)/Season 1",
            "old.mkv",
            false,
        );
        assert_eq!(
            out.rel_dir.as_deref(),
            Some("国产剧/宁静之流 (2026) {tmdb-999}/Season 01")
        );
        assert_eq!(
            out.file_name,
            "Serenity Flow.S01E03.2026.1080p.NF.H.264.EAC3.5.1-XUEYUE.mp4"
        );
    }

    #[test]
    fn options_override_instance_templates() {
        let inst = serde_json::json!({
            "tv_folder_template": "{title}",
            "tv_season_folder_template": "Season {season:02}"
        });
        let task_opts = serde_json::json!({
            "tv_season_folder_template": "S{season:02}"
        });
        let merged = TemplateSet::merge_overlays(&inst, &task_opts);
        assert_eq!(merged.tv_folder_template, "{title}");
        assert_eq!(merged.tv_season_folder_template, "S{season:02}");
        assert_eq!(merged.movie_template, DEFAULT_MOVIE_TEMPLATE);
    }

    #[test]
    fn extras_keep_native_filename_and_extra_rel_dir() {
        let t = TemplateSet::default();
        let out = compute_naming(
            &t,
            &tv_parsed(),
            None,
            "Show.Sample.1080p.mkv",
            "tv",
            "国产剧/宁静之流 (2026)/extras",
            "宁静之流 - S01E03 - Sample.mkv",
            true,
        );
        assert_eq!(out.file_name, "宁静之流 - S01E03 - Sample.mkv");
        assert_eq!(out.rel_dir.as_deref(), Some("国产剧/宁静之流 (2026)/extras"));
        assert_eq!(out.is_extra, Some(true));
    }

    #[test]
    fn unsafe_segments_and_unknown_tags_are_handled() {
        let mut t = TemplateSet::default();
        t.tv_folder_template = "../{title}/bad".to_owned();
        t.tv_template = "{unknown_tag}.{title}{ext}".to_owned();
        let out = compute_naming(
            &t,
            &tv_parsed(),
            None,
            "a/b.mp4",
            "tv",
            "国产剧",
            "fallback.mp4",
            false,
        );
        let rel = out.rel_dir.unwrap_or_default();
        for seg in rel.split('/') {
            assert!(!seg.is_empty() && seg != "." && seg != "..", "bad segment in {rel}");
        }
        assert!(!out.file_name.contains(['/', '\\']));
        assert!(out.file_name.contains("{unknown_tag}"));
        assert!(out.file_name.ends_with(".mp4"));
    }

    #[test]
    fn no_category_prefix_still_produces_clean_relative_dir() {
        let t = TemplateSet::default();
        let out = compute_naming(
            &t,
            &movie_parsed(),
            None,
            "dune.mkv",
            "movie",
            "Dune Part Two (2024)",
            "dune.mkv",
            false,
        );
        let rel = out.rel_dir.unwrap();
        assert!(!rel.starts_with('/'));
        assert_eq!(rel, "Dune Part Two (2024)");
    }
}
