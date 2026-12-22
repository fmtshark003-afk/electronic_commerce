# 电商工作台

面向 Windows 与 macOS 的本地优先桌面工作台，用于整合经授权的电商选品、素材获取、媒体归档与平台发布能力。

> 当前状态：P0 桌面基础、P1.1 淘宝评价/媒体归档候选及 G3/G4/G5 自动化验收已进入跨平台 QA 阶段。PR #17 的 CI run #266 在候选提交 `a626422ed9ffca383327e4fe6210cb7f24d39eef` 上通过 Windows x64、macOS ARM64、macOS Intel 三个平台的构建与安装验收。该版本仍是未签名 QA 候选，不是正式发行版；真实设备与真实平台 POC 尚未完成。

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

## 已实现的候选能力

### P0 桌面基础

- Tauri 2 + Vue 3 + TypeScript 桌面工程骨架及 Rust Core IPC。
- 每日轮转 JSONL 结构化日志；敏感字段脱敏。
- 启动时创建本地数据目录和 SQLite 数据库，当前 schema version 为 7。
- 设置页支持原生文件夹选择器、持久化素材目录和恢复默认目录；不可用目录会安全回退并提示。
- Windows Credential Manager / macOS Keychain 凭证存储；前端只可查询存在状态，不能读取密钥；设置页支持用户确认后删除本机保存的淘宝凭证。
- 淘宝/天猫本地评价记录支持按商品二次确认清除；已归档文件保留在素材库，来源链接与商品关联会被移除。
- 工作目录相对路径校验、符号链接防护、临时文件写入、原子 no-clobber 提交和过期临时文件恢复。
- OS 文件锁协调同一应用数据目录下的多进程数据库初始化、淘宝评价查询/清除、媒体归档和素材目录变更；锁文件保留在私有 database 目录，进程退出后由操作系统释放。
- 评价去重指纹仅基于脱敏后的评价结构生成；schema v7 会回填旧指纹，并保留历史重复记录及其媒体关联。
- G6.5 指纹隐私迁移说明：`docs/G6.5-review-fingerprint-privacy.md`。

### P1 / P1.1 淘宝评价候选

- 淘宝/天猫商品链接及商品 ID 本地识别。
- TOP 请求参数构造、HMAC-MD5 签名、表单编码和离线测试。
- AppKey、AppSecret、管理员分配的 source 本机安全配置。
- 官方 JSON 包装响应解析、评价/追评/媒体元数据映射及本地历史记录。
- 下载前权利确认；媒体下载域名白名单、DNS 公网地址校验、禁止重定向、超时和大小限制。
- MIME 与文件头校验、SHA-256、原子归档、文件完整性检查和失败重试。

**边界：** 以上代码与 Mock/单元测试不等于真实淘宝联调。尚未使用真实 AppKey、AppSecret、source 验证平台侧权限、配额和线上响应；媒体下载也尚未取得真实数据链路证据。

## 跨平台自动化验收

PR #17 / CI run #266（候选 SHA `a626422ed9ffca383327e4fe6210cb7f24d39eef`）：

| 平台 | 自动化验收 |
|---|---|
| Windows x64 | MSI / NSIS 安装、启动、SQLite 初始化、卸载及用户数据保留通过 |
| macOS ARM64 | DMG 安装、启动、架构校验、应用替换、卸载及用户数据保留通过 |
| macOS Intel x64 | DMG 安装、启动、架构校验、应用替换、卸载及用户数据保留通过 |

CI 产物仅供内部 QA。真实 Windows 10/11、Apple Silicon 与 Intel Mac 设备验收仍未完成。

## 本地构建

```bash
npm ci
npm run icon
npm run build
cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check
cargo clippy --all-targets --locked --manifest-path src-tauri/Cargo.toml -- -D warnings
cargo check --locked --manifest-path src-tauri/Cargo.toml
cargo test --locked --manifest-path src-tauri/Cargo.toml
cargo build --locked --manifest-path src-tauri/Cargo.toml --release
npm run tauri bundle -- --ci --no-sign
```

当前 QA 包不含 Windows 代码签名或 Apple Developer ID 签名/公证，不能视为可直接公开发行的正式安装包。

## 明确不做

- TikTok/抖音内容搬运式批量发布。
- 无授权、无权利基础的淘宝评价媒体批量下载或商业复用。
- 完整闲鱼自动化（自动登录、自动私聊、自动拍卖/下单等）。
- 绕过登录、权限、验证码、风控或平台访问控制。

## 研发顺序

**P0 桌面基础与自动化安装验收 → P1 淘宝真实 POC → P2 F2 双平台封装 → P3 抖音官方发布 POC → P4 统一插件宿主。**

每个阶段都必须提交可复现的测试证据。文档、Mock 数据、截图或接口设计不等于真实平台联调通过。

## 外部准入条件与当前阻塞

- **淘宝 TOP：** 需要 AppKey、AppSecret 及接口管理员分配的 source。密钥只通过本机安全配置录入，禁止通过聊天、Issue 或 Git 提供。真实接口和媒体链路尚未验收。
- **F2：** 上游 README 对商业使用另有说明，需取得书面澄清；LEGAL HOLD 未解除前不随商业客户端分发。
- **抖音：** 需要开发者应用、发布能力权限及用户 OAuth 授权；P3 尚未实施。
- **真实设备：** Windows 10/11、Apple Silicon 和 Intel Mac 的本机验收尚未完成。
- **正式发行：** 代码签名、公证、SBOM、第三方许可证清单和最终发行包尚未完成。

## 文档

项目范围、架构、淘宝 POC、F2 审计、抖音发布和路线图文档在项目文档基线 PR #1 中维护；该文档 PR 仍需纳入最终集成栈。

## 研发纪律

- 不把未验证的功能写成“已完成”。
- 不在仓库、Issue、日志、截图或聊天中提交 AppSecret、Cookie、Access Token、个人数据。
- 第三方开源代码必须记录上游 URL、固定 Commit、许可证、改动清单和 SBOM。
- 未通过安全、许可证、跨平台构建和回归测试的模块不得进入正式安装包。
- 所有堆叠 PR 在真实设备、真实平台 POC 和安全/许可证 Gate 完成前保持 Draft，不提前合并或发布。
