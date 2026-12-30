/**
 * 自由模板命名编辑器（电影 / 剧集共用）。
 *
 * 布局遵循 Lux 现有命名规则风格：上方是格式框（胶囊字段 + 可编辑文本段 + 实时预览），
 * 下方是字段库（按分组）与字符库。模板字符串直接保存英文占位符（如 `{en_title}`），
 * 界面胶囊显示中文标签；文件名模板末尾的 `.ext` 固定锁定、不可删除。
 */
import { useMemo, useState } from "react"
import { X } from "lucide-react"
import { Button } from "@/components/ui/button"
import { Label } from "@/components/ui/label"
import { SegmentedControl } from "@/components/ui/segmented-control"
import { Switch } from "@/components/ui/switch"
import { cn } from "@/lib/utils"
import {
  CHAR_LIBRARY,
  DEFAULT_TASK_TEMPLATE_BY_FIELD,
  editableTemplateSegments,
  insertTagAt,
  insertTextAt,
  isFilenameTemplateField,
  moveTemplateSegmentAt,
  normalizeTemplateSegments,
  removeTemplateSegmentAt,
  renderTemplatePreviewSegment,
  serializeTemplateSegments,
  templateTagGroups,
  templateTagLabel,
  updateTextSegmentAt,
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
  const [simulateMissing, setSimulateMissing] = useState(false)
  const [dragIndex, setDragIndex] = useState<number | null>(null)

  const currentField = fields.includes(activeField) ? activeField : fields[0]
  const filename = isFilenameTemplateField(currentField)
  const templateValue = task[currentField] ?? DEFAULT_TASK_TEMPLATE_BY_FIELD[currentField]
  const segments = useMemo(
    () => editableTemplateSegments(templateValue, filename),
    [templateValue, filename],
  )
  const cursor = Math.min(cursors[currentField] ?? segments.length, segments.length)
  const preview = renderTemplatePreviewSegment(templateValue, kind, { filename, simulateMissing })

  const setCursor = (next: number) => {
    setCursors(prev => ({ ...prev, [currentField]: next }))
  }
  const commit = (nextSegments: TemplateSegment[], nextCursor?: number) => {
    onUpdateField(currentField, serializeTemplateSegments(nextSegments, filename))
    if (nextCursor !== undefined) setCursor(nextCursor)
  }
  const insertTag = (tag: string) => {
    const result = insertTagAt(segments, tag, cursor)
    commit(result.segments, result.cursor)
  }
  const insertChar = (value: string) => {
    const result = insertTextAt(segments, value, cursor)
    commit(result.segments, result.cursor)
  }
  const changeText = (index: number, value: string) => {
    commit(updateTextSegmentAt(segments, index, value))
  }
  const removeSegment = (index: number) => {
    commit(removeTemplateSegmentAt(segments, index), Math.min(cursor, segments.length - 1))
  }
  const resetField = () => {
    onUpdateField(currentField, DEFAULT_TASK_TEMPLATE_BY_FIELD[currentField])
    setCursors(prev => ({ ...prev, [currentField]: 0 }))
  }
  const dropOnSegment = (targetIndex: number) => {
    if (dragIndex === null || dragIndex === targetIndex) return
    commit(moveTemplateSegmentAt(segments, dragIndex, targetIndex))
    setDragIndex(null)
  }

  return (
    <div className="min-w-0 space-y-2">
      <div className="flex flex-col gap-1 sm:flex-row sm:items-end sm:justify-between">
        <Label className="shrink-0">{kind === "movie" ? "电影命名模板" : "剧集命名模板"}</Label>
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <label className="flex cursor-pointer items-center gap-1 text-[11px] text-muted-foreground">
            <Switch checked={simulateMissing} onCheckedChange={setSimulateMissing} />
            模拟缺失字段
          </label>
          <code className="max-w-full break-all rounded bg-muted px-2 py-1 text-xs text-muted-foreground">
            {preview}
          </code>
        </div>
      </div>

      <SegmentedControl
        value={currentField}
        options={fields.map(field => ({ value: field, label: FIELD_LABEL[field] }))}
        onChange={value => setActiveField(value)}
        className="max-w-full"
      />

      <div className="min-h-10 rounded-md border bg-background/40 px-2 py-2">
        <div className="flex flex-wrap items-center gap-1.5">
          {segments.map((seg, index) => (
            <span key={index} className="inline-flex items-center gap-1.5">
              {cursor === index && (
                <button
                  type="button"
                  aria-label="在此处插入"
                  onClick={() => setCursor(index)}
                  className="h-5 w-1 shrink-0 rounded-sm bg-primary"
                />
              )}
              {seg.kind === "tag" ? (
                <span
                  draggable
                  onDragStart={() => setDragIndex(index)}
                  onDragEnd={() => setDragIndex(null)}
                  onDragOver={event => event.preventDefault()}
                  onDrop={event => {
                    event.preventDefault()
                    dropOnSegment(index)
                  }}
                  className={cn(
                    "inline-flex h-7 items-center gap-1 rounded-md border border-primary/25 bg-primary/10 pl-2 pr-1 text-xs font-medium text-primary",
                    dragIndex === index && "opacity-50",
                  )}
                >
                  <button
                    type="button"
                    title={`{${seg.tag}}`}
                    onClick={() => setCursor(index)}
                    className="cursor-grab active:cursor-grabbing"
                  >
                    {templateTagLabel(seg.tag)}
                  </button>
                  <button
                    type="button"
                    aria-label="移除字段"
                    onClick={() => removeSegment(index)}
                    className="rounded p-0.5 hover:bg-primary/20"
                  >
                    <X className="h-3 w-3" />
                  </button>
                </span>
              ) : (
                <input
                  value={seg.text}
                  size={Math.max(1, seg.text.length)}
                  spellCheck={false}
                  onChange={event => changeText(index, event.target.value)}
                  onFocus={() => setCursor(index + 1)}
                  onBlur={() => commit(normalizeTemplateSegments(segments, true))}
                  className="h-7 min-w-[1ch] rounded border border-transparent bg-transparent px-0.5 font-mono text-xs text-foreground outline-none focus:border-primary/40 focus:bg-background"
                />
              )}
            </span>
          ))}
          {cursor === segments.length && (
            <button
              type="button"
              aria-label="在此处插入"
              onClick={() => setCursor(segments.length)}
              className="h-5 w-1 shrink-0 rounded-sm bg-primary"
            />
          )}
          {segments.length === 0 && (
            <span className="text-xs text-muted-foreground">点击下方字段或字符插入</span>
          )}
          {filename && <span className="text-xs text-muted-foreground">.ext</span>}
        </div>
        <div className="mt-1.5 flex justify-end">
          <Button type="button" variant="ghost" size="xs" onClick={resetField}>
            重置为默认模板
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
