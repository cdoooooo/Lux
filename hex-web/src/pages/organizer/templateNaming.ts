/**
 * 自由模板命名：标签分组、字符库、胶囊序列化与实时预览。
 *
 * 纯函数模块（无 React/外部依赖），预览的清洗规则与后端
 * `crates/hexgate-organizer/src/naming.rs` 保持一致。
 * 注：模板字符串直接保存英文占位符（如 `{en_title}`），界面胶囊显示中文标签。
 */

export type TemplateKind = "movie" | "tv"

export type TemplateFieldKey =
  | "movie_folder_template"
  | "movie_template"
  | "tv_folder_template"
  | "tv_season_folder_template"
  | "tv_template"

export type TemplateSegment =
  | { kind: "tag"; tag: string }
  | { kind: "text"; text: string }

export interface TemplateTagItem {
  tag: string
  label: string
}

export interface TemplateTagGroup {
  key: string
  label: string
  fields: TemplateTagItem[]
}

export const DEFAULT_TASK_TEMPLATES = {
  movie_folder_template: "{title} ({year}) {tmdb-{tmdb_id}}",
  movie_template:
    "{en_title}.{year}.{resource_pix}.{web_source}.{resource_type}.{resource_effect}.{video_encode}.{color_depth}.{video_effect}.{fps}.{audio_encode}-{resource_team}{ext}",
  tv_folder_template: "{title} ({year}) {tmdb-{tmdb_id}}",
  tv_season_folder_template: "Season {season_num}",
  tv_template:
    "{en_title}.{season_episode}.{year}.{resource_pix}.{web_source}.{resource_type}.{video_encode}.{color_depth}.{video_effect}.{fps}.{audio_encode}-{resource_team}{ext}",
} as const

export const DEFAULT_TASK_TEMPLATE_BY_FIELD: Record<TemplateFieldKey, string> = {
  movie_folder_template: DEFAULT_TASK_TEMPLATES.movie_folder_template,
  movie_template: DEFAULT_TASK_TEMPLATES.movie_template,
  tv_folder_template: DEFAULT_TASK_TEMPLATES.tv_folder_template,
  tv_season_folder_template: DEFAULT_TASK_TEMPLATES.tv_season_folder_template,
  tv_template: DEFAULT_TASK_TEMPLATES.tv_template,
}

export function isFilenameTemplateField(field: TemplateFieldKey): boolean {
  return field === "movie_template" || field === "tv_template"
}

export const CHAR_LIBRARY: ReadonlyArray<{ label: string; value: string }> = [
  { label: "空格", value: " " },
  { label: ".", value: "." },
  { label: "-", value: "-" },
  { label: "_", value: "_" },
  { label: "(", value: "(" },
  { label: ")", value: ")" },
  { label: "[", value: "[" },
  { label: "]", value: "]" },
  { label: "{", value: "{" },
  { label: "}", value: "}" },
]

export function templateTagGroups(kind: TemplateKind): TemplateTagGroup[] {
  const basic: TemplateTagGroup = {
    key: "basic",
    label: "基础信息",
    fields: [
      { tag: "title", label: kind === "movie" ? "中文标题" : "中文剧名" },
      { tag: "en_title", label: kind === "movie" ? "英文片名" : "英文剧名" },
      { tag: "year", label: kind === "movie" ? "公映年份" : "首播年份" },
      { tag: "tmdb_id", label: "TMDB编号" },
      { tag: "tmdb-{tmdb_id}", label: "TMDB标签" },
      { tag: "part", label: "分Part" },
      { tag: "resource_team", label: "制作组" },
    ],
  }
  const episode: TemplateTagGroup = {
    key: "episode",
    label: "剧集专属",
    fields: [
      { tag: "season_episode", label: "季数集数" },
      { tag: "season_num", label: "季号(补零)" },
      { tag: "season_number", label: "季号(无补零)" },
      { tag: "episode_num", label: "集号" },
    ],
  }
  const resource: TemplateTagGroup = {
    key: "resource",
    label: "资源信息",
    fields: [
      { tag: "resource_pix", label: "分辨率" },
      { tag: "web_source", label: "来源平台" },
      { tag: "resource_type", label: "介质类型" },
      { tag: "resource_effect", label: "处理方式" },
      { tag: "video_encode", label: "视频编码" },
      { tag: "color_depth", label: "色深" },
      { tag: "video_effect", label: "动态范围" },
      { tag: "fps", label: "帧率" },
      { tag: "audio_encode", label: "音频规格" },
    ],
  }
  const luxExtended: TemplateTagGroup = {
    key: "extended",
    label: "Lux 扩展字段",
    fields: [
      { tag: "source", label: "片源原文" },
      { tag: "release_type", label: "版本" },
      { tag: "hdr", label: "HDR详情" },
      { tag: "audio_codec", label: "音频编码" },
      { tag: "audio_channels", label: "声道" },
      { tag: "audio_language", label: "音轨语言" },
      { tag: "subtitle", label: "字幕" },
      { tag: "effect", label: "特效属性" },
      { tag: "edition", label: "剪辑版本" },
      { tag: "custom", label: "自定义属性" },
    ],
  }
  return kind === "tv" ? [basic, episode, resource, luxExtended] : [basic, resource, luxExtended]
}

export function templateTagLabel(tag: string): string {
  for (const group of templateTagGroups("tv")) {
    const hit = group.fields.find(item => item.tag === tag)
    if (hit) return hit.label
  }
  return tag
}

export function tokenizeTemplate(template: string): TemplateSegment[] {
  const pieces: TemplateSegment[] = []
  let textStart = 0
  let i = 0
  const pushText = (from: number, to: number) => {
    if (to > from) pieces.push({ kind: "text", text: template.slice(from, to) })
  }
  while (i < template.length) {
    if (template[i] === "{") {
      let depth = 0
      let close = -1
      for (let j = i; j < template.length; j += 1) {
        if (template[j] === "{") depth += 1
        else if (template[j] === "}") {
          depth -= 1
          if (depth === 0) {
            close = j
            break
          }
        }
      }
      if (close >= 0) {
        const inner = template.slice(i + 1, close).trim()
        if (inner !== "" && !inner.includes("/") && !inner.includes("\\")) {
          pushText(textStart, i)
          pieces.push({ kind: "tag", tag: inner })
          i = close + 1
          textStart = i
          continue
        }
      }
    }
    i += 1
  }
  pushText(textStart, template.length)
  return pieces
}

export function editableTemplateSegments(template: string, filename: boolean): TemplateSegment[] {
  const body = filename ? template.replace(/\{ext\}\s*$/, "") : template
  return normalizeTemplateSegments(tokenizeTemplate(body), true)
}

export function serializeTemplateSegments(segments: TemplateSegment[], filename: boolean): string {
  let out = ""
  for (const seg of segments) {
    if (seg.kind === "tag") out += `{${seg.tag}}`
    else out += seg.text
  }
  if (!filename) return out
  return out.endsWith("{ext}") ? out : `${out}{ext}`
}

export function normalizeTemplateSegments(
  segments: TemplateSegment[],
  dropEmptyText: boolean,
): TemplateSegment[] {
  const out: TemplateSegment[] = []
  for (const seg of segments) {
    if (seg.kind === "text") {
      if (seg.text === "" && dropEmptyText) continue
      const last = out[out.length - 1]
      if (last && last.kind === "text") {
        out[out.length - 1] = { kind: "text", text: last.text + seg.text }
        continue
      }
    }
    out.push(seg)
  }
  return out
}

function clampCursor(index: number, length: number): number {
  return Math.max(0, Math.min(index, length))
}

export function insertTagAt(
  segments: TemplateSegment[],
  tag: string,
  cursor: number,
): { segments: TemplateSegment[]; cursor: number } {
  const pos = clampCursor(cursor, segments.length)
  const next = [...segments.slice(0, pos), { kind: "tag" as const, tag }, ...segments.slice(pos)]
  return { segments: next, cursor: pos + 1 }
}

export function insertTextAt(
  segments: TemplateSegment[],
  text: string,
  cursor: number,
): { segments: TemplateSegment[]; cursor: number } {
  const pos = clampCursor(cursor, segments.length)
  if (text === "") return { segments, cursor: pos }
  const prev = segments[pos - 1]
  if (prev && prev.kind === "text") {
    const next = [...segments]
    next[pos - 1] = { kind: "text", text: prev.text + text }
    return { segments: next, cursor: pos }
  }
  const nextSeg = segments[pos]
  if (nextSeg && nextSeg.kind === "text") {
    const next = [...segments]
    next[pos] = { kind: "text", text: text + nextSeg.text }
    return { segments: next, cursor: pos + 1 }
  }
  return {
    segments: [...segments.slice(0, pos), { kind: "text", text }, ...segments.slice(pos)],
    cursor: pos + 1,
  }
}

export function updateTextSegmentAt(
  segments: TemplateSegment[],
  index: number,
  value: string,
): TemplateSegment[] {
  if (index < 0 || index >= segments.length || segments[index].kind !== "text") return segments
  return segments.map((seg, i) => (i === index ? { kind: "text", text: value } : seg))
}

export function removeTemplateSegmentAt(
  segments: TemplateSegment[],
  index: number,
): TemplateSegment[] {
  return normalizeTemplateSegments(
    segments.filter((_, i) => i !== index),
    true,
  )
}

export function moveTemplateSegmentAt(
  segments: TemplateSegment[],
  fromIndex: number,
  toIndex: number,
): TemplateSegment[] {
  if (
    fromIndex < 0 ||
    fromIndex >= segments.length ||
    toIndex < 0 ||
    toIndex >= segments.length ||
    fromIndex === toIndex
  ) {
    return segments
  }
  const from = segments[fromIndex]
  const to = segments[toIndex]
  // Dragging one tag chip onto another swaps their positions in place, keeping
  // separators anchored where they are so `{a}.{b}` becomes `{b}.{a}`.
  if (from.kind === "tag" && to.kind === "tag") {
    const next = [...segments]
    next[fromIndex] = to
    next[toIndex] = from
    return next
  }
  const next = [...segments]
  const [item] = next.splice(fromIndex, 1)
  next.splice(toIndex, 0, item)
  return normalizeTemplateSegments(next, true)
}

// ---------------------------------------------------------------------------
// Preview rendering (mirrors Rust render_template_text + cleanup_segment_delimiters)
// ---------------------------------------------------------------------------

const MOVIE_SAMPLE_TAGS: Record<string, string> = {
  title: "流浪地球",
  en_title: "The Wandering Earth",
  original_title: "The Wandering Earth",
  year: "2019",
  tmdb_id: "521777",
  "tmdb-{tmdb_id}": "{tmdb-521777}",
  season: "1",
  "season:02": "01",
  season_num: "01",
  season_number: "1",
  season_episode: "S01E01",
  episode: "1",
  "episode:02": "01",
  episode_num: "01",
  episode_end: "",
  "episode_end:02": "",
  part: "",
  resource_pix: "2160p",
  quality: "2160p",
  resolution: "2160p",
  web_source: "UHD",
  resource_type: "BluRay",
  resource_effect: "REMUX",
  source: "BluRay",
  release_type: "Remux",
  video_encode: "HEVC",
  video_codec: "HEVC",
  codec: "HEVC",
  color_depth: "10bit",
  video_effect: "DV",
  fps: "60fps",
  frame_rate: "60fps",
  audio_encode: "DTS-HD.MA.7.1",
  audio_codec: "DTS-HD MA",
  audio_channels: "7.1",
  audio_language: "国语",
  subtitle: "CHS",
  hdr: "Dolby Vision",
  effect: "3D",
  edition: "IMAX",
  release_group: "CHD",
  resource_team: "CHD",
  custom: "3Audios",
}

const SIMULATE_MISSING_TAGS = new Set([
  "tmdb-{tmdb_id}",
  "web_source",
  "resource_effect",
  "video_effect",
  "fps",
  "frame_rate",
  "resource_team",
  "release_group",
])

function previewTagValue(tag: string, kind: TemplateKind, extValue: string, simulateMissing: boolean): string | null {
  if (tag === "ext") return extValue
  if (simulateMissing && SIMULATE_MISSING_TAGS.has(tag)) return ""
  if (Object.prototype.hasOwnProperty.call(MOVIE_SAMPLE_TAGS, tag)) {
    if (kind === "tv") {
      const tvOverrides: Record<string, string> = {
        title: "怪奇物语",
        en_title: "Stranger Things",
        original_title: "Stranger Things",
        year: "2022",
        tmdb_id: "66732",
        "tmdb-{tmdb_id}": "{tmdb-66732}",
        web_source: "NF",
        resource_type: "WEB-DL",
        resource_effect: "",
        source: "WEB-DL",
        release_type: "",
        audio_encode: "Atmos.5.1",
        audio_codec: "Atmos",
        audio_channels: "5.1",
      }
      if (Object.prototype.hasOwnProperty.call(tvOverrides, tag)) return tvOverrides[tag]
    }
    return MOVIE_SAMPLE_TAGS[tag]
  }
  return null
}

function isTrailingTemplateDelim(ch: string): boolean {
  return ch === "." || ch === "_" || ch === "-" || ch === " " || ch === "\t" || ch === "–"
}

export function cleanupTemplateSegment(input: string): string {
  let s = input
  for (let iter = 0; iter < 32; iter += 1) {
    const before = s
    for (const empty of ["()", "( )", "[]", "[ ]", "【】", "【 】", "（）", "（ ）", "{}", "{ }"]) {
      s = s.split(empty).join(" ")
    }
    s = s.trim().split(/\s+/u).filter(Boolean).join(" ")
    s = s.split(" .").join(".")

    while (s.includes("..")) s = s.split("..").join(".")
    while (s.includes("__")) s = s.split("__").join("_")
    while (s.includes("- -")) s = s.split("- -").join("-")
    while (s.includes("--")) s = s.split("--").join("-")

    const pairs: ReadonlyArray<readonly [string, string]> = [
      [".-", "."],
      ["-.", "."],
      ["._", "."],
      ["_.", "."],
      ["-_", "-"],
      ["_-", "-"],
    ]
    for (const [pat, repl] of pairs) {
      while (s.includes(pat)) s = s.split(pat).join(repl)
    }

    while (s.length > 0) {
      const first = s[0]
      if (first === "-" || first === "–" || first === "." || first === "_" || /\s/u.test(first)) s = s.slice(1)
      else break
    }
    while (s.length > 0) {
      const last = s[s.length - 1]
      if (last === "-" || last === "–" || last === "." || last === "_" || /\s/u.test(last)) s = s.slice(0, -1)
      else break
    }

    if (s === before) return s
  }
  return s
}

export function renderTemplatePreviewSegment(
  template: string,
  kind: TemplateKind,
  options?: { filename?: boolean; simulateMissing?: boolean },
): string {
  const filename = options?.filename ?? false
  const simulateMissing = options?.simulateMissing ?? false
  const extValue = filename ? ".mkv" : ""
  const bodyTemplate = filename ? template.replace(/\{ext\}/g, "") : template
  let out = ""

  for (const seg of tokenizeTemplate(bodyTemplate)) {
    if (seg.kind === "text") {
      out += seg.text.replace(/[\\/]/g, " ")
      continue
    }
    const value = previewTagValue(seg.tag, kind, extValue, simulateMissing)
    if (value === null) {
      out += `{${seg.tag}}`
    } else if (value.trim() === "") {
      while (out.length > 0 && isTrailingTemplateDelim(out[out.length - 1])) {
        out = out.slice(0, -1)
      }
    } else {
      out += value.trim()
    }
  }

  let cleaned = cleanupTemplateSegment(out)
  if (cleaned === "" || cleaned === "." || cleaned === "..") {
    cleaned = kind === "movie" ? "流浪地球" : "怪奇物语"
  }
  return filename ? `${cleaned}.ext` : cleaned
}
