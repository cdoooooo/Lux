/**
 * 自定义模板命名编辑器（电影 / 剧集共用）。
 *
 * 上方是格式胶囊区 + 实时预览，下方是字段库（按分组）与字符库。
 * 格式区只能点击添加、点击 × 删除，不能键入或编辑任何文字：
 * 字段胶囊显示中文标签（Season 标签显示 Season），字符胶囊一字符一颗，
 * 模板字符串保存英文占位符（如 `{en_title}`），文件名末尾 `.ext` 固定不可删除。
 */
import { useMemo, useState } from "react"
import { X } from "lucide-react"
import { Button } from "@/components/ui/button"
import { Label } from "@/components/ui/label"
import { SegmentedControl } from "@/components/ui/segmented-control"
import { cn } from "@/lib/utils"
import {
  CHAR_LIBRARY,
  DEFAULT_TASK_TEMPLATE_BY_FIELD,
  charChipLabel,
  editableTemplateSegments,
  insertCharAt,
  insertTagAt,
  isFilenameTemplateField,
  removeTemplateSegmentAt,
  renderTemplatePreviewSegment,
  serializeTemplateSegments,
  templateTagGroups,
  templateTagLabel,
  type TemplateFieldKey,
  type TemplateSegment,
} from "./templateNaming"
import type { OrganizerTask } from "./types"

const FIELD_LABEL: Record<TemplateFieldKey, string> = {
  movie_folder_template: "电影文件夹",
  movie_template: "电影文件名",
  tv_folder_template: "剧集文件夹",
  tv_season_folder_template: "季文件夹",
  tv_template: "剧集文件名",
}

const MOVIE_FIELDS: TemplateFieldKey[] = ["movie_folder_template", "movie_template"]
const TV_FIELDS: TemplateFieldKey[] = [
  "tv_folder_template",
  "tv_season_folder_template",
  "tv_template",
]

export default function TemplateNamingBuilder({
  kind,
  task,
  onUpdateField,
}: {
  kind: "movie" | "tv"
  task: OrganizerTask
  onUpdateField: (field: TemplateFieldKey, value: string) => void
}) {
  const fields = kind === "movie" ? MOVIE_FIELDS : TV_FIELDS
  const [activeField, setActiveField] = useState<TemplateFieldKey>(fields[0])
  const [cursors, setCursors] = useState<Partial<Record<TemplateFieldKey, number>>>({})

  const currentField = fields.includes(activeField) ? activeField : fields[0]
  const filename = isFilenameTemplateField(currentField)
  const templateValue = task[currentField] ?? DEFAULT_TASK_TEMPLATE_BY_FIELD[currentField]
  const segments = useMemo(
    () => editableTemplateSegments(templateValue, filename),
    [templateValue, filename],
  )
  const cursor = Math.min(cursors[currentField] ?? segments.length, segments.length)
  const serialized = useMemo(
    () => serializeTemplateSegments(segments, filename),
    [segments, filename],
  )
  const preview = renderTemplatePreviewSegment(serialized, kind, { filename })

  const setCursor = (next: number) => {
    setCursors(prev => ({ ...prev, [currentField]: next }))
  }
  const commit = (nextSegments: TemplateSegment[], nextCursor: number) => {
    onUpdateField(currentField, serializeTemplateSegments(nextSegments, filename))
    setCursor(nextCursor)
  }
  const insertTag = (tag: string) => {
    const result = insertTagAt(segments, tag, cursor)
    commit(result.segments, result.cursor)
  }
  const insertChar = (value: string) => {
    const result = insertCharAt(segments, value, cursor)
    commit(result.segments, result.cursor)
  }
  const removeSegment = (index: number) => {
    const next = removeTemplateSegmentAt(segments, index)
    const nextCursor = index < cursor ? cursor - 1 : Math.min(cursor, next.length)
    commit(next, nextCursor)
  }
  const resetField = () => {
    onUpdateField(currentField, DEFAULT_TASK_TEMPLATE_BY_FIELD[currentField])
    setCursors(prev => {
      const next = { ...prev }
      delete next[currentField]
      return next
    })
  }

  const cursorSlot = (index: number) => (
    <button
      type="button"
      aria-label={`在位置 ${index + 1} 插入`}
      title="点击选择在此位置插入"
      onClick={() => setCursor(index)}
      className="flex h-7 w-2 shrink-0 items-center justify-center rounded hover:bg-primary/10"
    >
      <span
        className={cn(
          "h-4 w-0.5 rounded-full",
          cursor === index ? "bg-primary" : "bg-transparent",
        )}
      />
    </button>
  )

  return (
    <div className="min-w-0 space-y-2">
      <div className="flex flex-col gap-1 sm:flex-row sm:items-end sm:justify-between">
        <Label className="shrink-0">{kind === "movie" ? "电影自定义命名" : "剧集自定义命名"}</Label>
        <code className="max-w-full break-all rounded bg-muted px-2 py-1 text-xs text-muted-foreground">
          {preview}
        </code>
      </div>

      <SegmentedControl
        value={currentField}
        options={fields.map(field => ({ value: field, label: FIELD_LABEL[field] }))}
        onChange={value => setActiveField(value)}
        className="max-w-full"
      />

      <div className="min-h-11 rounded-md border bg-background/40 px-2 py-2">
        <div className="flex flex-wrap items-center gap-1.5">
          {segments.map((seg, index) => (
            <span key={index} className="inline-flex items-center gap-1">
              {cursorSlot(index)}
              {seg.kind === "tag" ? (
                <span
                  className={cn(
                    "inline-flex h-7 items-center gap-1 rounded-md border border-primary/25 bg-primary/10 pl-2 pr-1 text-xs font-medium text-primary",
                  )}
                >
                  <button
                    type="button"
                    title={`{${seg.tag}}（点此选中后方插入位置）`}
                    onClick={() => setCursor(index + 1)}
                    className="cursor-pointer"
                  >
                    {templateTagLabel(seg.tag)}
                  </button>
                  <button
                    type="button"
                    aria-label={`移除${templateTagLabel(seg.tag)}`}
                    title="删除"
                    onClick={() => removeSegment(index)}
                    className="rounded p-0.5 hover:bg-primary/20"
                  >
                    <X className="h-3 w-3" />
                  </button>
                </span>
              ) : (
                <span
                  title={`字符 ${charChipLabel(seg.text)}（点此选中后方插入位置）`}
                  className="inline-flex h-7 items-center gap-1 rounded-md border border-border bg-muted/50 pl-2 pr-1 font-mono text-xs text-foreground"
                >
                  <button
                    type="button"
                    onClick={() => setCursor(index + 1)}
                    className="cursor-pointer"
                  >
                    {charChipLabel(seg.text)}
                  </button>
                  <button
                    type="button"
                    aria-label={`移除字符 ${charChipLabel(seg.text)}`}
                    title="删除"
                    onClick={() => removeSegment(index)}
                    className="rounded p-0.5 hover:bg-foreground/10"
                  >
                    <X className="h-3 w-3" />
                  </button>
                </span>
              )}
            </span>
          ))}
          {cursorSlot(segments.length)}
          {segments.length === 0 && (
            <span className="text-xs text-muted-foreground">点击下方字段或字符添加</span>
          )}
          {filename && <span className="text-xs text-muted-foreground">.ext</span>}
        </div>
        <div className="mt-1.5 flex flex-wrap items-center justify-between gap-2">
          <span className="text-[11px] text-muted-foreground">
            点击字段/字符在蓝线处插入，点 × 删除；不可手动输入
          </span>
          <Button type="button" variant="ghost" size="xs" onClick={resetField}>
            重置为初始模板
          </Button>
        </div>
      </div>

      <div className="space-y-2">
        {templateTagGroups(kind).map(group => (
          <div key={group.key} className="space-y-1">
            <span className="text-[11px] text-muted-foreground">{group.label}</span>
            <div className="flex flex-wrap gap-1.5">
              {group.fields.map(item => (
                <Button
                  key={item.tag}
                  type="button"
                  variant="outline"
                  size="xs"
                  title={`{${item.tag}}`}
                  onClick={() => insertTag(item.tag)}
                  className="h-7 bg-card text-foreground hover:border-primary hover:bg-card/70 hover:text-primary"
                >
                  {item.label}
                </Button>
              ))}
            </div>
          </div>
        ))}
        <div className="space-y-1">
          <span className="text-[11px] text-muted-foreground">字符库</span>
          <div className="flex flex-wrap gap-1.5">
            {CHAR_LIBRARY.map(item => (
              <Button
                key={item.label}
                type="button"
                variant="outline"
                size="xs"
                title={item.label}
                onClick={() => insertChar(item.value)}
                className="h-7 min-w-7 bg-card px-2 font-mono text-foreground hover:border-primary hover:bg-card/70 hover:text-primary"
              >
                {item.label}
              </Button>
            ))}
          </div>
        </div>
      </div>
    </div>
  )
}
