# 自定义模板命名插件（`templatenamer`）

Hexgate `pluginhost` 外部 UDS 插件（类别 `organizer`），配合主仓库分支 `feat/organizer-naming-hook` 提供的通用 `organizer.naming` 扩展点工作。插件目录 `organizer-plugins/templatenamer` 自带独立 `[workspace]`，不参与根 workspace 编译，也不改动根 `Cargo.lock`。

## 功能

- 接管绑定任务的重命名：电影目录、电影文件名、剧集目录、季目录、剧集文件名共 5 个模板。
- 完整复刻 `feat/organizer-template-naming` 的自定义模板引擎（47 个标签 + 字符库 10 字符 + `{tmdb-{tmdb_id}}` 嵌套标签 + 空标签分隔符清洗 + `{en_title}` 拉丁文名回退）。
- 保留任务原有的分类根目录（由宿主计算的 `default_rel_dir` 提取分类前缀），只替换片名/季/文件名结构。
- 额外花絮（extras）文件保留宿主默认花絮命名与 `<剧文件夹>/extras` 目录。
- 实例编辑器运行在宿主沙箱 iframe 内，与 `TemplateNamingBuilder` 一致的蓝胶囊交互（点标签/字符从末尾追加、点整颗胶囊删除、无 `title` 悬浮提示），支持电影/剧集双预览与插件进程实际输出核对。
- 支持任务级覆盖：任务 `extra.organizer_naming_options`（JSON 对象）里可写 `movie_folder_template`、`movie_template`、`tv_folder_template`、`tv_season_folder_template`、`tv_template` 临时覆盖实例模板，不影响实例默认值。

## 构建与打包（在 Linux x86_64 上执行）

```bash
bash organizer-plugins/templatenamer/scripts/build-package.sh
# 产物：organizer-plugins/templatenamer/dist/templatenamer-1.0.0-linux-x86_64.zip
```

也可以直接上传裸二进制 `target/release/hexgate-organizer-templatenamer`（宿主上传接口支持裸可执行文件）。

## 使用步骤（需宿主管控版本包含 `feat/organizer-naming-hook`）

1. **设置 → 插件包 → 上传插件包**：选择上面生成的 zip 上传安装。类别会自动识别为「整理命名」。
2. 在插件包的**「整理命名」筛选标签页**下方的「整理命名插件实例」卡片中：
   - 选择插件 `templatenamer`，点击**「新建实例」**。
   - 点击实例右侧**「配置模板」**打开沙箱编辑器，修改模板并点**「保存模板」**。
3. **整理任务卡片**：在任务卡片底部找到命名插件选择器，切换为**「插件」**，选择刚创建的实例。
4. 保存任务即可。此后该任务的所有整理、扫描、本地整理、手动重整、直传规划命名都会走插件的 `organizer.naming`。
5. **切回原版命名 / 卸载复原**：任务卡片选择器切回**「内置」**即恢复原版命名；卸载插件包前请先把任务切回「内置」（若任务仍绑定已卸载插件，宿主按安全策略拒绝命名、报错失败，不会静默用错名字乱放文件）。

## 安全边界与失败策略

- 插件只接收解析后的元数据与宿主默认相对目录，不接收宿主机目标绝对根路径。
- 插件只返回 `file_name` 与相对 `rel_dir`；宿主拒绝绝对路径、`..`、空段、路径分隔符与控制字符，并做目标根目录前缀包含校验。
- 单次 RPC 超时 15 秒。插件不可用/超时/返回非法结果时 fail-closed（云端记失败，本地单条标失败继续后续条目）。

## UDS 接口

| 方法 | 路径 | 说明 |
| --- | --- | --- |
| GET | `/v1/health` | `protocol: lux-uds.v1`, `api_version: vfs.v1` |
| GET | `/v1/manifest` | `id: templatenamer`, `category: organizer`, `ui_entry`, `actions` |
| PUT / PATCH / GET / DELETE | `/v1/instances/{id}` | 实例配置存取（`extra` 存 5 个模板字段） |
| POST | `/v1/instances/{id}/organizer/naming` | 模板命名计算 |
| POST | `/v1/instances/{id}/actions/preview_name` | 试算预览（沙箱 UI 调用） |
| GET | `/v1/ui-assets/index.html` | 内嵌沙箱编辑器 UI |

启动参数兼容 pluginhost：`-socket <uds_path> -state-dir <dir> -watch-stdin`（收到 stdin EOF 或 `SIGTERM` 自动退出）。
