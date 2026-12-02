# 总体技术架构

## 1. 架构决策

采用 **Tauri 2 + Vue 3 + TypeScript + Rust Core + 可选 Sidecar**。

- Vue 3：桌面 UI、任务交互、素材浏览和授权确认。
- Tauri 2：桌面窗口、系统能力边界、安装包与更新入口。
- Rust Core：本地业务编排、凭证访问、文件系统、SQLite、任务队列、插件进程生命周期和安全策略。
- Sidecar：仅在确有必要时封装既有 Python/Node 开源工具；不把 Sidecar 暴露成任意命令执行入口。
- SQLite：本地任务、素材元数据、配置索引和迁移版本。
- 本地文件系统：保存用户选定目录中的原始素材和派生文件。

不建设远程网页后台，不把本地核心业务依赖在自建云服务上。

## 2. 逻辑分层

```text
Vue 3 UI
  ├─ 工作台 / 选品 / 评价查询 / 媒体任务 / 素材库 / 发布记录 / 设置
  └─ 只调用白名单 Tauri Commands
          │
Tauri 2 Shell
          │
Rust Application Core
  ├─ Domain Services
  │   ├─ ProductSourceService
  │   ├─ TaobaoReviewService
  │   ├─ MediaJobService
  │   ├─ AssetLibraryService
  │   └─ PublishingService
  ├─ CredentialStore (OS Keychain / Credential Manager)
  ├─ LocalRepository (SQLite)
  ├─ FileStore (user-selected workspace)
  ├─ NetworkPolicy (HTTPS / host allowlist / timeout / size limits)
  └─ Plugin Supervisor (later phase)
          │
Adapters
  ├─ Taobao TOP adapter (native Rust implementation or verified SDK)
  ├─ Douyin Open Platform adapter (official OAuth/API)
  └─ Optional F2 Sidecar (only after license + security + OS gates)
```

## 3. 安全边界

- UI 不接触 AppSecret、Cookie 或长期 Access Token 明文。
- 凭证由 Rust Core 通过 Windows Credential Manager / macOS Keychain 读取。
- 不允许任意 URL 下载；媒体 URL 需 HTTPS、域名/重定向校验、大小限制和超时。
- Sidecar 只接收完成当前任务所需的最少参数；默认不继承完整环境变量。
- Sidecar 使用独立工作目录、独立日志和受限文件访问范围。
- 插件崩溃不能导致主进程崩溃；插件超时可以终止并保留任务状态。
- 日志默认脱敏，不记录 Authorization、Cookie、AppSecret、Access Token、用户私密内容。

## 4. 本地数据组织

建议默认目录（用户可在设置中修改）：

```text
<AppData>/
  database/workbench.sqlite
  logs/
  plugins/
  cache/
  workspace/
    assets/
    exports/
    temp/
```

数据库只保存元数据与任务状态；大文件放文件系统。写入采用临时文件 + 完整性校验 + 原子重命名，避免下载中断留下“成功文件”。

建议的核心表：

- `schema_migrations`
- `platform_accounts`（只保存非敏感账号标识和凭证引用）
- `source_items`
- `media_assets`
- `media_jobs`
- `publish_jobs`
- `plugin_registry`
- `audit_events`

Cookie、AppSecret 和 Access Token 不进入 SQLite 普通字段；只存操作系统密钥库引用。

## 5. Sidecar / 插件协议（统一宿主阶段实施）

建议使用 stdin/stdout 上的 JSON-RPC 2.0 消息协议，stderr 专用于诊断日志。每个请求包含 request_id、method、params；每个响应必须对应 request_id。协议需支持：

- handshake：插件 ID、版本、运行时、支持平台、能力列表。
- health.check：健康状态和版本。
- task.execute / task.cancel：执行与取消任务。
- progress：进度事件。
- error：稳定错误码、可读消息、是否可重试。
- shutdown：优雅关闭。

插件 Manifest 至少包括：plugin_id、version、entrypoint、runtime、supported_os、supported_arch、capabilities、permissions、license、upstream_url、upstream_commit、sha256、healthcheck。

**插件不能自行声明并获得权限。** 主程序维护权限白名单，并在用户界面显示高风险能力。

## 6. 构建与发布

目标构建矩阵：

| 平台 | 架构 | 产物 |
|---|---|---|
| Windows | x64 | 安装包 |
| macOS | arm64 | 安装包 |
| macOS | x64 | 安装包 |

Sidecar 必须与目标 OS/架构分别构建，不能把开发机 Python 环境当作运行时依赖。发布前记录依赖锁定文件、SBOM、第三方许可证、签名/公证状态和 SHA-256。

## 7. 当前状态

本文件是架构基线，不代表上述模块已实现。第一阶段只实现淘宝 POC 必需的最小客户端基础能力；统一插件宿主按既定顺序放在后续阶段。
