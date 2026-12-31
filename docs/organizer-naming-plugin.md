# 整理命名插件扩展点（`organizer.naming`）

本文档描述 Hexgate 整理器（`hexgate-organizer`）提供的**通用命名插件 RPC 扩展点**。宿主本身不包含任何具体的模板语法、字段标签或胶囊编辑器；所有业务命名逻辑都由外部插件实现。

## 1. 设计原则与边界

- **默认零影响**：任务未绑定命名插件时，命名计算路径与上游原版完全一致。
- **非侵入式任务配置**：绑定信息存放在 `OrganizerTaskConfig` 已有的 `extra`（`#[serde(flatten)]`）映射中，不修改 `OrganizerTaskConfig` 的固定字段。原版二进制读取/保存配置时也能保留这些键。
- **插件只返回相对结果**：插件不接触任务的物理目标根目录，也不返回绝对路径；只返回文件名（以及可选的相对子目录）。
- **宿主强制安全兜底**：
  - 插件返回的文件名禁止包含 `/`、`\`、NUL、控制字符、`.`、`..` 或空串；
  - 相对子目录必须是相对路径（禁止前导 `/`），且所有分段非空且不为 `.` / `..`；
  - 宿主拼回任务自身的目标根目录后再次做路径前缀包含校验，确保文件永远不会移出该任务配置的目标目录；
  - RPC 调用超时上限 **15 秒**（`UdsPluginClient::organizer_naming` 使用 `tokio::time::timeout`），超时或返回非法路径时：云端整理/手动重整计入失败并给出原因，本地批量整理将当前条目标记为 `failed` 并继续处理后续文件，不会静默改用错误路径或覆盖其他文件。
- **一键复原**：在任务高级选项「命名规则来源」切回「内置」（清空 `organizer_naming_plugin` / `organizer_naming_instance`），或在插件包面板卸载插件后清空绑定，任务立即恢复 100% 原版命名。

## 2. 插件包与运行约定

本扩展点复用 Hexgate 现有的 `pluginhost`（外部子进程 + UDS HTTP `vfs.v1` 客户端）：

- 新增插件类别 `"organizer"`（与 `"storage"` / `"source"` / `"downloader"` 并列）。
- 二进制文件命名前缀：`hexgate-organizer-<plugin_id>`（例如 `hexgate-organizer-templatenamer`）。
- 安装目录：`<install_root>/organizers/`（由 `PluginHostManager` 扫描、按需拉起和守护重启；支持现有 `/api/plugins/packages/install/...` 热安装 zip/tar.gz 包，`manifest.json` 里 `"category": "organizer"`）。
- 插件需在自身 manifest / `/v1/manifest` 中声明 `category: "organizer"`。包安装后可在设置 → 插件包中通过「整理命名」分类查看/卸载，并创建插件实例（`PluginInstanceConfig`）。

## 3. 任务绑定格式

在整理任务的 YAML/JSON 中（`extra` 扁平透传）：

```json
{
  "name": "我的整理任务",
  "movie_dest_path": "媒体库/电影",
  "tv_dest_path": "媒体库/电视剧",
  "organizer_naming_plugin": "templatenamer",
  "organizer_naming_instance": "my-custom-rules",
  "organizer_naming_options": {
    "some_task_option": true
  }
}
```

- `organizer_naming_plugin`：插件 ID（小写字母数字开头，可含 `_` `-`，长度 ≤ 32；兼容 `org.hexgate.` 前缀，自动归一化）。含路径分隔符等非法字符的插件 ID 会被直接忽略并回退内置规则。
- `organizer_naming_instance`：`state.config.plugins.instances` 中该插件实例的 `id`。每次调用前，宿主会通过 `PUT /v1/instances/{instance_id}`（复用 `build_remote_plugin_instance_config_json` 组装，与现有实例 action 逻辑一致）把该实例的最新持久化配置推送给插件进程，插件无需自行读取宿主的配置文件。
- `organizer_naming_options`：可选的任意 JSON/YAML 值，原样作为请求中的 `options` 传给插件（用于按任务覆盖插件实例默认配置）。

## 4. RPC 接口

宿主在发起整理/重整/直传规划前，按需自动拉起目标插件进程并调用：

```
POST /v1/instances/{instance_id}/organizer/naming
Content-Type: application/json
```

请求体（`OrganizerNamingRequest`）示例：

```json
{
  "api_version": "organizer.naming/v1",
  "instance_id": "my-custom-rules",
  "task_name": "我的整理任务",
  "source_file_name": "Movie.2026.2160p.WEB-DL.H265.AAC2.0-GROUP.mkv",
  "media_type": "movie",
  "parsed": { "...": "hexgate-organizer ParsedMedia 完整序列化字段（分辨率/编码/音频/季集等）" },
  "tmdb": { "tmdb_id": 12345, "title": "片名", "original_title": "Original Title", "year": 2026 },
  "default_rel_dir": "华语电影/片名 (2026)",
  "default_file_name": "片名 (2026).mkv",
  "default_category": "华语电影",
  "default_is_extra": false,
  "options": {}
}
```

响应体（直接返回对象，或包在 `{ "data": ... }` / `{ "result": ... }` 中均可解析）：

```json
{
  "file_name": "Movie.2026.2160p.WEB-DL.H265.AAC.2.0-GROUP.mkv",
  "rel_dir": null,
  "category": null,
  "is_extra": null
}
```

字段语义：

- `file_name`（必填）：新的目标文件名（含扩展名）。
- `rel_dir`（可选）：相对任务目标根目录的子目录（如 `"Season 01"`、`"华语电影/片名 (2026)"`）；省略或为 `null` 时**保持宿主计算出的默认目录不变**（例如只想换文件命名规则而不改目录结构的插件，只需返回 `file_name`）。
- `category` / `is_extra`（可选）：覆盖默认分类名与 extras 标记。

## 5. 覆盖的宿主执行路径

所有调用内置重命名模板的宿主执行路径均已接入 `OrganizerNamingResolver`，分为任务级绑定与全局绑定两类。

**任务级绑定（`OrganizerTaskConfig.extra`）**

1. 云端扫描整理执行（`engine.rs` 扫描循环中 `resolve_task_target_path` 之后）。
2. 云端记录手动重新整理（`engine.rs` `reorganize_record_with_request` 的 `task_config` 分支）。
3. 本地整理执行（`localtask.rs` `run_task` 电影与剧集分支，extras 分支会把 `default_is_extra` 传给插件）。
4. 本地记录手动重新整理（`localtask.rs` `reorganize_local_record`）。
5. 直传目标规划（`direct_plan.rs` `plan_direct_targets` 的电影与剧集分支，预览与执行共用同一规划函数，保证预览与实际落盘一致）。

**无任务上下文路径（全局绑定 `OrganizerConfig.extra`）**

当云端整理/手动重整记录没有关联整理任务（`task_config = None`）、或调用旧版剧集计划预览接口时，宿主会读取整理器配置段 `organizer` 的扁平 `extra` 中同名键 `organizer_naming_plugin` / `organizer_naming_instance` / `organizer_naming_options`，并用合成任务调用同一套插件 RPC：

6. 无任务默认目标路径 `engine.rs::compute_default_target_path`（经 `compute_default_target_path_hooked` 包装，覆盖未匹配任务的云端整理与 `reorganize_record` 旧包装器）。
7. 旧版剧集计划预览 `engine.rs::preview_episode_plan`（`/api/organizer/plans/preview` 返回 `target_path` 的分支）。
8. 本地孤儿记录手动重整（记录对应任务已被删除时，fallback 任务继承全局绑定键）。

未配置全局绑定时，以上路径与上游行为完全一致且 0 次插件 RPC。`format_go_media_target` 只是对外导出的纯同步旧辅助函数（仓库内无调用方），不属于执行路径，保持原样。

宿主注入点：`AppState` 相关 builder（`organizer_sub.rs` 的 `build_organizer_engine` / `build_local_organizer`、`scheduler.rs` 定时/管道任务、`state.rs` 内存扫描、`files_storage.rs` / `p115_strm.rs` 文件管理器与 STRM 手动整理）均注入了基于 `PluginHostManager` 的实现。插件业务代码（例如标签渲染、分隔符清洗、模板编辑器 UI 静态资源）可以 100% 放在独立的插件包中。
