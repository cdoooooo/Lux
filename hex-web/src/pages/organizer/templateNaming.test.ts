import assert from "node:assert/strict"
import test from "node:test"

import {
  CHAR_LIBRARY,
  DEFAULT_TASK_TEMPLATE_BY_FIELD,
  DEFAULT_TASK_TEMPLATES,
  charChipLabel,
  cleanupTemplateSegment,
  editableTemplateSegments,
  insertCharAt,
  insertTagAt,
  isFilenameTemplateField,
  removeTemplateSegmentAt,
  renderTemplatePreviewSegment,
  serializeTemplateSegments,
  templateTagGroups,
  templateTagLabel,
  tokenizeTemplate,
} from "./templateNaming.ts"
import type { TemplateFieldKey } from "./templateNaming.ts"

test("char library exposes space, dot, dash, underscore, and brackets", () => {
  const values = CHAR_LIBRARY.map(item => item.value)
  assert.deepEqual(values, [" ", ".", "-", "_", "(", ")", "[", "]", "{", "}"])
})

test("tag groups adapt labels by kind and include episode group only for tv", () => {
  const movieGroups = templateTagGroups("movie")
  const tvGroups = templateTagGroups("tv")
  assert.ok(!movieGroups.some(g => g.key === "episode"))
  assert.ok(tvGroups.some(g => g.key === "episode"))
  const movieTitle = movieGroups[0].fields.find(f => f.tag === "title")
  const tvTitle = tvGroups[0].fields.find(f => f.tag === "title")
  assert.equal(movieTitle?.label, "中文标题")
  assert.equal(tvTitle?.label, "中文剧名")

  // Every palette tag round-trips through the chip editor without loss.
  for (const group of [...movieGroups, ...tvGroups]) {
    for (const item of group.fields) {
      const template = `{${item.tag}}{ext}`
      const segs = editableTemplateSegments(template, true)
      assert.deepEqual(segs, [{ kind: "tag", tag: item.tag }])
      assert.equal(serializeTemplateSegments(segs, true), template)
    }
  }
})

test("nested tmdb tag stays one chip and filename ext is fixed at end", () => {
  const segs = editableTemplateSegments(DEFAULT_TASK_TEMPLATES.movie_folder_template, false)
  assert.ok(segs.some(s => s.kind === "tag" && s.tag === "tmdb-{tmdb_id}"))
  const joined = serializeTemplateSegments(segs, false)
  assert.equal(joined, DEFAULT_TASK_TEMPLATES.movie_folder_template)

  const fileSegs = editableTemplateSegments(DEFAULT_TASK_TEMPLATES.movie_template, true)
  assert.ok(!fileSegs.some(s => s.kind === "tag" && s.tag === "ext"))
  assert.equal(serializeTemplateSegments(fileSegs, true), DEFAULT_TASK_TEMPLATES.movie_template)
  assert.ok(isFilenameTemplateField("movie_template"))
  assert.ok(!isFilenameTemplateField("movie_folder_template"))
})

test("insert and remove segments are click-only chips that never merge or accept free text", () => {
  const base = editableTemplateSegments("{title}.{year}", false)
  assert.deepEqual(base, [
    { kind: "tag", tag: "title" },
    { kind: "text", text: "." },
    { kind: "tag", tag: "year" },
  ])

  const r1 = insertTagAt(base, "resolution", 1)
  assert.equal(serializeTemplateSegments(r1.segments, false), "{title}{resolution}.{year}")

  // Each character-library click creates one independent char chip.
  const twoTags = editableTemplateSegments("{title}{year}", false)
  const r2 = insertCharAt(twoTags, ".", 1)
  assert.equal(serializeTemplateSegments(r2.segments, false), "{title}.{year}")
  assert.equal(r2.cursor, 2)
  const r3 = insertCharAt(r2.segments, ".", 2)
  assert.deepEqual(r3.segments, [
    { kind: "tag", tag: "title" },
    { kind: "text", text: "." },
    { kind: "text", text: "." },
    { kind: "tag", tag: "year" },
  ])

  // Characters outside CHAR_LIBRARY (including Chinese) cannot be inserted.
  const rejected = insertCharAt(twoTags, "中", 1)
  assert.deepEqual(rejected, { segments: twoTags, cursor: 1 })

  // Removing one segment never merges neighbors into a multi-char text block.
  const removed = removeTemplateSegmentAt(editableTemplateSegments("{a}-{b}-{c}", false), 2)
  assert.deepEqual(removed, [
    { kind: "tag", tag: "a" },
    { kind: "text", text: "-" },
    { kind: "text", text: "-" },
    { kind: "tag", tag: "c" },
  ])
  assert.equal(serializeTemplateSegments(removed, false), "{a}--{c}")

  // Legacy non-library characters are stripped when loading, never editable.
  assert.equal(
    serializeTemplateSegments(editableTemplateSegments("{title}.中文{year}", false), false),
    "{title}.{year}",
  )

  assert.equal(charChipLabel(" "), "空格")
  assert.equal(charChipLabel("."), ".")

  // Unbalanced literal brace from character library stays literal text.
  const braceSegs = tokenizeTemplate("({title})")
  assert.deepEqual(braceSegs, [{ kind: "text", text: "(" }, { kind: "tag", tag: "title" }, { kind: "text", text: ")" }])
  assert.deepEqual(tokenizeTemplate("}"), [{ kind: "text", text: "}" }])
})

test("default templates preview in expected CC-style layout and keep title spaces", () => {
  const movieFolder = renderTemplatePreviewSegment(DEFAULT_TASK_TEMPLATES.movie_folder_template, "movie")
  assert.equal(movieFolder, "流浪地球 (2019) {tmdb-521777}")

  const movieFile = renderTemplatePreviewSegment(DEFAULT_TASK_TEMPLATES.movie_template, "movie", { filename: true })
  assert.equal(
    movieFile,
    "The Wandering Earth.2019.2160p.UHD.BluRay.REMUX.HEVC.10bit.DV.60fps.DTS-HD.MA.7.1-CHD.ext",
  )

  const tvSeason = renderTemplatePreviewSegment(DEFAULT_TASK_TEMPLATES.tv_season_folder_template, "tv")
  assert.equal(tvSeason, "Season 01")
  assert.equal(
    templateTagLabel("season_word"),
    "Season",
  )
  assert.deepEqual(
    editableTemplateSegments(DEFAULT_TASK_TEMPLATES.tv_season_folder_template, false),
    [
      { kind: "tag", tag: "season_word" },
      { kind: "text", text: " " },
      { kind: "tag", tag: "season_num" },
    ],
  )
  // Season tag value itself never carries a trailing space.
  assert.equal(renderTemplatePreviewSegment("{season_word}X", "tv"), "SeasonX")

  const tvFile = renderTemplatePreviewSegment(DEFAULT_TASK_TEMPLATES.tv_template, "tv", { filename: true })
  assert.equal(
    tvFile,
    "Stranger Things.S01E01.2022.2160p.NF.WEB-DL.HEVC.10bit.DV.60fps.Atmos.5.1-CHD.ext",
  )
})

test("preview silently cleans missing fields without any toggle", () => {
  const fields: TemplateFieldKey[] = [
    "movie_folder_template",
    "movie_template",
    "tv_folder_template",
    "tv_season_folder_template",
    "tv_template",
  ]
  for (const field of fields) {
    const tpl = DEFAULT_TASK_TEMPLATE_BY_FIELD[field]
    const isFile = isFilenameTemplateField(field)
    const kind = field.startsWith("tv") ? "tv" : "movie"
    const preview = renderTemplatePreviewSegment(tpl, kind, { filename: isFile })
    assert.ok(!preview.includes(".."), `${field}: ${preview}`)
    assert.ok(!preview.includes("()") && !preview.includes("{}"), `${field}: ${preview}`)
    if (isFile) {
      assert.ok(preview.endsWith(".ext"), preview)
      const stem = preview.slice(0, -4)
      assert.ok(!stem.endsWith("-") && !stem.endsWith(".") && !stem.startsWith("."), preview)
    }
  }
  // {episode_end} sample is empty: its adjacent dot is elided automatically.
  assert.equal(renderTemplatePreviewSegment("{title}.{episode_end}.{year}", "movie"), "流浪地球.2019")
  assert.equal(cleanupTemplateSegment("Title.1996..BluRay"), "Title.1996.BluRay")
  assert.equal(cleanupTemplateSegment("Title.1996.-CHD"), "Title.1996.CHD")
})
