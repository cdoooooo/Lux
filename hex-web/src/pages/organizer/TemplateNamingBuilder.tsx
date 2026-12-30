/**
 * 自定义模板命名编辑器（电影 / 剧集共用）。
 *
 * 上方是格式胶囊区 + 实时预览，下方是字段库（按分组）与字符库。
 * 胶囊样式与「默认」模式一致：点击字段/字符从末尾追加，点击整颗胶囊删除，
 * 不能键入或编辑文字；文件名末尾 `.ext` 固定不可删除。
 */
import { useMemo, useState } from "react"
import { X } from "lucide-react"
import { Button } from "@/components/ui/button"
import { Label } from "@/components/ui/label"
import { SegmentedControl } from "@/components/ui/segmented-control"
import {
  CHAR_LIBRARY,
  DEFAULT_TASK_TEMPLATE_BY_FIELD,
  appendTemplateChar,
  appendTemplateTag,
  charChipLabel,
  editableTemplateSegments,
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

  const currentField = fields.includes(activeField) ? activeField : fields[0]
  const filename = isFilenameTemplateField(currentField)
  const templateValue = task[currentField] ?? DEFAULT_TASK_TEMPLATE_BY_FIELD[currentField]
  const segments = useMemo(
    () => editableTemplateSegments(templateValue, filename),
    [templateValue, filename],
  )
  const serialized = useMemo(
    () => serializeTemplateSegments(segments, filename),
    [segments, filename],
  )
  const preview = renderTemplatePreviewSegment(serialized, kind, { filename })

  const commit = (nextSegments: TemplateSegment[]) => {
    onUpdateField(currentField, serializeTemplateSegments(nextSegments, filename))
  }
  const appendTag = (tag: string) => {
    commit(appendTemplateTag(segments, tag))
  }
  const appendChar = (value: string) => {
    commit(appendTemplateChar(segments, value))
  }
  const removeAt = (index: number) => {
    commit(removeTemplateSegmentAt(segments, index))
  }
  const resetField = () => {
    onUpdateField(currentField, DEFAULT_TASK_TEMPLATE_BY_FIELD[currentField])
  }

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

      <div className="min-h-10 rounded-md border bg-background/40 px-2 py-2">
        <div className="flex flex-wrap items-center gap-2">
          {segments.map((seg, index) => (
            <Button
              key={index}
              type="button"
              variant="outline"
              size="xs"
              title="点击删除"
              onClick={() => removeAt(index)}
              className="h-7 gap-1 border-primary/25 bg-primary/10 text-primary hover:bg-primary/15"
            >
              {seg.kind === "tag" ? templateTagLabel(seg.tag) : charChipLabel(seg.text)}
              <X className="h-3 w-3" />
            </Button>
          ))}
          {segments.length === 0 && (
            <span className="text-xs text-muted-foreground">点击下方字段或字符添加</span>
          )}
          {filename && <span className="text-xs text-muted-foreground">.ext</span>}
          <Button
            type="button"
            variant="ghost"
            size="xs"
            onClick={resetField}
            className="ml-auto text-muted-foreground hover:text-foreground"
          >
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
                  onClick={() => appendTag(item.tag)}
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
                onClick={() => appendChar(item.value)}
                className="h-7 bg-card px-2 text-foreground hover:border-primary hover:bg-card/70 hover:text-primary"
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
