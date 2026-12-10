# 适配器优先纠偏方案（2026-12-07）

> 决策：停止以自研平台业务模块作为主线。保留已有 Tauri/Vue/Rust、SQLite、凭证和淘宝 TOP 代码；新功能优先通过成熟上游 CLI / HTTP / MCP / 独立进程集成。不开启大规模重写，不把“仓库里有代码”当成“真实业务已验收”。

## 1. 当前仓库事实

检查基线：`work/g7.2-b-concurrency-recovery`，commit `c619e251961949e0bf202b0c443a33f362ace2d4`。

- `main` 当前只有 README.md；主要应用代码存在工作分支，尚未形成统一主干产品。
- 现有应用使用 Tauri 2 + Vue 3 + TypeScript + Rust。
- 现有业务源文件集中在 `src-tauri/src/taobao_*`、`review_store.rs`、`file_store.rs`、`local_data.rs`、`src/App.vue`。
- 没有发现已落地的通用上游插件注册表、sidecar 进程管理器或平台适配器目录。
- 当前已有代码不是全部浪费：本地数据库、凭证、素材归档、任务状态、淘宝 TOP 接口可以保留，作为桌面宿主和必要的自研官方 API 适配器。
- 本文不把 CI、README、静态代码检查视为真实平台端到端验收。

## 2. 上游项目初筛（必须固定 commit 后再做二次审查）

状态定义：
- **候选**：值得做隔离 POC，不代表已经集成或真实可用。
- **阻断**：当前不进入商业安装包，需先解决许可证/权限/兼容问题。
- **排除**：功能不匹配或只是脚手架，不投入集成。

| 平台/用途 | 上游项目 | 许可证/近期状态 | 已确认能力 | 运行/兼容性 | 结论 |
|---|---|---|---|---|---|
| 拼多多官方 API | [niltor/open-pdd-net-sdk](https://github.com/niltor/open-pdd-net-sdk) | Apache-2.0；2026-03-30 有推送；约 178 stars；NuGet SDK | 拼多多 OpenAPI .NET SDK；README 展示 OAuth、商品推荐、商品/订单等 API | .NET 8+ / .NET Standard 2.1；可考虑 self-contained sidecar；当前 dev 分支有更新但 release 标签较旧 | **PDD 官方 API POC 候选**。需核实当前 API 目录、应用权限、构建和三平台 self-contained 发布 |
| 拼多多官方 API 备选 | [whalesky-labs/pdd-sdk-php](https://github.com/whalesky-labs/pdd-sdk-php) | MIT；2026-10-05 更新；Packagist v1.1.0 | README 自述覆盖 27 分类、287 个 API；签名、OAuth、Guzzle 7 | PHP 8.1+、Composer；需要随包管理 PHP runtime | **备选**。近期且接口覆盖较广，但维护者体量小（约 3 stars），须独立核验 API 清单和 PHP runtime |
| 京东商品研究（Windows） | [qs3c/E-commerce-cli](https://github.com/qs3c/E-commerce-cli) | MIT；2026-08-27 更新；约 2 stars | JD 商品搜索/详情、批次恢复、CSV/JSONL、Excel 报告；JSON CLI | Node >=22.12；`package.json` 明确 `os: ["win32"]`，README 标注 Windows | **仅作 Windows 候选/架构参考**。不满足当前 Mac 双架构目标；不直接纳入跨平台发行 |
| 抖音/下载 | [jiji262/douyin-downloader](https://github.com/jiji262/douyin-downloader) | MIT；2026-12-02 有推送；约 12.8k stars | CLI 批量下载视频/图文/合集/音乐；主页/单条/增量/失败重试；SQLite 去重；可选 REST API；Agent 子命令可 JSON 输出 | Python 3.10+；README 明确 Windows/macOS/Linux；浏览器登录可选安装 Playwright | **首选下载适配器 POC**。固定 commit；先跑 CLI/REST smoke 和测试，再验证用户自有/有权保存内容；Cookie/config 默认文件化，必须迁移到私有目录并保护 |
| 抖音、小红书及多平台内容发布 | [dreammis/social-auto-upload](https://github.com/dreammis/social-auto-upload) | MIT；2026-11-27 有推送；约 17.3k stars | 统一 `sau` CLI；README 列出抖音、小红书视频/图文发布及多个其他平台 | Python 3.10–3.12；uv + patchright + Chromium；安装文档含 Windows PowerShell 与 macOS/Linux 步骤 | **首选发布适配器 POC**。先调用 CLI，不复制业务源码；必须验证登录、预览/确认、发布回执、失败语义和 Windows/macOS 实包 |
| 闲鱼商品监控 | [Usagi-org/ai-goofish-monitor](https://github.com/Usagi-org/ai-goofish-monitor) | MIT；2026-12-05 有推送；约 21.7k stars | 多任务关键词监控、价格/地区过滤、定时任务、AI 分析、通知、SQLite、FastAPI/Web UI | README 提供 Windows 免预装 Python 的打包 ZIP；依赖 Playwright、AI Key。Mac ARM64/Intel 发行包尚未核实 | **闲鱼监控 POC**。以本地 sidecar 运行并复用其 API；隐藏/不暴露其独立 Web 管理界面。先验证 API 和 Mac 打包，不把监控能力说成发布/交易能力 |
| 京东/淘宝只读商品研究 | [HaonanYu123/JD-Taobao-MCP](https://github.com/HaonanYu123/JD-Taobao-MCP) | MIT；最后推送 2026-08-26 | Playwright 可见浏览器；商品搜索、详情、价格、店铺、规格、有限评价与截图；默认只读 | Python 3.11+、Playwright；仓库有 Windows 安装脚本；Mac 尚需实测 | **只读研究 POC**。适合人工参与的低频商品查询，不适合作为高并发采集器；不绕过验证码/风控 |
| 小红书 CLI/MCP 备选 | [Youhai020616/xiaohongshu](https://github.com/Youhai020616/xiaohongshu) | MIT；最后推送 2026-09-12；约 33 stars | 搜索、发布、互动、导出；MCP + CDP 双引擎；统一 JSON 输出 | README 声明 CLI/CDP 支持 Windows、macOS ARM64、macOS Intel；上游 MCP 二进制在 macOS Intel 不支持，可用 CDP | **备选，不优先于 social-auto-upload**。README 将项目标注 Alpha 且有平台自动化风险提示；只做隔离 POC |
| 抖音等平台作品下载 | [Johnserf-Seed/f2](https://github.com/Johnserf-Seed/f2) | 仓库标注 Apache-2.0；最后推送 2026-10-19 | Douyin、TikTok、Twitter、微博等作品下载与接口数据处理 | Python >=3.11；项目声明 OS Independent | **许可证阻断**。README 另有“仅供学习/研究”及商业化须注明仓库、不得删版权信息等额外使用声明。Apache-2.0 与 README 额外声明之间需法律/上游书面澄清；未澄清前不打包、不分发 |
| 闲鱼协议 SDK | [XianyuStudio/goofish-client](https://github.com/XianyuStudio/goofish-client) | GPL-3.0；2026-01-22 最后推送 | 搜索、用户资料、收藏、订单、IM 等 SDK 能力（README 声称） | Node >=14；npm 包；README 明确“仅供学习和研究” | **商业分发阻断**。GPL-3.0 对分发和衍生/组合方式有相应义务；闭源客户端集成前必须做法律分析并确认上游使用范围 |
| 拼多多只读页面 | [tamnd/pinduoduo-cli](https://github.com/tamnd/pinduoduo-cli) | Apache-2.0；2026-06-29 创建，只有 2 commits | 目前只有通用 page fetch 和 links 操作 | Go 单二进制，CLI/HTTP/MCP 结构 | **排除当前版本**。仓库自身说明这是 scaffold，尚未实现拼多多具体资源类型，不能把它宣传成已完成的 PDD 采集器 |
| 淘宝评价爬虫备选 | [LeapYa/taobao-review-crawler](https://github.com/LeapYa/taobao-review-crawler) | GitHub API 未识别到许可证；2026-11 有更新 | mtop 评价采集、CSV/JSONL、断点续采（README 自述） | Python + 登录态/Cookie + Chrome | **排除商业包**。无明确许可证；README 使用“绕过风控”等描述且要求仅本地研究，不能作为商业发行依赖 |
| 多平台视频下载桌面参考 | [video-bulk-downloader-with-PH](https://github.com/biaoHuynh/video-bulk-downloader-with-PH) | GitHub API 未识别到许可证；2026-06 更新 | Electron 本地桌面，按平台选择 F2/yt-dlp/BBDown 引擎 | Electron/Node/SQLite/ffmpeg，README 自述支持 Windows 桌面 | **仅作架构参考**。无明确许可证，不能复制或打包其代码/二进制 |

### 初筛结论

1. 当前可优先做的真实封装 POC 是 `social-auto-upload`（抖音/小红书发布）和 `ai-goofish-monitor`（闲鱼监控）。
2. 京东/淘宝先用 `JD-Taobao-MCP` 验证只读商品研究；淘宝评价已有自研 TOP 代码可保留，但必须用真实授权凭证完成线上 POC。
3. 目前没有通过许可证门禁的 F2 商业分发方案；先单独评估许可证清晰的下载引擎，不因缺少下载器而重写整个桌面宿主。
4. 抖音下载已有许可证清晰、近期活跃的候选 `jiji262/douyin-downloader`，优先验证其 CLI/REST 接口，不自研下载核心。
5. 拼多多已找到官方 OpenAPI SDK 候选（`niltor/open-pdd-net-sdk` Apache-2.0、`whalesky-labs/pdd-sdk-php` MIT），但这类 SDK 只封装获批 API，不是任意商品网页爬虫；必须先核实应用权限和接口覆盖。
6. 目前没有通过商业使用和三平台兼容门禁的 PDD 网页采集器；旧版 PDD crawler 有无许可证/明确非商业限制/绕过验证描述，均不进入商业包。

## 3. 官方权限边界（产品能力矩阵必须如实呈现）

- 抖音官方 `video.create` 需要申请权限和用户授权；官方规范要求用户明确感知代发布动作。参考：[创建视频](https://open.douyin.com/platform/resource/docs/openapi/video-management/douyin/create/create-video)、[内容发布接入方案](https://open.douyin.com/platform/resource/docs/ability/content-management/douyin-publish-solution/)。
- 小红书开放平台 Scope 文档当前列出首期已开放 `basic_info`；`write_notes` 仍属规划中/敏感权限，需额外审核。参考：[小红书 Scope](https://openaccount.xiaohongshu.com/docs/scope)。因此不能把第三方网页自动化称作官方开放 API。
- 闲鱼合作方服务端接入文档要求服务端接入聚石塔，并对用户/订单数据存储有部署要求。参考：[闲鱼合作方服务端接入](https://open.goofish.com/doc/development/dev/server.html)。本地桌面端不能假设拥有该合作方权限。
- 淘宝开放平台商品接口按 API 的授权标签、应用身份和接口用途开放；不能把卖家商品管理 API 误认为面向任意商品的通用搜索 API。参考：[淘宝商品 API](https://developer.alibaba.com/docs/api.htm?apiId=10)。
- 其他平台未核实到的 API/权限，一律标记“待平台申请/待核实”，不得根据第三方项目 README 推断官方授权。

## 4. 新架构：桌面宿主 + 独立上游 Sidecar

### 桌面宿主保留
- Tauri 2 + Vue 3 现有壳子，不重写 UI。
- 本地账号别名、系统凭证库、统一任务中心、素材索引、日志和配置保留。
- SQLite 作为宿主自己的索引和任务状态库；不得直接接管/篡改上游私有数据库，除非上游明确提供 API。

### 上游适配器统一契约
每个适配器独立版本化，优先复用上游公开 CLI / HTTP / MCP：
- `manifest.json`：id、version、platforms、upstream_url、upstream_commit、license、capabilities、entrypoint、healthcheck。
- `start()` / `stop()` / `health()` / `login()` / `execute()` / `cancel()` / `collect_logs()`。
- 任务输入/输出使用 versioned JSON schema；stdout 只保留机器可读结果，stderr 写运行日志。
- 宿主统一做进程启动、超时、取消、崩溃恢复、重试策略和用户确认；不复制上游核心爬虫/上传实现。
- 上游登录会话按平台和账号隔离，凭证存系统 Keychain/Credential Manager；不在 SQLite 明文存 Cookie/Secret，不上传云端。
- Sidecar 仅监听 loopback；启动时使用随机端口/令牌；进程退出后清理端口和临时目录。
- 上游原生 Web UI 默认关闭或仅允许本机受控入口；统一由宿主 UI 展示业务数据。
- 不承诺所有平台都具有相同能力。每个 capability 必须有状态：available / needs_login / needs_permission / unsupported / blocked / failed。

### 打包策略
- 用户不安装 Python、Node、Go、Java；发行包内含经锁定的运行时和必要浏览器依赖。
- 每个 OS/CPU 架构单独构建：Windows x64、macOS ARM64、macOS Intel。
- 优先按需下载/安装经过签名和校验的适配器运行时；若离线安装包必须包含，则在安装包中打包。
- 上游二进制与资源必须固定版本/commit，记录 SHA-256、许可证、来源 URL 和 SBOM；禁止运行时盲目拉取 `latest`。
- 不把开发工具链、源码仓库、Cookie、测试账号或用户数据打进发行包。

## 5. 近期执行计划（以可运行 POC 为第一优先级）

### R1 — 上游清单与法律/运行门禁
- [x] 完成第一轮上游项目检索与许可证/能力初筛。
- [ ] 对首选候选固定 commit、读取完整 LICENSE、NOTICE、依赖许可证和发布条款。
- [ ] 为每个候选建立 Windows x64 / macOS ARM64 / macOS Intel 构建与运行矩阵。
- [ ] 明确每项能力是官方 API、上游网页自动化还是第三方协议实现。
- [ ] 许可证/平台条款未通过的项目不得进入安装包。

### R2 — 第一个真实封装：social-auto-upload
- [ ] 锁定上游版本/commit 和依赖锁文件。
- [ ] 建立 sidecar 启动器，先不复制 `uploader/` 业务代码。
- [ ] 跑通 `sau --help`、抖音登录状态检查、小红书登录状态检查。
- [ ] 在用户明确确认后，使用用户自有测试素材做一次私密/可控测试发布；检查平台侧结果，不以 CLI 退出码冒充发布成功。
- [ ] Windows x64、macOS ARM64、macOS Intel 全部完成真实安装包内运行。
- [ ] 输出统一 JSON 任务结果、脱敏日志、失败重试和进程退出状态。

### R3 — 闲鱼监控 Sidecar
- [ ] 固定 `ai-goofish-monitor` commit，审查 MIT 许可证及全部依赖。
- [ ] 调查 FastAPI 路由，选择只读 API，不把它的独立 Web UI 作为主 UI。
- [ ] Windows 发行包复用其上游发布物或从源码可复现构建；Mac ARM64/Intel 分别构建和验收。
- [ ] 用户在本机扫码/导入登录态；不自动处理验证码，不做静默私聊/下单。
- [ ] 完成关键词任务创建、运行、结果查询、停止、日志、数据目录迁移与卸载保留。

### R4 — 京东/淘宝只读研究与淘宝评价
- [ ] 固定 `JD-Taobao-MCP` commit；核实 MCP 工具清单、参数、返回 schema 和浏览器登录隔离。
- [ ] 在可见浏览器中跑通 JD 商品搜索/详情和淘宝详情读取；仅人工参与、只读。
- [ ] 淘宝 TOP 现有代码录入真实 AppKey/AppSecret/source 后完成线上请求；凭证只能在本机输入，不提交到 Git/Issue。
- [ ] 明确接口限额、空结果、授权失败、账号限制和字段缺失的用户提示。

### R5 — 下载引擎
- [ ] 优先 POC：`jiji262/douyin-downloader`，固定 commit `d3a7562b0eb464d32f6edc2f94055ae08bc74dae`（MIT，Windows/macOS/Linux，Python 3.10+，CLI + 可选 REST）。
- [ ] 验证其 CLI、可选 REST 服务、SQLite 去重、增量/重试和三平台运行；完整审查依赖 SBOM。
- [ ] Cookie/config 默认文件化；集成时迁移到应用私有数据目录并限制 ACL/权限，不写日志、不外发。
- [ ] F2 在获得上游书面澄清前不分发。
- [ ] 先完成有权保存的测试素材下载 POC、文件校验、取消、断点恢复和归档，再扩展。
- [ ] 不实现绕过 DRM、付费墙、登录权限或平台访问控制的能力。

### R6 — 拼多多与官方平台接入
- [ ] PDD 官方 API POC：比较 `niltor/open-pdd-net-sdk`（Apache-2.0/.NET 8）和 `whalesky-labs/pdd-sdk-php`（MIT/PHP 8.1），固定 commit、核对 API 目录、构建 self-contained sidecar 并跑获批接口。
- [ ] PDD 的商品搜索/详情能力必须按实际应用类型和权限验证；SDK 覆盖接口不代表账号已获权。
- [ ] 京东、拼多多、小红书、抖音、闲鱼逐项核实应用主体、权限、回调、服务端部署要求。
- [ ] 任何需服务端/聚石塔的能力单独设计受控服务，不把凭证放在客户端。
- [ ] 先有官方权限再实现，不用逆向协议或浏览器自动化冒充官方 API。

### R7 — 统一产品和发行
- [ ] 把真实适配器能力映射到现有 UI：货源、发布、下载、任务、素材、账号。
- [ ] 三平台干净环境安装、登录、真实任务、重启恢复、升级、卸载和数据保留验收。
- [ ] 完成代码签名、公证、SBOM、许可证清单、哈希和正式 GitHub Release。

## 6. 单个适配器的“完成”定义

以下项目必须全部通过，才能把该适配器标记为“已完成”：
1. 固定上游 commit/release 和全部许可证。
2. Windows x64、macOS ARM64、macOS Intel 可由最终安装包启动。
3. 用户无需预装 Python/Node/Go/Java。
4. 首次登录、会话过期、用户主动退出登录和凭证删除闭环。
5. 至少一个真实、获授权的业务任务成功，并在平台侧/上游结果侧核实。
6. 任务进度、成功/失败、错误原因、取消、超时和重试行为真实。
7. 崩溃/断网/磁盘满/重复提交不会造成假成功或重复发布。
8. 数据路径、日志脱敏、账号隔离和卸载保留行为通过测试。
9. 上游 NOTICE、许可证、依赖 SBOM 和 SHA-256 可追溯。
10. 所有不支持/未获批能力在 UI 明确禁用，不显示虚构的“已发布/已采集”。

## 7. 本轮明确不做

- 不重写 social-auto-upload、ai-goofish-monitor、F2 或其他上游业务核心。
- 不继续增加与首个真实 POC 无关的自研淘宝功能。
- 不为了追求测试数量扩展复杂双实例场景；仅保留发行所必需的单实例/进程恢复/数据完整性门禁。
- 不在上游许可证、平台权限和真实业务 POC 未过关时承诺全部六个平台同等可用。


## 8. 二次源码检查发现的集成安全注意事项

### social-auto-upload
已检查 `sau_commands/arguments.py`、`sau_commands/douyin.py`、`sau_commands/xiaohongshu.py`：
- 账号会话默认落在上游项目目录 `cookies/<platform>_<account>.json`，不是系统 Keychain/Credential Manager。
- 抖音/小红书上传命令成功返回后，CLI 打印的是“upload submitted”；不能仅凭进程退出码 0 或该文本就宣称平台最终发布成功。
- 登录流程返回账号文件路径；宿主日志必须过滤路径与会话相关信息，账号文件应迁移到应用私有数据目录并限制文件 ACL/权限。
- POC 必须验证平台侧作品/草稿状态；遇到 `submission_unknown`、待审核或状态不明时，标记为“待核验”，禁止自动重发。

### ai-goofish-monitor
已检查 `src/infrastructure/config/settings.py`、`src/api/routes/accounts.py`、`src/api/routes/login_state.py`：
- 默认 Web 凭证为 `admin/admin123`，不可原样用于发行。
- 账号路由把账号 JSON 写入 `state/<name>.json`，并提供读取账号内容的 API；登录状态路由把内容写入 `xianyu_state.json`。
- 这些文件包含登录态/Cookie，属于高敏感凭证。不能把 API 无保护地开放到局域网；sidecar 必须只绑定 loopback、启动时生成随机高熵凭证/令牌、限制端口访问，且将数据目录设为用户私有。
- 首选做法是评估上游是否支持自定义状态目录及禁用账号内容回读；如需改上游代码，必须将补丁单独维护并清晰标注，不得悄悄声称是“纯封装”。
- 上游依赖 AI API Key；没有配置时应禁用 AI 研判或明确提示，不能静默使用默认值。


### Pinned source revisions and first CI smoke result
- `dreammis/social-auto-upload`: `ea113097bd14956975129f0008ecccd221d02218` (main at 2026-11-27).
- `jiji262/douyin-downloader`: `d3a7562b0eb464d32f6edc2f94055ae08bc74dae` (main at 2026-12-02).
- `niltor/open-pdd-net-sdk`: `7d03bf1b19e8e0f5a4c69fccd7863236647c740f` (dev branch; Apache-2.0; verify current branch build/API coverage before packaging).
- `whalesky-labs/pdd-sdk-php`: `48acb91849e29f1f65cf5786abd94dec376ad63e` (main; MIT; PHP 8.1+).
- `Usagi-org/ai-goofish-monitor`: `b1e30162da05870cf4d89a7598703b2f0b11f9b0` (master at 2026-12-05).
- `HaonanYu123/JD-Taobao-MCP`: `63a4e143ad54d1d7ea9d7fa85615283beaaf3f1d` (main at 2026-08-26).
- `Youhai020616/xiaohongshu`: `93299f0c8bf6532f266d8bde83fd2e2f4ab8ecb7` (main at 2026-09-12).
- `Johnserf-Seed/f2`: `f6be8c0ffba9a127075bbeafe4838716650b6325` (development branch snapshot).

The first `upstream-adapter-smoke` run exposed a real upstream packaging issue on macOS ARM64: at pinned `social-auto-upload` commit, `pyproject.toml` declares `tinycss2>=1.4,<2`, while the checked-in `uv.lock` does not include it. Therefore `uv sync --locked` fails before the CLI can be tested. The workflow was changed to follow the upstream's own documented `uv venv` + `uv pip install -e .` installation path for compatibility smoke only. This is **not** yet a reproducible production lock; a separate resolved, reviewed, cross-platform lockfile is still required before bundling.


### Adapter POC smoke test findings (2026-12-07)
- The first social-auto-upload dependency smoke exposed an upstream `uv.lock` that is stale relative to `pyproject.toml` (`tinycss2>=1.4,<2` is newly declared but absent from the lock). The compatibility smoke now follows the upstream documented editable-install path; a production-grade lock still must be generated, reviewed and committed separately.
- The next CLI smoke installed dependencies successfully on all three architectures, then exposed a required local `conf.py` file: the upstream CLI imports `conf.BASE_DIR`, while the repository only ships `conf.example.py`. The smoke workflow now copies the example to a non-secret local `conf.py` before invoking CLI help. This is a configuration prerequisite, not a change to upstream business logic.
- No login, upload or actual platform publication has been tested yet. The smoke workflow is only a dependency/CLI entrypoint check.
- `jiji262/douyin-downloader` smoke job was added for Windows x64, macOS ARM64 and macOS Intel, including upstream tests, CLI help and offline `agent doctor`; results are pending at the time of this update.


### Windows/macOS upstream test results and remaining blockers (2026-12-07)
- `social-auto-upload` CLI smoke passed on Windows x64, macOS ARM64 and macOS Intel at pinned commit `ea113097bd14956975129f0008ecccd221d02218`. The smoke verified package install and CLI help only; no login or publish was run.
- `jiji262/douyin-downloader` full upstream suite passed on macOS ARM64 and macOS Intel: **1328 passed, 1 skipped** on each architecture. CLI help and `agent doctor` also ran.
- On Windows x64, the same pinned downloader suite produced **1293 passed, 14 failed, 22 skipped**. The failures include POSIX-vs-Windows shell quoting expectations, POSIX permission-bit assumptions, Windows path/filename length behavior, and path encoding in live-segment tests. This is a real cross-platform quality blocker; Windows is **not accepted** yet. Do not silently skip these tests or call the adapter cross-platform complete.
- Initial `agent doctor` on macOS showed FFmpeg available but Playwright missing, so login capability was not ready. The smoke workflow has now been expanded to install the browser extra and Chromium, then assert `doctor` reports Playwright and login capability ready. This expanded run is pending.
- A Windows-only JD candidate `qs3c/E-commerce-cli` (MIT) was also inspected. It supports JD product research and JSON/Excel batch output, but `package.json` explicitly declares `os: ["win32"]`; it is not a cross-platform candidate as-is.
- `CherryPainter/jd-product-crawler` declares MIT in LICENSE, but its README says it is for personal/graduation research and must not be used commercially. Exclude until the author clarifies the conflicting usage terms in writing.


### 闲鱼监控候选的安全阻断项
进一步检查 `ai-goofish-monitor` 的 `src/app.py`、`settings.py`、`accounts.py`、`login_state.py` 和各 API router 后发现：
- 通过 `python -m src.app` 启动时，Uvicorn 固定绑定 `0.0.0.0`；sidecar 不能使用该入口，必须通过 Uvicorn CLI 显式绑定 `127.0.0.1` 和随机端口。
- `WEB_USERNAME/WEB_PASSWORD` 默认是 `admin/admin123`，而 `/auth/status` 只是一个登录校验端点；当前 `/api/tasks`、`/api/results`、`/api/accounts`、`/api/settings` 等路由没有统一认证依赖。不能把 Web UI 的前端登录误认为 API 已鉴权。
- `/api/accounts/{name}` 可回读账号 Cookie JSON；账号 Cookie 以明文 JSON 写入 `state/`，登录状态另写入 `xianyu_state.json`。
- 如果继续 POC，必须在外层 ASGI middleware 或受控代理中对所有 API 强制随机 Bearer Token；禁用/限制账号 Cookie 回读；只绑定 loopback；随机端口；用户私有目录/ACL；凭证不得进日志。还需要明确是否能在不修改上游业务核心的情况下完成。
- 因为上述问题，`ai-goofish-monitor` 当前状态从“可直接封装候选”降为 **安全阻断的隔离 POC**。在安全补丁和完整测试通过前，不进入正式安装包。


### 闲鱼上架/运营项目的补充检索结论
- [cnstephen/XianYuPilo](https://github.com/cnstephen/XianYuPilo)：Apache-2.0，功能覆盖商品上/下架、订单、消息、自动发货、卡密、AI 回复；但架构是 Python FastAPI + Vue + Node/Playwright crawler + MySQL 8 + Redis 7 + Nginx + Docker Compose。README 的“3 分钟快速开始”要求 Docker/Compose，体积、运行依赖和本地数据栈远超轻量 sidecar。**保留为高功能参考/重型候选**，暂不作为首期轻量封装。
- [donggeai/xianyu-skills](https://github.com/donggeai/xianyu-skills)：有 Python CLI + Chrome 扩展，支持商品搜索、发布、消息和运营分析，命令输出 JSON；但仓库未提供 LICENSE 文件（pyproject 仅声明 MIT metadata），且要求用户安装 Chrome、加载解压扩展。**许可证和依赖来源未清晰前不分发**。
- [DoLovya/pyxianyu](https://github.com/DoLovya/pyxianyu)：虽有 MIT LICENSE，但 README 明确声明仅供学习/研究和个人自动化实践、不用于商业用途，且通过逆向闲鱼 Web API。**商业集成阻断**。
- [DoLovya/xianyu-mcp-server](https://github.com/DoLovya/xianyu-mcp-server)：GPL-3.0-only，README 继承“仅供学习/研究”声明，底层依赖 pyxianyu。**闭源商业包不纳入**。
- [bixipeng/Xianyu-Auto](https://github.com/bixipeng/Xianyu-Auto)：无 LICENSE 文件，README 声明仅供学习研究、勿用于商业；**排除**。
- [t3rhetto/goofish-catcher](https://github.com/t3rhetto/goofish-catcher)：截至 2026-10-15 的 v1.4.0，README 声明 Linux AMD64 + Docker 部署；仓库未提供 LICENSE。**排除首期 Windows/macOS 商业包**。
- [tnoobt/fishclaw_mcp](https://github.com/tnoobt/fishclaw_mcp)：README 明确仅供学习交流，不用于商业；**排除**。

结论：当前未找到一个同时满足“可商业分发、无需 Docker/浏览器开发环境、Windows x64 + macOS 双架构、成熟稳定、覆盖闲鱼商品发布/消息/交易”的轻量上游项目。XianYuPilo 是 Apache-2.0 的重型备选，但需另做 Docker/本地化可行性评估；其余候选多数因许可证、非商业声明或缺失许可证被排除。不能为了凑平台数把这些项目塞进安装包。


### Windows browser/CLI smoke follow-up
- The expanded downloader smoke successfully installed Playwright Chromium on Windows x64, but `douyin-dl --help` then failed before `agent doctor` because Python stdout used the Windows runner's CP1252 console encoding and the help text contains Chinese characters (`UnicodeEncodeError`).
- The workflow now sets `PYTHONUTF8=1` and `PYTHONIOENCODING=utf-8` for the Windows downloader job. This is a host-side environment correction; it does not modify upstream code.
- The next run must prove CLI help, doctor login readiness, and the remaining upstream test suite under UTF-8. Windows remains unaccepted until then.


- The first UTF-8 retry reached the downloader's structured `agent doctor` output successfully; our CI assertion then failed because the script looked for `deps` at the JSON root instead of under `payload.data`. This was a smoke-script bug, not an upstream failure. The parser now validates the `ok` envelope and reads `payload.data.deps/capabilities`. A new run is pending.

## 2026-12-08 — latest verification and adapter blockers

### Verified on commit `9bee91201398cebb84a4842af96055e8778604fa`

- `jiji262/douyin-downloader` upstream suite: Windows x64 **1305 passed, 24 skipped, 0 failed**; macOS Intel **1328 passed, 1 skipped, 0 failed**; macOS ARM64 **1328 passed, 1 skipped, 0 failed**.
- `social-auto-upload` CLI installation/help smoke and Patchright Chromium install/headless launch passed on Windows x64, macOS Intel and macOS ARM64.
- Real two-process Tauri IPC tests passed on Windows x64, macOS Intel and macOS ARM64.
- The macOS Intel desktop installer build, mount/install, launch, architecture, SQLite initialization, replacement, uninstall and user-data-retention smoke all passed. The job was marked failed only because GitHub artifact upload timed out after five attempts; this is an artifact-service failure, not a test failure. The artifact must still be retained by a successful retry before treating the installer evidence as complete.
- The separate pinned LGPL FFmpeg candidate passed SHA-256, binary execution and AAC-to-M4A smoke checks on all three platforms. It remains **not approved for distribution** because the current closed-source policy excludes LGPL.

### Security correction

- The generated per-account `conf.py` overlay now sets `DEBUG_MODE = False` and has a regression assertion. The upstream example defaults to debug mode; production sessions must not inherit that default.
- UI wording no longer describes the third-party browser automation as an official Douyin Open Platform integration. It is explicitly labelled an upstream browser-publishing adapter under validation.

### Xiaohongshu is not yet a runnable adapter

At the pinned `social-auto-upload` revision:

- `uploader/xhs_uploader/main.py` posts signing requests to `XHS_SERVER + /sign`.
- `conf.example.py` defaults this endpoint to `http://127.0.0.1:11901`.
- The pinned CLI package does not start or ship a matching signing service. The repository's `sau_backend.py` is a separate legacy Flask web backend bound to `0.0.0.0:5409`; it does not provide the required `/sign` route.
- A `sign_local` browser-based helper exists in the upstream module, but it has not been accepted as a substitute: its session handling, lifecycle, rate, stability and platform-policy implications still require tests.
- The Tauri session-preparation command now fails closed for `xiaohongshu` and the generated config sets `XHS_SERVER = \"\"`; it will not send account cookies to an unrelated process listening on the old fixed localhost port.

Therefore, **do not advertise Xiaohongshu publishing as available**. The first real adapter POC should be Douyin login/check only; Xiaohongshu remains blocked until a supported, isolated signer is implemented and tested. Do not start the legacy web backend on `0.0.0.0` as a workaround.

### License audit scope correction

- The product SBOM workflow now audits the desktop host and the currently integrated social-auto-upload adapter only.
- The unintegrated R5 downloader candidate is excluded from the product payload inventory and has a separate manual-only `r5-downloader-license-gate.yml`. This is a scope correction, not a waiver: its `gmssl==3.2.2` license evidence remains unresolved and its `imageio-ffmpeg` binaries are GPL on the tested target platforms.
- The product audit must pass independently. R5 remains blocked until its own manual candidate gate passes and the final runtime payload is re-audited.

### Still not implemented / not accepted

- No managed Python runtime or Patchright Chromium package inside the Tauri installer.
- No Tauri Sidecar process supervisor with bounded output, timeout, cancellation, process-tree cleanup and crash recovery.
- No end-to-end account login or account check from the desktop UI.
- No user-confirmed upload, platform-side publication verification or duplicate/failed publish recovery.
- No Xiaohongshu signer service.
- No self-contained, signed and notarized final Windows/macOS release package.

PR #36 remains Draft. Keep the adapter POC separate from the G7.2 merge chain and do not mark this work as product-complete based on CLI smoke alone.
