/**
 * 通用命名插件绑定选择器：只负责把 `organizer.naming` 插件实例绑定到整理任务上。
 * 模板语法、字段渲染与配置界面均由外部命名插件自身实现，主项目不包含具体命名模板逻辑。
 */
import { useEffect, useMemo, useState } from "react"
import { Label } from "@/components/ui/label"
import { SegmentedControl } from "@/components/ui/segmented-control"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { apiFetch } from "@/lib/utils"

type PluginInstanceItem = {
  id?: string
  type?: string
  name?: string
  enabled?: boolean
  category?: string
}

export default function OrganizerNamingPluginPicker({
  pluginId,
  instanceId,
  onChange,
}: {
  pluginId: string
  instanceId: string
  onChange: (pluginId: string, instanceId: string) => void
}) {
  const mode = pluginId && instanceId ? "plugin" : "native"
  const [instances, setInstances] = useState<PluginInstanceItem[]>([])
  const [loaded, setLoaded] = useState(false)

  useEffect(() => {
    let cancelled = false
    ;(async () => {
      try {
        const res = await apiFetch("/api/plugins?category=organizer")
        const body = (await res.json().catch(() => ({}))) as {
          instances?: PluginInstanceItem[]
          data?: { instances?: PluginInstanceItem[] }
        }
        const list = Array.isArray(body.instances)
          ? body.instances
          : Array.isArray(body.data?.instances)
            ? body.data.instances
            : []
        if (!cancelled) setInstances(list.filter(i => typeof i?.id === "string" && i.id !== ""))
      } catch {
        // 插件列表拉取失败时保持下拉为空，不影响内置规则使用
      } finally {
        if (!cancelled) setLoaded(true)
      }
    })()
    return () => {
      cancelled = true
    }
  }, [])

  const boundExists = useMemo(
    () => instances.some(i => i.id === instanceId && (i.type || "") === pluginId),
    [instances, instanceId, pluginId],
  )

  return (
    <div className="space-y-2 rounded-xl border border-border bg-secondary/20 p-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Label className="text-xs">命名规则来源</Label>
        <SegmentedControl
          value={mode}
          options={[
            { value: "native", label: "内置" },
            { value: "plugin", label: "插件" },
          ]}
          onChange={value => {
            if (value === "native") onChange("", "")
          }}
        />
      </div>

      {mode === "plugin" && (
        <div className="space-y-1.5">
          <Select
            value={`${pluginId}::${instanceId}`}
            onValueChange={v => {
              const [, instId = ""] = v.split("::")
              const target = instances.find(i => i.id === instId)
              onChange(target?.type || pluginId, target?.id || instId)
            }}
          >
            <SelectTrigger className="h-8 text-xs">
              <SelectValue placeholder="选择命名插件实例" />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value={`${pluginId}::${instanceId}`}>
                {boundExists
                  ? `${instanceId}（${pluginId}）`
                  : `${instanceId}（${pluginId} · 当前不可用）`}
              </SelectItem>
              {instances
                .filter(i => i.id !== instanceId || (i.type || "") !== pluginId)
                .map(inst => (
                  <SelectItem key={`${inst.type || ""}::${inst.id}`} value={`${inst.type || ""}::${inst.id}`}>
                    {inst.name ? `${inst.name}（${inst.id}）` : inst.id}
                  </SelectItem>
                ))}
            </SelectContent>
          </Select>
          <p className="text-[11px] leading-relaxed text-muted-foreground">
            {loaded && instances.length === 0
              ? "暂无「整理命名」类别的插件实例，可在设置 → 插件包中安装 organizer 类别插件并创建实例。"
              : "目标目录与文件名由插件通过 organizer.naming 接口计算；切回「内置」即恢复原版命名。"}
          </p>
        </div>
      )}
    </div>
  )
}
