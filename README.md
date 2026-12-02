# 电商工作台

面向 Windows 与 macOS 的本地优先桌面工作台，用于整合经授权的电商选品、素材获取、媒体归档与平台发布能力。

> 当前状态：P0 桌面工程骨架与安装包构建持续验收中。当前分支不代表正式发行版本；每项能力以代码、自动化测试和干净环境证据为准。

## 产品与技术边界

- **交付形态：** Windows / macOS 桌面客户端，不建设网页后台。
- **技术路线：** Tauri 2 + Vue 3 + TypeScript + Rust Core。
- **本地数据：** SQLite 保存任务与素材元数据；原始媒体保存在用户工作目录。
- **凭证：** Windows Credential Manager / macOS Keychain；AppSecret、Cookie、Access Token 不写入 SQLite、日志或 Git。
- **合规：** 只接入官方授权能力、用户有权访问的数据及用户有权保存/使用的素材；不绕过平台访问控制、反爬或权限限制。
- **发布：** 所有对外发布操作必须由用户明确确认，不做静默代发。

## 首期工作范围

1. 1688 货源发现与商品信息整理（接口和授权方式核验后接入）。
2. 淘宝商品评价查询及经授权素材整理：`taobao.pc.seo.review.query`。
3. F2 多平台媒体能力评估（许可证、安全审计和双平台实测通过前不进入商业安装包）。
4. 本地素材库、任务记录、文件校验与导出。
5. 抖音官方 OAuth 与发布能力。
6. 小红书、微博及直播素材能力逐项核验后评估。

## 当前已实现的 P0 基础

- Tauri 2 + Vue 3 + TypeScript 桌面工程骨架。
- Rust Core 健康检查 IPC。
- 每日轮转 JSONL 结构化日志；日志字段白名单、敏感字段脱敏及本地文件权限控制。
- 启动时创建本地数据目录和 SQLite 数据库。
- 设置页支持原生文件夹选择器、持久化素材目录和恢复默认目录；不可用目录会安全回退并提示。
- SQLite v2 schema migration 与核心元数据表（含应用设置）。
- Windows Credential Manager / macOS Keychain 凭证存储抽象；前端只可查询存在状态，不能读取密钥。
- 工作目录内相对路径校验、符号链接防护、临时文件写入、原子 no-clobber 提交；不会擅自修改用户选定根目录权限。
- CI 覆盖 Windows x64、macOS ARM64、macOS Intel x64：前端构建、Rust 格式检查、Rust 编译、单元测试、Release 可执行程序构建及安装包打包。

## 本地构建

```bash
npm ci
npm run icon
npm run build
cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check
cargo check --locked --manifest-path src-tauri/Cargo.toml
cargo test --locked --manifest-path src-tauri/Cargo.toml
cargo build --locked --manifest-path src-tauri/Cargo.toml --release
npm run tauri bundle -- --ci --no-sign
```

CI 生成的 Windows/macOS 安装包仅用于内部 QA，当前不含 Windows 代码签名或 Apple Developer ID 签名/公证，不能视为可直接公开发行的正式安装包。

## 明确不做

- TikTok/抖音内容搬运式批量发布。
- 无授权、无权利基础的淘宝评价媒体批量下载或商业复用。
- 完整闲鱼自动化（自动登录、自动私聊、自动拍卖/下单等）。
- 绕过登录、权限、验证码、风控或平台访问控制。

## 研发顺序

**P0 桌面基础与安装包验收 → P1 淘宝真实 POC → P2 F2 双平台封装 → P3 抖音官方发布 POC → P4 统一插件宿主。**

每个阶段都必须提交可复现的测试证据。文档、Mock 数据、截图或接口设计不等于真实平台联调通过。

## 外部准入条件

- **淘宝 TOP：** 需要 AppKey、AppSecret 及接口管理员分配的 source。密钥只通过本机安全配置录入，禁止通过聊天、Issue 或 Git 提供。
- **F2：** 上游 README 对商业使用另有说明，需取得书面澄清；LEGAL HOLD 未解除前不随商业客户端分发。
- **抖音：** 需要开发者应用、发布能力权限及用户 OAuth 授权。

## 文档

项目范围、架构、淘宝 POC、F2 审计、抖音发布和路线图文档在项目文档基线 PR #1 中维护。

## 研发纪律

- 不把未验证的功能写成“已完成”。
- 不在仓库、Issue、日志、截图或聊天中提交 AppSecret、Cookie、Access Token、个人数据。
- 第三方开源代码必须记录上游 URL、固定 Commit、许可证、改动清单和 SBOM。
- 未通过安全、许可证、跨平台构建和回归测试的模块不得进入正式安装包。
