use std::collections::HashSet;
use std::path::Path;

use hexgate_core::{
    normalize_cloud_path, CategoryPolicyConfig, CategoryRuleConfig, HexError, OrganizerTaskConfig,
    Result,
};
use serde::{Deserialize, Serialize};

use crate::parser::{should_archive_to_extras, MediaKind, ParsedMedia};
use crate::tmdb::TmdbMatch;

/// Go-compatible default movie template.
pub const DEFAULT_MOVIE_TEMPLATE: &str = "{title} ({year})/{title} ({year}){ext}";

/// Go-compatible default TV template (`Season 1`, NOT `Season 01`, to avoid Emby split libraries).
pub const DEFAULT_TV_TEMPLATE: &str =
    "{title} ({year})/Season {season}/{title} S{season:02}E{episode:02}{ext}";

/// Legacy Rust default template that used zero-padded `Season {season:02}`.
pub const LEGACY_RUST_TV_TEMPLATE: &str =
    "{title} ({year})/Season {season:02}/{title} S{season:02}E{episode:02}{ext}";

/// Default ordered Go naming fields when a caller requests all standard media tags.
pub const DEFAULT_MEDIA_TAG_FIELDS: &[&str] = &[
    "quality",
    "source",
    "release_type",
    "hdr",
    "video_codec",
    "audio_codec",
    "audio_channels",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetPathPlan {
    pub category: String,
    pub target_dir: String,
    pub target_name: String,
    pub target_path: String,
    pub is_extra: bool,
}

/// Sanitize a single filename/directory segment matching Go `safe115Name`:
/// - `:` -> ` -`
/// - `"` -> `'`
/// - `/` `\` `*` `?` `<` `>` `|` -> space
/// - strips control chars and collapses whitespace.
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

/// Backward-compatible alias for [`sanitize_filename`].
pub fn sanitize_segment(input: &str) -> String {
    sanitize_filename(input)
}

/// Format season directory name matching Go `seasonDirName` (`Season 1`, `Season 0` for specials).
pub fn season_dir_name(season: i32) -> String {
    let s = if season < 0 { 1 } else { season };
    format!("Season {s}")
}

/// Format base media folder name matching Go `movieBaseName` (`Title (2024)` or `Title`).
pub fn movie_base_name(title: &str, year: Option<i32>) -> String {
    let safe = sanitize_filename(title);
    match year.filter(|&y| y > 0) {
        Some(y) if !safe.is_empty() => format!("{safe} ({y})"),
        _ => safe,
    }
}

/// Match a media item against an ordered [`CategoryPolicyConfig`] (movie or tv).
///
/// Supports Go's `genre_ids`, `original_language`, `origin_country`, plus optional
/// `year` / `year_min` / `year_max` constraints stored in `rule.extra`.
pub fn match_category(tmdb: Option<&TmdbMatch>, policy: &CategoryPolicyConfig) -> Option<String> {
    for rule in policy.rules() {
        let name = rule.name.trim();
        if name.is_empty() {
            continue;
        }
        if category_rule_matches(tmdb, rule) {
            return Some(name.to_owned());
        }
    }
    None
}

pub fn category_policy_needs_tmdb_metadata(policy: &CategoryPolicyConfig) -> bool {
    policy.rules().iter().any(|rule| {
        !rule.name.trim().is_empty()
            && (!rule.genre_ids.trim().is_empty()
                || !rule.original_language.trim().is_empty()
                || !rule.origin_country.trim().is_empty()
                || !rule.extra.is_empty())
    })
}

/// Append matched category subfolder to `root` when a policy rule hits.
pub fn category_dest_path(
    root: &str,
    tmdb: Option<&TmdbMatch>,
    policy: &CategoryPolicyConfig,
) -> String {
    let base = root.trim_end_matches('/');
    match match_category(tmdb, policy) {
        Some(cat) if !cat.is_empty() => {
            let safe_cat = sanitize_filename(&cat);
            if base.is_empty() {
                format!("/{safe_cat}")
            } else {
                format!("{base}/{safe_cat}")
            }
        }
        _ => root.to_owned(),
    }
}

fn category_rule_matches(tmdb: Option<&TmdbMatch>, rule: &CategoryRuleConfig) -> bool {
    let mut has_condition = false;

    if !rule.genre_ids.trim().is_empty() {
        has_condition = true;
        let Some(m) = tmdb else {
            return false;
        };
        let want = split_rule_values(&rule.genre_ids);
        let have: Vec<String> = m
            .genre_ids
            .iter()
            .filter(|&&id| id > 0)
            .map(|id| id.to_string())
            .collect();
        if !intersects_fold(&have, &want) {
            return false;
        }
    }

    if !rule.original_language.trim().is_empty() {
        has_condition = true;
        let Some(m) = tmdb else {
            return false;
        };
        let want = split_rule_values(&rule.original_language);
        if !contains_fold(&want, &m.original_language) {
            return false;
        }
    }

    if !rule.origin_country.trim().is_empty() {
        has_condition = true;
        let Some(m) = tmdb else {
            return false;
        };
        let want = split_rule_values(&rule.origin_country);
        if !intersects_fold(&m.origin_country, &want) {
            return false;
        }
    }

    // Optional year / year range in rule.extra
    if let Some(year_val) = rule.extra.get("year")
        && let Ok(json_val) = serde_json::to_value(year_val)
    {
        has_condition = true;
        let Some(m) = tmdb else {
            return false;
        };
        let Some(my) = m.year else {
            return false;
        };
        if !matches_year_spec(my, &json_val) {
            return false;
        }
    }

    !has_condition || tmdb.is_some()
}

fn matches_year_spec(year: i32, val: &serde_json::Value) -> bool {
    if let Some(n) = val.as_i64() {
        return year as i64 == n;
    }
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return true;
        }
        for part in trimmed.split(',') {
            let p = part.trim();
            if let Some((a, b)) = p.split_once('-') {
                let lo = a.trim().parse::<i32>().unwrap_or(i32::MIN);
                let hi = b.trim().parse::<i32>().unwrap_or(i32::MAX);
                if year >= lo && year <= hi {
                    return true;
                }
            } else if let Ok(exact) = p.parse::<i32>()
                && year == exact
            {
                return true;
            }
        }
        return false;
    }
    true
}

fn split_rule_values(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn contains_fold(values: &[String], target: &str) -> bool {
    let target = target.trim();
    if target.is_empty() {
        return false;
    }
    values.iter().any(|v| v.trim().eq_ignore_ascii_case(target))
}

fn intersects_fold(left: &[String], right: &[String]) -> bool {
    left.iter().any(|l| contains_fold(right, l))
}

// =============================================================================
// Go Field-Based Naming (13 Naming Fields + DDP 5.1 Merging)
// =============================================================================

/// Format movie filename matching Go `FormatMovieFileNameWithFields`.
pub fn format_movie_filename_with_fields(
    title: &str,
    year: Option<i32>,
    parsed: &ParsedMedia,
    ext: &str,
    fields: &[String],
) -> String {
    let mut parts = vec![movie_base_name(title, year)];
    if !parsed.movie_part.is_empty() {
        parts.push(parsed.movie_part.clone());
    }
    parts.extend(media_tags_for_fields(parsed, fields));
    format!("{}{}", join_name_parts(&parts), ext)
}

/// Format TV episode filename matching Go `FormatEpisodeFileNameWithFields` (no year in filename).
pub fn format_episode_filename_with_fields(
    title: &str,
    parsed: &ParsedMedia,
    ext: &str,
    fields: &[String],
) -> String {
    let season = parsed.season.unwrap_or(1).max(0);
    let episode = parsed.episode.unwrap_or(1).max(0);
    let ep_code = match parsed.episode_end.filter(|&end| end > episode) {
        Some(end) => format!("S{season:02}E{episode:02}-E{end:02}"),
        None => format!("S{season:02}E{episode:02}"),
    };
    let mut parts = vec![sanitize_filename(title), ep_code];
    if parsed.keep_episode_part && parsed.episode_part_num > 0 {
        parts.push(format!("part{}", parsed.episode_part_num));
    }
    parts.extend(media_tags_for_fields(parsed, fields));
    format!("{}{}", join_name_parts(&parts), ext)
}

/// Format extras/variant filename inside `<show>/extras/` matching Go `FormatExtraFileNameWithFields`.
pub fn format_extra_filename_with_fields(
    title: &str,
    parsed: &ParsedMedia,
    ext: &str,
    fields: &[String],
) -> String {
    let mut parts = vec![sanitize_filename(title)];
    let s = parsed.season.unwrap_or(0);
    let e = parsed.episode.unwrap_or(0);
    if s > 0 && (e > 0 || parsed.content_kind == crate::parser::CONTENT_KIND_PILOT) {
        parts.push(format!("S{s:02}E{e:02}"));
    } else if let Some(ref d) = parsed.air_date
        && !d.is_empty()
    {
        parts.push(d.clone());
    }

    let label = if !parsed.variant_label.trim().is_empty() {
        parsed.variant_label.trim().to_owned()
    } else if parsed.content_kind == crate::parser::CONTENT_KIND_PILOT {
        "先导片".to_owned()
    } else if !parsed.episode_suffix.is_empty() {
        parsed.episode_suffix.clone()
    } else {
        "Extra".to_owned()
    };
    parts.push(sanitize_filename(&label));

    let lower_label = label.to_ascii_lowercase();
    let label_has_numbered_code = lower_label.contains("extra")
        || lower_label.contains("special")
        || lower_label.contains("bonus")
        || lower_label.starts_with("ova")
        || lower_label.starts_with("oad")
        || lower_label.starts_with("sp");
    if parsed.episode_part_num > 0 && !label_has_numbered_code {
        parts.push(format!("part{}", parsed.episode_part_num));
    }
    parts.extend(media_tags_for_fields(parsed, fields));
    format!("{}{}", join_name_parts(&parts), ext)
}

/// Render selected media tags in configured order matching Go's 13 naming fields:
/// `quality`, `source`, `release_type`, `hdr`, `video_codec`, `audio_codec`, `audio_channels`,
/// `audio_language`, `subtitle`, `release_group`, `color_depth`, `frame_rate`, `custom`
/// (plus `effect`, `edition`, `part` extensions).
pub fn media_tags_for_fields(parsed: &ParsedMedia, fields: &[String]) -> Vec<String> {
    let mut tags = Vec::new();
    let mut audio_channels_consumed = false;

    for (i, field) in fields.iter().enumerate() {
        match field.trim().to_ascii_lowercase().as_str() {
            "quality" | "resolution" => push_non_empty(&mut tags, &parsed.resolution),
            "source" => push_non_empty(&mut tags, &parsed.source),
            "release_type" => push_non_empty(&mut tags, &parsed.release_type),
            "hdr" => {
                if !parsed.hdr_formats.is_empty() {
                    tags.extend(parsed.hdr_formats.iter().cloned());
                } else {
                    push_non_empty(&mut tags, &parsed.hdr);
                }
            }
            "effect" => push_non_empty(&mut tags, &parsed.effect),
            "edition" => push_non_empty(&mut tags, &parsed.edition),
            "part" => push_non_empty(&mut tags, &parsed.part),
            "video_codec" | "codec" => push_non_empty(&mut tags, &parsed.video_codec),
            "audio_codec" => {
                let next_is_ch = fields
                    .get(i + 1)
                    .is_some_and(|f| f.trim().eq_ignore_ascii_case("audio_channels"));
                if !parsed.audio_codecs.is_empty() {
                    for codec in &parsed.audio_codecs {
                        let (formatted, consumed) =
                            format_audio_codec_tag(codec, &parsed.audio_channels, next_is_ch);
                        push_non_empty(&mut tags, &formatted);
                        audio_channels_consumed |= consumed;
                    }
                } else {
                    push_non_empty(&mut tags, &parsed.audio_codec);
                }
            }
            "audio_channels" => {
                if !audio_channels_consumed {
                    push_non_empty(&mut tags, &parsed.audio_channels);
                }
            }
            "audio_language" => tags.extend(parsed.audio_languages.iter().cloned()),
            "subtitle" => tags.extend(parsed.subtitles.iter().cloned()),
            "release_group" => push_non_empty(&mut tags, &parsed.release_group),
            "color_depth" => push_non_empty(&mut tags, &parsed.color_depth),
            "frame_rate" => push_non_empty(&mut tags, &parsed.frame_rate),
            "custom" => tags.extend(parsed.custom_attrs.iter().cloned()),
            _ => {}
        }
    }

    let mut seen = HashSet::new();
    tags.into_iter()
        .filter(|t| !t.trim().is_empty() && seen.insert(t.clone()))
        .collect()
}

fn format_audio_codec_tag(codec: &str, channels: &str, include_channels: bool) -> (String, bool) {
    if !include_channels || channels.is_empty() {
        return (codec.to_owned(), false);
    }
    match codec {
        "DDP" | "DDP Atmos" => (format!("{codec} {channels}"), true),
        _ => (codec.to_owned(), false),
    }
}

fn push_non_empty(out: &mut Vec<String>, val: &str) {
    let trimmed = val.trim();
    if !trimmed.is_empty() {
        out.push(trimmed.to_owned());
    }
}

pub fn join_name_parts(parts: &[String]) -> String {
    parts
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" - ")
}

// =============================================================================
// Template Rendering (All 13+ Go Variables + Empty Delimiter Cleanup)
// =============================================================================

/// Render a target cloud path from template + parsed metadata + optional TMDB match.
///
/// Defaults TV season folders to Go's `Season 1` (unpadded) when `template` is empty.
/// Supports all 13+ naming template variables and cleans residual empty brackets/delimiters.
pub fn render_target_path(
    base_dir: &str,
    template: &str,
    parsed: &ParsedMedia,
    tmdb: Option<&TmdbMatch>,
) -> String {
    let title = tmdb
        .map(|t| t.title.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(&parsed.title);
    let orig_title = tmdb
        .map(|t| t.original_title.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| (!parsed.alternate_title.is_empty()).then_some(parsed.alternate_title.as_str()))
        .unwrap_or(title);
    let year = tmdb
        .and_then(|t| t.year)
        .or(parsed.year)
        .filter(|&y| y > 0)
        .map(|y| y.to_string())
        .unwrap_or_default();
    let season = parsed.season.unwrap_or(1).max(0);
    let episode = parsed.episode.unwrap_or(1).max(0);
    let episode_end = parsed.episode_end.filter(|&end| end > episode);

    let is_tv = parsed.season.is_some()
        || parsed.episode.is_some()
        || matches!(parsed.kind, Some(MediaKind::Tv | MediaKind::Anime))
        || tmdb.is_some_and(|t| t.media_type.eq_ignore_ascii_case("tv"));

    let base_template = if template.trim().is_empty() {
        if is_tv {
            DEFAULT_TV_TEMPLATE
        } else {
            DEFAULT_MOVIE_TEMPLATE
        }
    } else {
        template
    };

    let effective_template_owned: String;
    let effective_template = if is_tv
        && parsed.keep_episode_part
        && parsed.episode_part_num > 0
        && !base_template.contains("{part}")
    {
        let part_suffix = format!(" - part{}", parsed.episode_part_num);
        if let Some(pos) = base_template.rfind("{ext}") {
            effective_template_owned = format!(
                "{}{}{}",
                &base_template[..pos],
                part_suffix,
                &base_template[pos..]
            );
        } else {
            effective_template_owned = format!("{base_template}{part_suffix}");
        }
        effective_template_owned.as_str()
    } else {
        base_template
    };

    let has_explicit_end = effective_template.contains("{episode_end");
    let episode_pad_str = match (episode_end, has_explicit_end) {
        (Some(end), false) => format!("{episode:02}-E{end:02}"),
        _ => format!("{episode:02}"),
    };
    let episode_raw_str = match (episode_end, has_explicit_end) {
        (Some(end), false) => format!("{episode}-E{end}"),
        _ => episode.to_string(),
    };
    let episode_end_pad = episode_end.map(|e| format!("{e:02}")).unwrap_or_default();
    let episode_end_raw = episode_end.map(|e| e.to_string()).unwrap_or_default();

    let hdr_str = if !parsed.hdr_formats.is_empty() {
        parsed.hdr_formats.join(" ")
    } else {
        parsed.hdr.clone()
    };
    let audio_lang_str = parsed.audio_languages.join(" ");
    let subtitle_str = parsed.subtitles.join(" ");
    let custom_str = parsed.custom_attrs.join(" ");
    let part_str = if !parsed.part.is_empty() {
        parsed.part.clone()
    } else if is_tv && parsed.keep_episode_part && parsed.episode_part_num > 0 {
        format!("part{}", parsed.episode_part_num)
    } else {
        String::new()
    };

    let rendered = effective_template
        .replace("{title}", &sanitize_filename(title))
        .replace("{original_title}", &sanitize_filename(orig_title))
        .replace("{year}", &year)
        .replace("{season:02}", &format!("{season:02}"))
        .replace("{season}", &season.to_string())
        .replace("{episode_end:02}", &episode_end_pad)
        .replace("{episode_end}", &episode_end_raw)
        .replace("{episode:02}", &episode_pad_str)
        .replace("{episode}", &episode_raw_str)
        .replace("{quality}", &parsed.resolution)
        .replace("{resolution}", &parsed.resolution)
        .replace("{source}", &parsed.source)
        .replace("{release_type}", &parsed.release_type)
        .replace("{video_codec}", &parsed.video_codec)
        .replace("{codec}", &parsed.video_codec)
        .replace("{audio_codec}", &parsed.audio_codec)
        .replace("{audio_channels}", &parsed.audio_channels)
        .replace("{audio_language}", &audio_lang_str)
        .replace("{subtitle}", &subtitle_str)
        .replace("{hdr}", &hdr_str)
        .replace("{effect}", &parsed.effect)
        .replace("{edition}", &parsed.edition)
        .replace("{release_group}", &sanitize_filename(&parsed.release_group))
        .replace("{color_depth}", &parsed.color_depth)
        .replace("{frame_rate}", &parsed.frame_rate)
        .replace("{part}", &part_str)
        .replace("{custom}", &custom_str)
        .replace("{ext}", &parsed.ext);

    let cleaned = cleanup_rendered_path(&rendered, &parsed.ext);
    let base = base_dir.trim_end_matches('/');
    normalize_cloud_path(&format!("{base}/{cleaned}"))
}

/// Remove empty brackets (`()`, `[]`, `【】`, `（）`), redundant ` - ` separators, and stray
/// whitespace per path segment while preserving the trailing extension.
pub fn cleanup_rendered_path(rendered: &str, ext: &str) -> String {
    let normalized = rendered.replace('\\', "/");
    let raw_segs: Vec<&str> = normalized
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let total = raw_segs.len();
    let segs: Vec<String> = raw_segs
        .into_iter()
        .enumerate()
        .map(|(idx, seg)| {
            let is_last = idx + 1 == total;
            if is_last && !ext.is_empty() && seg.ends_with(ext) {
                let stem = &seg[..seg.len() - ext.len()];
                format!("{}{}", cleanup_segment_delimiters(stem), ext)
            } else {
                cleanup_segment_delimiters(seg)
            }
        })
        .filter(|s| !s.is_empty())
        .collect();
    segs.join("/")
}

fn cleanup_segment_delimiters(input: &str) -> String {
    let mut s = input.to_owned();
    loop {
        let before = s.clone();
        // Strip empty brackets / parens (including whitespace-only interiors)
        for empty in ["()", "( )", "[]", "[ ]", "【】", "【 】", "（）", "（ ）", "{}"] {
            s = s.replace(empty, " ");
        }
        // Collapse whitespace
        s = s.split_whitespace().collect::<Vec<_>>().join(" ");
        // Collapse repeated separators like "- -" or " - - "
        while s.contains("- -") {
            s = s.replace("- -", "-");
        }
        // Trim leading/trailing dangling dashes or dots
        s = s
            .trim()
            .trim_matches(|c: char| c == '-' || c == '–' || c.is_whitespace())
            .trim()
            .to_owned();
        // Normalize spaces around hyphens where a dangling empty side remained
        s = s.replace(" .", ".");
        if s == before {
            return s;
        }
    }
}

// =============================================================================
// Token-based Template Engine (Lux tags + Cinechill-style tag vocabulary)
// =============================================================================

/// Default task template strings when `naming_mode == "template"` and a field is left empty.
pub const DEFAULT_TASK_MOVIE_FOLDER_TEMPLATE: &str = "{title} ({year}) {tmdb-{tmdb_id}}";
pub const DEFAULT_TASK_MOVIE_TEMPLATE: &str =
    "{en_title}.{year}.{resource_pix}.{web_source}.{resource_type}.{resource_effect}.{video_encode}.{color_depth}.{video_effect}.{fps}.{audio_encode}-{resource_team}{ext}";
pub const DEFAULT_TASK_TV_FOLDER_TEMPLATE: &str = "{title} ({year}) {tmdb-{tmdb_id}}";
pub const DEFAULT_TASK_TV_SEASON_FOLDER_TEMPLATE: &str = "{season_word} {season_num}";
pub const DEFAULT_TASK_TV_TEMPLATE: &str =
    "{en_title}.{season_episode}.{year}.{resource_pix}.{web_source}.{resource_type}.{video_encode}.{color_depth}.{video_effect}.{fps}.{audio_encode}-{resource_team}{ext}";

/// A literal text run or a `{tag}` token. Supports one level of nested braces such as
/// `{tmdb-{tmdb_id}}` so the wrapper braces can be emitted literally around the TMDB id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplatePiece {
    Text(String),
    Tag(String),
}

pub fn tokenize_template(template: &str) -> Vec<TemplatePiece> {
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

fn is_latin_script_title(s: &str) -> bool {
    let letters: Vec<char> = s.chars().filter(|c| c.is_alphabetic()).collect();
    !letters.is_empty()
        && letters.iter().any(|c| c.is_ascii_alphabetic())
        && letters
            .iter()
            .all(|c| c.is_ascii_alphabetic() || ('\u{00C0}'..='\u{024F}').contains(c))
}

/// Resolve `{en_title}` (英文片名): prefer TMDB's Latin-script original_title (true English titles),
/// fall back to source filename title / alternate title when TMDB original title is Chinese, Korean,
/// Japanese etc., and finally fall back to the display title so the tag never silently vanishes.
fn resolve_en_title_tag(
    parsed: &ParsedMedia,
    tmdb: Option<&TmdbMatch>,
    display_title: &str,
    orig_title: &str,
) -> String {
    if let Some(ot) = tmdb.map(|t| t.original_title.trim()).filter(|s| is_latin_script_title(s)) {
        return ot.to_owned();
    }
    let parsed_t = parsed.title.trim();
    if is_latin_script_title(parsed_t) {
        return parsed_t.to_owned();
    }
    let alt = parsed.alternate_title.trim();
    if is_latin_script_title(alt) {
        return alt.to_owned();
    }
    if is_latin_script_title(orig_title) {
        return orig_title.trim().to_owned();
    }
    display_title.to_owned()
}

/// Resolve a single tag value. `None` means unknown tag (kept literally so typos stay visible);
/// `Some("")` means a known tag with no value (its adjacent delimiters are elided).
fn resolve_template_tag(
    tag: &str,
    has_explicit_end: bool,
    parsed: &ParsedMedia,
    tmdb: Option<&TmdbMatch>,
    ext: &str,
) -> Option<String> {
    let title = tmdb
        .map(|t| t.title.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(&parsed.title);
    let orig_title = tmdb
        .map(|t| t.original_title.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| (!parsed.alternate_title.is_empty()).then_some(parsed.alternate_title.as_str()))
        .unwrap_or(title);
    let year = tmdb
        .and_then(|t| t.year)
        .or(parsed.year)
        .filter(|&y| y > 0)
        .map(|y| y.to_string())
        .unwrap_or_default();
    let season = parsed.season.unwrap_or(1).max(0);
    let episode = parsed.episode.unwrap_or(1).max(0);
    let episode_end = parsed.episode_end.filter(|&end| end > episode);

    let episode_pad_str = match (episode_end, has_explicit_end) {
        (Some(end), false) => format!("{episode:02}-E{end:02}"),
        _ => format!("{episode:02}"),
    };
    let episode_raw_str = match (episode_end, has_explicit_end) {
        (Some(end), false) => format!("{episode}-E{end}"),
        _ => episode.to_string(),
    };

    let is_tv = parsed.season.is_some()
        || parsed.episode.is_some()
        || matches!(parsed.kind, Some(MediaKind::Tv | MediaKind::Anime))
        || tmdb.is_some_and(|t| t.media_type.eq_ignore_ascii_case("tv"));

    let part_str = if !parsed.part.is_empty() {
        parsed.part.clone()
    } else if is_tv && parsed.keep_episode_part && parsed.episode_part_num > 0 {
        format!("part{}", parsed.episode_part_num)
    } else {
        String::new()
    };

    let value = match tag {
        "title" => sanitize_filename(title),
        "en_title" => sanitize_filename(&resolve_en_title_tag(parsed, tmdb, title, orig_title)),
        "original_title" => sanitize_filename(orig_title),
        "year" => year,
        "tmdb_id" => tmdb
            .map(|t| t.tmdb_id)
            .filter(|&id| id > 0)
            .or_else(|| parsed.tmdb_id_hint.filter(|&id| id > 0))
            .map(|id| id.to_string())
            .unwrap_or_default(),
        "tmdb-{tmdb_id}" => tmdb
            .map(|t| t.tmdb_id)
            .filter(|&id| id > 0)
            .or_else(|| parsed.tmdb_id_hint.filter(|&id| id > 0))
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
        "resource_pix" | "quality" | "resolution" => parsed.resolution.trim().to_owned(),
        "web_source" => resolve_web_source_tag(parsed),
        "resource_type" => resolve_resource_type_tag(parsed),
        "resource_effect" => {
            if parsed.release_type.eq_ignore_ascii_case("remux") {
                "REMUX".to_owned()
            } else {
                parsed.release_type.trim().to_owned()
            }
        }
        "source" => parsed.source.trim().to_owned(),
        "release_type" => parsed.release_type.trim().to_owned(),
        "video_encode" | "video_codec" | "codec" => parsed.video_codec.trim().to_owned(),
        "audio_encode" => resolve_audio_spec_tag(parsed),
        "audio_codec" => parsed.audio_codec.trim().to_owned(),
        "audio_channels" => parsed.audio_channels.trim().to_owned(),
        "audio_language" => parsed.audio_languages.join(" "),
        "subtitle" => parsed.subtitles.join(" "),
        "color_depth" => parsed.color_depth.replace("-bit", "bit").trim().to_owned(),
        "video_effect" => resolve_video_effect_tag(parsed),
        "fps" | "frame_rate" => parsed.frame_rate.trim().to_owned(),
        "hdr" => {
            if !parsed.hdr_formats.is_empty() {
                parsed.hdr_formats.join(" ")
            } else {
                parsed.hdr.trim().to_owned()
            }
        }
        "effect" => parsed.effect.trim().to_owned(),
        "edition" => parsed.edition.trim().to_owned(),
        "release_group" | "resource_team" => sanitize_filename(&parsed.release_group),
        "part" => part_str,
        "custom" => parsed.custom_attrs.join(" "),
        "ext" => ext.to_owned(),
        _ => return None,
    };
    Some(value)
}

/// Platform code for `{web_source}` (`NF`, `AMZN`, `DSNP`, `ATVP` or `UHD` tier). Empty when the
/// release has no platform tag, so templates using `{web_source}.{resource_type}` never duplicate
/// `BluRay`/`WEB-DL` and missing values are cleanly elided.
fn resolve_web_source_tag(parsed: &ParsedMedia) -> String {
    let source = parsed.source.trim();
    if matches!(source, "NF" | "AMZN" | "DSNP" | "ATVP") {
        return source.to_owned();
    }
    for word in parsed
        .raw_name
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

fn resolve_resource_type_tag(parsed: &ParsedMedia) -> String {
    let source = parsed.source.trim();
    match source {
        "" | "REMUX" | "NF" | "AMZN" | "DSNP" | "ATVP" => String::new(),
        "UHD BluRay" => "BluRay".to_owned(),
        other => other.to_owned(),
    }
}

/// Combined audio specification for `{audio_encode}` (codec with inner spaces dotted + channels),
/// e.g. `DTS-HD.MA.7.1` or `TrueHD.Atmos.5.1`.
fn resolve_audio_spec_tag(parsed: &ParsedMedia) -> String {
    let codec = if !parsed.audio_codec.trim().is_empty() {
        parsed.audio_codec.trim().to_owned()
    } else {
        parsed.audio_codecs.join(".")
    };
    let codec_dots = codec
        .replace(' ', ".")
        .trim_matches('.')
        .to_owned();
    let channels = parsed.audio_channels.trim();
    if codec_dots.is_empty() {
        return channels.to_owned();
    }
    if !channels.is_empty() && !codec_dots.ends_with(channels) {
        format!("{codec_dots}.{channels}")
    } else {
        codec_dots
    }
}

/// Short dynamic-range tags joined by `.` for `{video_effect}` (e.g. `DV`, `DV.HDR10+`).
fn resolve_video_effect_tag(parsed: &ParsedMedia) -> String {
    let sources: Vec<String> = if !parsed.hdr_formats.is_empty() {
        parsed.hdr_formats.clone()
    } else if !parsed.hdr.trim().is_empty() {
        vec![parsed.hdr.trim().to_owned()]
    } else {
        Vec::new()
    };
    let mut out: Vec<&str> = Vec::new();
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

fn render_task_template_text(
    template: &str,
    parsed: &ParsedMedia,
    tmdb: Option<&TmdbMatch>,
    ext: &str,
    single_segment: bool,
) -> String {
    let has_explicit_end = template.contains("{episode_end");
    let mut out = String::with_capacity(template.len() + 32);
    for piece in tokenize_template(template) {
        match piece {
            TemplatePiece::Text(text) => {
                if single_segment {
                    for ch in text.chars() {
                        out.push(if ch == '/' || ch == '\\' { ' ' } else { ch });
                    }
                } else {
                    out.push_str(&text);
                }
            }
            TemplatePiece::Tag(tag) => {
                match resolve_template_tag(&tag, has_explicit_end, parsed, tmdb, ext) {
                    Some(value) if value.trim().is_empty() => pop_trailing_delimiters(&mut out),
                    Some(value) => out.push_str(value.trim()),
                    None => {
                        out.push('{');
                        out.push_str(&tag);
                        out.push('}');
                    }
                }
            }
        }
    }
    out
}

fn cleanup_task_template_segment(input: &str) -> String {
    let mut s = input.to_owned();
    loop {
        let before = s.clone();
        // Strip empty brackets / parens (including whitespace-only interiors)
        for empty in ["()", "( )", "[]", "[ ]", "【】", "【 】", "（）", "（ ）", "{}", "{ }"] {
            s = s.replace(empty, " ");
        }
        // Collapse whitespace
        s = s.split_whitespace().collect::<Vec<_>>().join(" ");
        // Normalize spaces around hyphens or before dots where a field disappeared
        s = s.replace(" .", ".");
        // Collapse repeated dots / underscores / hyphens (single '-' in WEB-DL stays intact)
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
        // Collapse mixed delimiter pairs left behind by an empty adjacent field
        for (pat, repl) in [
            (".-", "."),
            ("-.", "."),
            ("._", "."),
            ("_.", "."),
            ("-_", "-"),
            ("_-", "-"),
        ] {
            while s.contains(pat) {
                s = s.replace(pat, repl);
            }
        }
        // Trim leading/trailing dangling dots, underscores, dashes or whitespace (stem/folder segment)
        s = s
            .trim()
            .trim_matches(|c: char| {
                c == '-' || c == '–' || c == '.' || c == '_' || c.is_whitespace()
            })
            .trim()
            .to_owned();
        if s == before {
            return s;
        }
    }
}


fn render_task_folder_segment(
    template: &str,
    fallback: &str,
    parsed: &ParsedMedia,
    tmdb: Option<&TmdbMatch>,
    ext: &str,
) -> String {
    let raw = render_task_template_text(template, parsed, tmdb, ext, true);
    let cleaned = cleanup_task_template_segment(&raw);
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        fallback.to_owned()
    } else {
        cleaned
    }
}

fn render_task_file_name(
    template: &str,
    fallback_stem: &str,
    parsed: &ParsedMedia,
    tmdb: Option<&TmdbMatch>,
    ext: &str,
    is_tv: bool,
) -> String {
    // Filename templates may omit `{ext}`; strip it from the body and append extension once.
    let mut stem_template = template.replace("{ext}", "");
    if is_tv && parsed.keep_episode_part && parsed.episode_part_num > 0 && !template.contains("{part}")
    {
        stem_template.push_str(&format!(" - part{}", parsed.episode_part_num));
    }
    let raw = render_task_template_text(&stem_template, parsed, tmdb, ext, true);
    let mut stem = cleanup_task_template_segment(&raw);
    if stem.is_empty() || stem == "." || stem == ".." {
        stem = fallback_stem.to_owned();
    }
    format!("{stem}{ext}")
}

/// Media-agnostic task path pieces. `sub_dir` is relative to `category_root` and uses `/`
/// separators (already sanitized to single safe segments, never `.` or `..`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskTargetParts {
    pub category: String,
    pub category_root: String,
    pub sub_dir: String,
    pub target_name: String,
    pub is_extra: bool,
}

/// Compute task target path pieces. In `fields` mode (default) this is byte-for-byte main's
/// `" - "` joined naming output; in `template` mode free-form custom templates are used.
pub fn resolve_task_target_parts(
    task: &OrganizerTaskConfig,
    movie_policy: &CategoryPolicyConfig,
    tv_policy: &CategoryPolicyConfig,
    media_type: &str,
    parsed: &ParsedMedia,
    tmdb: Option<&TmdbMatch>,
    file_name: &str,
    route_extras: bool,
) -> Result<TaskTargetParts> {
    let is_tv = media_type.eq_ignore_ascii_case("tv")
        || (media_type.is_empty() && matches!(parsed.kind, Some(MediaKind::Tv | MediaKind::Anime)));
    let dest_root = if is_tv {
        task.tv_dest_path.trim()
    } else {
        task.movie_dest_path.trim()
    };
    if dest_root.is_empty() {
        return Err(HexError::Config(format!(
            "organizer task '{}' has no destination path for {}",
            task.name,
            if is_tv { "tv" } else { "movie" }
        )));
    }
    let policy = if is_tv { tv_policy } else { movie_policy };
    let title = tmdb
        .map(|t| t.title.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(&parsed.title);
    let year = tmdb.and_then(|t| t.year).or(parsed.year);
    let default_show_folder = movie_base_name(title, year);
    if default_show_folder.is_empty() {
        return Err(HexError::InvalidInput("cannot format empty media title".into()));
    }

    let category = match_category(tmdb, policy).unwrap_or_default();
    let category_root = category_dest_path(dest_root, tmdb, policy);
    let ext = Path::new(file_name)
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| format!(".{s}"))
        .unwrap_or_else(|| parsed.ext.clone());

    let use_templates = task.uses_template_naming();
    let (sub_dir, target_name, is_extra) = if is_tv {
        if route_extras {
            let show_folder = if use_templates {
                let tpl = if task.tv_folder_template.trim().is_empty() {
                    DEFAULT_TASK_TV_FOLDER_TEMPLATE
                } else {
                    task.tv_folder_template.as_str()
                };
                render_task_folder_segment(tpl, &default_show_folder, parsed, tmdb, &ext)
            } else {
                default_show_folder.clone()
            };
            let name = format_extra_filename_with_fields(title, parsed, &ext, &task.tv_naming_fields);
            (format!("{show_folder}/extras"), name, true)
        } else {
            let show_folder = if use_templates {
                let tpl = if task.tv_folder_template.trim().is_empty() {
                    DEFAULT_TASK_TV_FOLDER_TEMPLATE
                } else {
                    task.tv_folder_template.as_str()
                };
                render_task_folder_segment(tpl, &default_show_folder, parsed, tmdb, &ext)
            } else {
                default_show_folder.clone()
            };
            if use_templates {
                let season_tpl = if task.tv_season_folder_template.trim().is_empty() {
                    DEFAULT_TASK_TV_SEASON_FOLDER_TEMPLATE
                } else {
                    task.tv_season_folder_template.as_str()
                };
                let s = parsed.season.unwrap_or(1);
                let season_folder = render_task_folder_segment(
                    season_tpl,
                    &season_dir_name(s),
                    parsed,
                    tmdb,
                    &ext,
                );
                let file_tpl = if task.tv_template.trim().is_empty() {
                    DEFAULT_TASK_TV_TEMPLATE
                } else {
                    task.tv_template.as_str()
                };
                let name =
                    render_task_file_name(file_tpl, &default_show_folder, parsed, tmdb, &ext, true);
                (format!("{show_folder}/{season_folder}"), name, false)
            } else {
                let s = parsed.season.unwrap_or(1);
                let season_folder = season_dir_name(s);
                let name =
                    format_episode_filename_with_fields(title, parsed, &ext, &task.tv_naming_fields);
                (format!("{show_folder}/{season_folder}"), name, false)
            }
        }
    } else if use_templates {
        let folder_tpl = if task.movie_folder_template.trim().is_empty() {
            DEFAULT_TASK_MOVIE_FOLDER_TEMPLATE
        } else {
            task.movie_folder_template.as_str()
        };
        let show_folder =
            render_task_folder_segment(folder_tpl, &default_show_folder, parsed, tmdb, &ext);
        let file_tpl = if task.movie_template.trim().is_empty() {
            DEFAULT_TASK_MOVIE_TEMPLATE
        } else {
            task.movie_template.as_str()
        };
        let name =
            render_task_file_name(file_tpl, &default_show_folder, parsed, tmdb, &ext, false);
        (show_folder, name, false)
    } else {
        let name =
            format_movie_filename_with_fields(title, year, parsed, &ext, &task.movie_naming_fields);
        (default_show_folder, name, false)
    };

    Ok(TaskTargetParts {
        category,
        category_root,
        sub_dir,
        target_name,
        is_extra,
    })
}

/// Resolve full canonical destination path for an [`OrganizerTaskConfig`] + [`CategoryPolicyConfig`]
/// using Go's exact directory layout (`<dest>/<category>/<Title (Year)>/Season <N>/<filename>`).
pub fn resolve_task_target_path(
    task: &OrganizerTaskConfig,
    movie_policy: &CategoryPolicyConfig,
    tv_policy: &CategoryPolicyConfig,
    media_type: &str,
    parsed: &ParsedMedia,
    tmdb: Option<&TmdbMatch>,
    file_name: &str,
) -> Result<TargetPathPlan> {
    let parts = resolve_task_target_parts(
        task,
        movie_policy,
        tv_policy,
        media_type,
        parsed,
        tmdb,
        file_name,
        should_archive_to_extras(parsed, file_name),
    )?;
    let target_dir = normalize_cloud_path(&format!(
        "{}/{}",
        parts.category_root.trim_end_matches('/'),
        parts.sub_dir
    ));
    let target_path = normalize_cloud_path(&format!("{target_dir}/{}", parts.target_name));
    Ok(TargetPathPlan {
        category: parts.category,
        target_dir,
        target_name: parts.target_name,
        target_path,
        is_extra: parts.is_extra,
    })
}

/// Normalize legacy `Season {season:02}` default template into Go's `Season {season}`.
pub fn normalize_default_tv_template(template: &str) -> &str {
    let trimmed = template.trim();
    if trimmed.is_empty() || trimmed == LEGACY_RUST_TV_TEMPLATE {
        DEFAULT_TV_TEMPLATE
    } else {
        trimmed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_media_filename;
    use hexgate_core::{default_movie_policy, default_tv_policy};

    #[test]
    fn sanitize_matches_go_safe115_name() {
        assert_eq!(sanitize_filename("Dune: Part Two"), "Dune - Part Two");
        assert_eq!(sanitize_filename("Spider-Man: \"Home\""), "Spider-Man - 'Home'");
        assert_eq!(sanitize_filename("A/B\\C*D?E<F>G|H"), "A B C D E F G H");
    }

    #[test]
    fn default_tv_template_uses_go_unpadded_season_and_cleans_empty_delimiters() {
        let p = parse_media_filename("Severance.S02E05.1080p.WEB-DL.H.264.DDP5.1-NTb.mkv");
        let tm = TmdbMatch {
            tmdb_id: 95396,
            title: "人生切割术".into(),
            original_title: "Severance".into(),
            year: Some(2022),
            media_type: "tv".into(),
            ..Default::default()
        };

        // Default empty template -> Go `Season 2`
        let default_path = render_target_path("/Media/TV", "", &p, Some(&tm));
        assert_eq!(
            default_path,
            "/Media/TV/人生切割术 (2022)/Season 2/人生切割术 S02E05.mkv"
        );

        // Explicit `{season:02}` template still honored
        let explicit_path = render_target_path(
            "/Media/TV",
            "{title} ({year})/Season {season:02}/{title} S{season:02}E{episode:02}{ext}",
            &p,
            Some(&tm),
        );
        assert_eq!(
            explicit_path,
            "/Media/TV/人生切割术 (2022)/Season 02/人生切割术 S02E05.mkv"
        );

        // Empty fields cleanup: empty `[]`, `()`, trailing ` - `
        let bare = parse_media_filename("Inception.mkv");
        let cleaned = render_target_path(
            "/Media/Movies",
            "{title} ({year}) [{edition}]/{title} - {quality} - {hdr} - [{release_group}]{ext}",
            &bare,
            None,
        );
        assert_eq!(cleaned, "/Media/Movies/Inception/Inception.mkv");
    }

    #[test]
    fn matches_category_policy_and_formats_13_go_fields() {
        let movie_policy = default_movie_policy();
        let tv_policy = default_tv_policy();

        let anime_movie = TmdbMatch {
            tmdb_id: 129,
            title: "千与千寻".into(),
            year: Some(2001),
            media_type: "movie".into(),
            genre_ids: vec![16, 10751],
            original_language: "ja".into(),
            origin_country: vec!["JP".into()],
            ..Default::default()
        };
        assert_eq!(
            match_category(Some(&anime_movie), &movie_policy).as_deref(),
            Some("动画电影")
        );

        let cn_movie = TmdbMatch {
            tmdb_id: 1,
            title: "流浪地球2".into(),
            year: Some(2023),
            media_type: "movie".into(),
            genre_ids: vec![878],
            original_language: "zh".into(),
            origin_country: vec!["CN".into()],
            ..Default::default()
        };
        assert_eq!(
            match_category(Some(&cn_movie), &movie_policy).as_deref(),
            Some("华语电影")
        );

        let variety = TmdbMatch {
            tmdb_id: 2,
            title: "再见爱人".into(),
            year: Some(2021),
            media_type: "tv".into(),
            genre_ids: vec![10764],
            origin_country: vec!["CN".into()],
            ..Default::default()
        };
        assert_eq!(
            match_category(Some(&variety), &tv_policy).as_deref(),
            Some("综艺")
        );

        let p = parse_media_filename(
            "Severance.S02E05.2160p.WEB-DL.DV.HEVC.10bit.60fps.DDP5.1.CHS-NTb.mkv",
        );
        let fields: Vec<String> = [
            "quality",
            "source",
            "hdr",
            "video_codec",
            "audio_codec",
            "audio_channels",
            "color_depth",
            "frame_rate",
            "subtitle",
            "release_group",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let formatted = format_episode_filename_with_fields("人生切割术", &p, ".mkv", &fields);
        assert!(formatted.contains("DDP 5.1"), "got: {formatted}");
        assert!(!formatted.contains("DDP 5.1 - 5.1"), "channels should not duplicate: {formatted}");
        assert!(formatted.contains("10-bit") && formatted.contains("60fps"));
    }

    #[test]
    fn default_tv_template_appends_part_number_for_variety_split_episodes() {
        let mut p1 = parse_media_filename("再见爱人.第4季.20241107.第03期上.1080p.mp4");
        p1.season = Some(4);
        p1.episode = Some(3);
        p1.keep_episode_part = true;
        p1.episode_part_num = 1;

        let mut p2 = parse_media_filename("再见爱人.第4季.20241107.第03期下.1080p.mp4");
        p2.season = Some(4);
        p2.episode = Some(3);
        p2.keep_episode_part = true;
        p2.episode_part_num = 2;

        let tm = TmdbMatch {
            tmdb_id: 2,
            title: "再见爱人".into(),
            original_title: "再见爱人".into(),
            year: Some(2021),
            media_type: "tv".into(),
            ..Default::default()
        };

        let out1 = render_target_path("/Media/TV", "", &p1, Some(&tm));
        let out2 = render_target_path("/Media/TV", "", &p2, Some(&tm));
        assert_eq!(
            out1,
            "/Media/TV/再见爱人 (2021)/Season 4/再见爱人 S04E03 - part1.mp4"
        );
        assert_eq!(
            out2,
            "/Media/TV/再见爱人 (2021)/Season 4/再见爱人 S04E03 - part2.mp4"
        );
        assert_ne!(out1, out2);

        // Explicit `{part}` template must NOT duplicate `part1`
        let explicit = render_target_path(
            "/Media/TV",
            "{title} ({year})/Season {season}/{title} S{season:02}E{episode:02} - {part}{ext}",
            &p1,
            Some(&tm),
        );
        assert_eq!(
            explicit,
            "/Media/TV/再见爱人 (2021)/Season 4/再见爱人 S04E03 - part1.mp4"
        );

        // When `keep_episode_part` is false, default TV template omits part suffix
        p1.keep_episode_part = false;
        let without_part = render_target_path("/Media/TV", "", &p1, Some(&tm));
        assert_eq!(
            without_part,
            "/Media/TV/再见爱人 (2021)/Season 4/再见爱人 S04E03.mp4"
        );
    }
    #[test]
    fn task_template_cleanup_handles_double_dots_and_mixed_pairs() {
        assert_eq!(cleanup_task_template_segment("Title.1996..BluRay"), "Title.1996.BluRay");
        assert_eq!(cleanup_task_template_segment("Title.1996.-FRDS"), "Title.1996.FRDS");
        assert_eq!(cleanup_task_template_segment("Title-.1996"), "Title.1996");
        assert_eq!(cleanup_task_template_segment("..leading"), "leading");
        assert_eq!(cleanup_task_template_segment("trailing.."), "trailing");
        assert_eq!(cleanup_task_template_segment("WEB-DL.x265"), "WEB-DL.x265");
    }

    #[test]
    fn template_engine_maps_cc_tags_and_elides_missing_values() {
        let mut p = parse_media_filename("Movie.2019.2160p.BluRay.HEVC.mkv");
        p.title = "Movie".into();
        p.alternate_title = "The Wandering Earth".into();
        p.resolution = "2160p".into();
        p.source = "BluRay".into();
        p.release_type = "Remux".into();
        p.video_codec = "HEVC".into();
        p.color_depth = "10-bit".into();
        p.hdr_formats = vec!["Dolby Vision".into()];
        p.frame_rate = "60fps".into();
        p.audio_codec = "DTS-HD MA".into();
        p.audio_channels = "7.1".into();
        p.release_group = "CHD".into();

        let tm = TmdbMatch {
            tmdb_id: 521777,
            title: "流浪地球".into(),
            original_title: "The Wandering Earth".into(),
            year: Some(2019),
            media_type: "movie".into(),
            ..Default::default()
        };

        let out = render_task_file_name(
            "{en_title}.{year}.{resource_pix}.{web_source}.{resource_type}.{resource_effect}.{video_encode}.{color_depth}.{video_effect}.{fps}.{audio_encode}-{resource_team}{ext}",
            "fallback",
            &p,
            Some(&tm),
            ".mkv",
            false,
        );
        assert_eq!(
            out,
            "The Wandering Earth.2019.2160p.BluRay.REMUX.HEVC.10bit.DV.60fps.DTS-HD.MA.7.1-CHD.mkv"
        );

        // Fixed season label tag has no trailing space; default season folder template = "{season_word} {season_num}".
        let label = render_task_template_text("{season_word}|", &p, Some(&tm), ".mkv", true);
        assert_eq!(label, "Season|");
        assert_eq!(
            render_task_folder_segment(
                DEFAULT_TASK_TV_SEASON_FOLDER_TEMPLATE,
                "fallback",
                &p,
                Some(&tm),
                ".mkv",
            ),
            "Season 01",
        );

        // Nested tmdb token renders literal wrapper braces, and disappears cleanly when id is 0.
        let folder_ok = render_task_folder_segment(
            DEFAULT_TASK_MOVIE_FOLDER_TEMPLATE,
            "fallback",
            &p,
            Some(&tm),
            ".mkv",
        );
        assert_eq!(folder_ok, "流浪地球 (2019) {tmdb-521777}");

        let mut tm_no_id = tm.clone();
        tm_no_id.tmdb_id = 0;
        let folder_no_id = render_task_folder_segment(
            DEFAULT_TASK_MOVIE_FOLDER_TEMPLATE,
            "fallback",
            &p,
            Some(&tm_no_id),
            ".mkv",
        );
        assert_eq!(folder_no_id, "流浪地球 (2019)");

        // Nested token is tokenized as ONE tag token, not split at inner braces.
        let pieces = tokenize_template("{tmdb-{tmdb_id}}");
        assert_eq!(pieces, vec![TemplatePiece::Tag("tmdb-{tmdb_id}".to_owned())]);

        // Unknown tags stay literal so typos do not silently disappear.
        let unknown = render_task_template_text("{title}-{typo_tag}", &p, Some(&tm), ".mkv", true);
        assert_eq!(unknown, "流浪地球-{typo_tag}");
    }

    #[test]
    fn task_template_power_set_never_produces_double_dots_or_dangling_separators() {
        let base = parse_media_filename("Movie.2019.1080p.BluRay.HEVC.10bit.DTS-HD.7.1-CHD.mkv");
        let tm_base = TmdbMatch {
            tmdb_id: 521777,
            title: "测试电影".into(),
            original_title: "The Wandering Earth".into(),
            year: Some(2019),
            media_type: "movie".into(),
            ..Default::default()
        };
        let policy_m = CategoryPolicyConfig::default();
        let policy_t = CategoryPolicyConfig::default();

        let mut task = OrganizerTaskConfig {
            naming_mode: "template".into(),
            movie_dest_path: "/Media/电影".into(),
            tv_dest_path: "/Media/电视剧".into(),
            movie_folder_template: DEFAULT_TASK_MOVIE_FOLDER_TEMPLATE.into(),
            movie_template: DEFAULT_TASK_MOVIE_TEMPLATE.into(),
            tv_folder_template: DEFAULT_TASK_TV_FOLDER_TEMPLATE.into(),
            tv_season_folder_template: DEFAULT_TASK_TV_SEASON_FOLDER_TEMPLATE.into(),
            tv_template: DEFAULT_TASK_TV_TEMPLATE.into(),
            ..Default::default()
        };

        for mask in 0u32..256 {
            let mut p = base.clone();
            p.season = Some(2);
            p.episode = Some(5);
            let mut tm = tm_base.clone();
            if mask & 1 != 0 {
                tm.year = None;
                p.year = None;
            }
            if mask & 2 != 0 {
                p.source.clear();
            }
            if mask & 4 != 0 {
                p.video_codec.clear();
            }
            if mask & 8 != 0 {
                p.color_depth.clear();
            }
            if mask & 16 != 0 {
                p.audio_codec.clear();
                p.audio_channels.clear();
                p.audio_codecs.clear();
            }
            if mask & 32 != 0 {
                p.release_group.clear();
            }
            if mask & 64 != 0 {
                p.resolution.clear();
            }
            if mask & 128 != 0 {
                tm.tmdb_id = 0;
            }

            for media_type in ["movie", "tv"] {
                let plan = resolve_task_target_path(
                    &task,
                    &policy_m,
                    &policy_t,
                    media_type,
                    &p,
                    Some(&tm),
                    "Sample.mkv",
                )
                .expect("template plan must succeed");
                let stem = plan
                    .target_name
                    .strip_suffix(".mkv")
                    .unwrap_or_else(|| panic!("missing single ext in {} (mask={mask})", plan.target_name));
                assert!(
                    !plan.target_name.contains("..") && !stem.is_empty(),
                    "double dot or empty stem in {} (mask={mask}, {media_type})",
                    plan.target_name
                );
                assert_eq!(plan.target_name.matches(".mkv").count(), 1, "got {}", plan.target_name);
                assert!(
                    !stem.starts_with(|c: char| matches!(c, '.' | '-' | '_'))
                        && !stem.ends_with(|c: char| matches!(c, '.' | '-' | '_')),
                    "dangling separator on stem '{stem}' (mask={mask}, {media_type})"
                );
                assert!(!stem.contains(" - "), "unexpected legacy separator in {stem}");
                let folder = plan.target_dir.rsplit('/').next().unwrap_or_default();
                assert!(
                    !folder.is_empty() && folder != "." && folder != ".." && !folder.contains(".."),
                    "invalid folder '{folder}' (mask={mask})"
                );
            }
        }

        // Explicit custom season/episode template honors dotted tags and unpadded season folder.
        task.tv_folder_template = "{title} ({year})".into();
        task.tv_season_folder_template = "Season {season}".into();
        task.tv_template = "{en_title}.{season_episode}.{quality}-{release_group}{ext}".into();
        let p = parse_media_filename("Severance.S02E05.1080p.WEB-DL.H.264-NTb.mkv");
        let tm = TmdbMatch {
            tmdb_id: 95396,
            title: "人生切割术".into(),
            original_title: "Severance".into(),
            year: Some(2022),
            media_type: "tv".into(),
            ..Default::default()
        };
        let plan = resolve_task_target_path(&task, &policy_m, &policy_t, "tv", &p, Some(&tm), "a.mkv")
            .expect("tv template plan");
        assert!(plan.target_dir.ends_with("/人生切割术 (2022)/Season 2"), "dir={}", plan.target_dir);
        assert!(plan.target_name.contains(".S02E05."), "name={}", plan.target_name);
    }

    #[test]
    fn task_fields_mode_default_remains_legacy_dash_joined() {
        let task = OrganizerTaskConfig {
            movie_dest_path: "/Media/电影".into(),
            movie_naming_fields: vec!["quality".into(), "source".into()],
            ..Default::default()
        };
        assert_eq!(task.naming_mode, "fields");
        assert!(!task.uses_template_naming());
        let p = parse_media_filename("Movie.2019.1080p.BluRay.mkv");
        let plan = resolve_task_target_path(
            &task,
            &CategoryPolicyConfig::default(),
            &CategoryPolicyConfig::default(),
            "movie",
            &p,
            None,
            "Movie.2019.1080p.BluRay.mkv",
        )
        .expect("fields plan");
        assert!(plan.target_name.contains(" - "), "got {}", plan.target_name);
        assert!(plan.target_name.ends_with(".mkv"));
    }

    #[test]
    fn en_title_falls_back_to_latin_filename_when_original_title_not_latin() {
        let mut p = ParsedMedia {
            title: "Agent Kim Reactivated".into(),
            ..Default::default()
        };
        let tm_kr = TmdbMatch {
            tmdb_id: 296206,
            title: "金特务：本色回归".into(),
            original_title: "김부장".into(),
            ..Default::default()
        };
        assert_eq!(
            render_task_template_text("{en_title}", &p, Some(&tm_kr), ".mkv", false),
            "Agent Kim Reactivated"
        );
        assert_eq!(
            render_task_template_text("{original_title}", &p, Some(&tm_kr), ".mkv", false),
            "김부장"
        );

        p.title = "Dear You".into();
        let tm_zh = TmdbMatch {
            tmdb_id: 1671548,
            title: "给阿嬷的情书".into(),
            original_title: "给阿嬷的情书".into(),
            ..Default::default()
        };
        assert_eq!(
            render_task_template_text("{en_title}", &p, Some(&tm_zh), ".mkv", false),
            "Dear You"
        );

        // Latin TMDB original_title still wins when present.
        let tm_latin = TmdbMatch {
            original_title: "The Wandering Earth".into(),
            ..tm_zh.clone()
        };
        assert_eq!(
            render_task_template_text("{en_title}", &p, Some(&tm_latin), ".mkv", false),
            "The Wandering Earth"
        );

        // Non-Latin fallback chain ends at display title rather than dropping the segment.
        p.title = "给阿嬷的情书".into();
        p.alternate_title = String::new();
        assert_eq!(
            render_task_template_text("{en_title}", &p, Some(&tm_zh), ".mkv", false),
            "给阿嬷的情书"
        );
    }
}
