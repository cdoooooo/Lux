import { useCallback, useEffect, useMemo, useState } from "react"
import { Loader2, Plus, SlidersHorizontal, Trash2 } from "lucide-react"
import { apiFetch } from "@/lib/utils"
import { getErrorMessage, type PluginActionSpec, type PluginManifest } from "@/lib/config"
import { useToast } from "@/lib/toast"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card"
import {
  Dialog,
  DialogContent,
} from "@/components/ui/dialog"
import { Input } from "@/components/ui/input"
import PluginSandboxFrame from "@/components/PluginSandboxFrame"

type OrganizerPackageLike = {
  id: string
  manifest: PluginManifest
}

type PluginInstanceItem = {
  id: string
  type?: string
  plugin_id?: string
  name?: string
  enabled?: boolean
  category?: string
}

const FALLBACK_UI_MANIFEST = {
  ui_entry: { enabled: true, entry_path: "index.html", height: 860, permissions: [] },
  actions: [
    { id: "preview_name", title: "试算预览" },
    { id: "reset_templates", title: "恢复默认模板" },
  ] satisfies PluginActionSpec[],
}

export default function OrganizerPluginInstancesPanel({
  packages,
}: {
  packages: OrganizerPackageLike[]
}) {
  const { toast } = useToast()
  const organizerPackages = useMemo(
    () => packages.filter(p => (p.manifest?.category || "").toLowerCase() === "organizer"),
    [packages],
  )
  const [instances, setInstances] = useState<PluginInstanceItem[]>([])
  const [loading, setLoading] = useState(false)
  const [creating, setCreating] = useState(false)
  const [selectedPluginId, setSelectedPluginId] = useState("")
  const [instanceName, setInstanceName] = useState("")
  const [sandboxTarget, setSandboxTarget] = useState<{
    pluginId: string
    instanceId: string
    title: string
    manifest: PluginManifest | undefined
  } | null>(null)

  const loadInstances = useCallback(async () => {
    setLoading(true)
    try {
      const res = await apiFetch("/api/plugins?category=organizer")
      const body = await res.json().catch(() => ({}))
      if (!res.ok) throw new Error(body.error || "加载实例失败")
      const list = Array.isArray(body.instances) ? body.instances : []
      setInstances(list)
    } catch (e) {
      toast({ variant: "error", text: getErrorMessage(e) })
    } finally {
      setLoading(false)
    }
  }, [toast])

  useEffect(() => {
    void loadInstances()
  }, [loadInstances])

  useEffect(() => {
    if (!selectedPluginId && organizerPackages.length > 0) {
      setSelectedPluginId(organizerPackages[0].id)
    }
  }, [organizerPackages, selectedPluginId])

  const findPackage = useCallback(
    (inst: PluginInstanceItem) => {
      const type = String(inst.type || inst.plugin_id || "").trim().toLowerCase()
      return organizerPackages.find(p => p.id.toLowerCase() === type)
    },
    [organizerPackages],
  )

  const handleCreate = async () => {
    if (!selectedPluginId) return
    setCreating(true)
    try {
      const res = await apiFetch(
        `/api/plugins/${encodeURIComponent(selectedPluginId)}/instances`,
        {
          method: "POST",
          body: JSON.stringify({
            type: selectedPluginId,
            category: "organizer",
            name: instanceName.trim() || undefined,
            enabled: true,
            extra: {},
          }),
        },
      )
      const body = await res.json().catch(() => ({}))
      if (!res.ok) throw new Error(body.error || "创建实例失败")
      setInstanceName("")
      toast({ variant: "success", text: "已创建命名插件实例" })
      await loadInstances()
    } catch (e) {
      toast({ variant: "error", text: getErrorMessage(e) })
    } finally {
      setCreating(false)
    }
  }

  const handleDelete = async (inst: PluginInstanceItem) => {
    const type = String(inst.type || inst.plugin_id || selectedPluginId).trim()
    if (!type) return
    try {
      const res = await apiFetch(
        `/api/plugins/${encodeURIComponent(type)}/instances/${encodeURIComponent(inst.id)}`,
        { method: "DELETE" },
      )
      if (!res.ok) {
        const body = await res.json().catch(() => ({}))
        throw new Error(body.error || "删除实例失败")
      }
      toast({ variant: "success", text: "已删除实例" })
      await loadInstances()
    } catch (e) {
      toast({ variant: "error", text: getErrorMessage(e) })
    }
  }

  return (
    <>
      <Card>
        <CardHeader>
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div>
              <CardTitle className="text-base">整理命名插件实例</CardTitle>
              <CardDescription className="text-xs">
                实例安装并启用后，在整理任务的命名规则里选择「插件」并绑定实例即可接管重命名。
              </CardDescription>
            </div>
            <Button variant="outline" size="sm" onClick={() => void loadInstances()} disabled={loading}>
              {loading ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : null}
              刷新
            </Button>
          </div>
        </CardHeader>
        <CardContent className="space-y-4">
          <div className="flex flex-wrap items-center gap-2">
            <select
              className="h-9 rounded-md border bg-background px-2 text-sm"
              value={selectedPluginId}
              onChange={e => setSelectedPluginId(e.target.value)}
            >
              {organizerPackages.length === 0 && <option value="">暂无已安装的整理命名插件</option>}
              {organizerPackages.map(p => (
                <option key={p.id} value={p.id}>
                  {p.manifest?.display_name || p.id}
                </option>
              ))}
            </select>
            <Input
              className="h-9 max-w-56 text-sm"
              placeholder="实例名称（可留空自动命名）"
              value={instanceName}
              onChange={e => setInstanceName(e.target.value)}
            />
            <Button
              size="sm"
              disabled={!selectedPluginId || creating}
              onClick={() => void handleCreate()}
            >
              {creating ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Plus className="h-3.5 w-3.5" />}
              新建实例
            </Button>
          </div>

          {instances.length === 0 ? (
            <p className="text-xs text-muted-foreground">尚未创建整理命名插件实例。</p>
          ) : (
            <div className="space-y-2">
              {instances.map(inst => {
                const pkg = findPackage(inst)
                const pid = pkg?.id || String(inst.type || inst.plugin_id || "")
                return (
                  <div
                    key={inst.id}
                    className="flex flex-wrap items-center justify-between gap-2 rounded-md border px-3 py-2"
                  >
                    <div className="flex items-center gap-2 text-sm">
                      <span className="font-medium">{inst.name || inst.id}</span>
                      <span className="font-mono text-xs text-muted-foreground">{inst.id}</span>
                      {pkg?.manifest?.display_name && (
                        <Badge variant="secondary">{pkg.manifest.display_name}</Badge>
                      )}
                      {inst.enabled === false && <Badge variant="outline">已停用</Badge>}
                    </div>
                    <div className="flex items-center gap-1.5">
                      <Button
                        size="sm"
                        variant="outline"
                        onClick={() =>
                          setSandboxTarget({
                            pluginId: pid,
                            instanceId: inst.id,
                            title: inst.name || inst.id,
                            manifest: pkg?.manifest,
                          })
                        }
                      >
                        <SlidersHorizontal className="h-3.5 w-3.5" />
                        配置模板
                      </Button>
                      <Button
                        size="sm"
                        variant="ghost"
                        onClick={() => void handleDelete(inst)}
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </Button>
                    </div>
                  </div>
                )
              })}
            </div>
          )}
        </CardContent>
      </Card>

      <Dialog
        open={Boolean(sandboxTarget)}
        onOpenChange={open => {
          if (!open) setSandboxTarget(null)
        }}
      >
        <DialogContent hideClose className="max-w-5xl overflow-hidden border-0 bg-transparent p-0 shadow-none">
          {sandboxTarget && (
            <PluginSandboxFrame
              pluginId={sandboxTarget.pluginId}
              instanceId={sandboxTarget.instanceId}
              manifest={{
                id: sandboxTarget.pluginId,
                display_name: sandboxTarget.title,
                version: sandboxTarget.manifest?.version || "",
                ui_entry: sandboxTarget.manifest?.ui_entry || FALLBACK_UI_MANIFEST.ui_entry,
                actions: sandboxTarget.manifest?.actions || FALLBACK_UI_MANIFEST.actions,
              }}
              title={sandboxTarget.title}
              onClose={() => setSandboxTarget(null)}
              onConfigSaved={() => void loadInstances()}
            />
          )}
        </DialogContent>
      </Dialog>
    </>
  )
}
