import { describe, expect, it } from "vitest";
import {
  CHAR_LIBRARY,
  DEFAULT_TASK_TEMPLATES,
  cleanupTemplateSegment,
  editableTemplateSegments,
  insertCharAt,
  insertTagAt,
  renderTemplatePreviewSegment,
  serializeTemplateSegments,
  templateTagGroups,
} from "@/pages/organizer/templateNaming";

describe("organizer template naming", () => {
  it("exposes character library and kind-specific tag groups including Season label", () => {
    expect(CHAR_LIBRARY.map(item => item.value)).toEqual([
      " ",
      ".",
      "-",
      "_",
      "(",
      ")",
      "[",
      "]",
      "{",
      "}",
    ]);
    expect(templateTagGroups("movie").some(group => group.key === "episode")).toBe(false);
    const tvEpisode = templateTagGroups("tv").find(group => group.key === "episode");
    expect(tvEpisode).toBeTruthy();
    expect(tvEpisode?.fields.some(item => item.tag === "season_word" && item.label === "Season")).toBe(true);
  });

  it("round-trips default templates through chip segments", () => {
    const folder = editableTemplateSegments(DEFAULT_TASK_TEMPLATES.movie_folder_template, false);
    expect(serializeTemplateSegments(folder, false)).toBe(DEFAULT_TASK_TEMPLATES.movie_folder_template);
    const file = editableTemplateSegments(DEFAULT_TASK_TEMPLATES.movie_template, true);
    expect(serializeTemplateSegments(file, true)).toBe(DEFAULT_TASK_TEMPLATES.movie_template);
    expect(file.some(seg => seg.kind === "tag" && seg.tag === "ext")).toBe(false);
  });

  it("previews CC-style movie and tv names with tag-based Season folder", () => {
    expect(renderTemplatePreviewSegment(DEFAULT_TASK_TEMPLATES.movie_folder_template, "movie")).toBe(
      "流浪地球 (2019) {tmdb-521777}",
    );
    expect(
      renderTemplatePreviewSegment(DEFAULT_TASK_TEMPLATES.movie_template, "movie", { filename: true }),
    ).toBe("The Wandering Earth.2019.2160p.UHD.BluRay.REMUX.HEVC.10bit.DV.60fps.DTS-HD.MA.7.1-CHD.ext");
    expect(renderTemplatePreviewSegment(DEFAULT_TASK_TEMPLATES.tv_season_folder_template, "tv")).toBe(
      "Season 01",
    );
  });

  it("cleans missing fields silently without any simulate toggle", () => {
    const preview = renderTemplatePreviewSegment("{en_title}.{episode_end}.{year}-{resource_team}{ext}", "movie", {
      filename: true,
    });
    expect(preview).not.toContain("..");
    expect(preview.endsWith(".ext")).toBe(true);
    const stem = preview.slice(0, -4);
    expect(stem.endsWith("-")).toBe(false);
    expect(stem.endsWith(".")).toBe(false);
    expect(cleanupTemplateSegment("Title.1996..BluRay")).toBe("Title.1996.BluRay");
  });

  it("inserts only palette tags and characters as independent non-editable chips", () => {
    const segs = editableTemplateSegments("{title}.{year}", false);
    const inserted = insertTagAt(segs, "resolution", 1);
    expect(serializeTemplateSegments(inserted.segments, false)).toBe("{title}{resolution}.{year}");
    const dot = insertCharAt(segs, ".", 1);
    expect(dot.segments.filter(seg => seg.kind === "text")).toHaveLength(2);
    expect(insertCharAt(segs, "中", 1).segments).toBe(segs);
  });
});
