# G3 安装与首次启动验收

基线提交：3d16d570b19db9a18845f0744963de9936c0daa3  
阶段分支：work/p1.1-r5-g3-installer-smoke

目的：将 R5 的三平台构建检查推进到安装器安装、桌面程序启动、本地数据初始化、卸载和用户数据保留验证。

## 自动化验收（GitHub-hosted runners）

### Windows x64
- [ ] MSI 静默安装成功并生成卸载注册信息。
- [ ] MSI 安装的程序可启动并持续运行。
- [ ] 首次启动创建 SQLite 数据库、默认工作目录和启动日志。
- [ ] MSI 卸载移除程序，但保留本地数据库和工作目录。
- [ ] NSIS 静默安装到隔离目录并可启动。
- [ ] NSIS 卸载移除程序，但保留本地数据库和工作目录。

### macOS ARM64 / Intel x86_64
- [ ] DMG 可挂载，且包含唯一 .app。
- [ ] CFBundleIdentifier 与预期一致。
- [ ] App 主可执行文件架构与 runner 架构一致。
- [ ] 将 App 安装到 /Applications 后可启动并持续运行。
- [ ] 首次启动创建 SQLite 数据库、默认工作目录和启动日志。
- [ ] 替换 App bundle 后保留数据库与工作目录。
- [ ] 删除 App bundle 后保留用户数据。

自动化 smoke test 只证明 GitHub 托管的目标操作系统虚拟机上的安装和启动路径，不等于用户真实电脑的硬件、系统版本、权限策略、杀毒软件或 Keychain / Credential Manager 实测。

## 用户真实设备验收（仍需单独完成）

| 编号 | 设备 | 安装包 | 验收重点 |
|---|---|---|---|
| G3-HW-01 | Windows 10/11 x64 | MSI、NSIS | 安装、首次启动、工作目录、凭证库、升级、卸载、数据保留 |
| G3-HW-02 | Apple Silicon Mac | ARM64 DMG | Gatekeeper 提示、首次启动、Keychain、工作目录、替换安装、数据保留 |
| G3-HW-03 | Intel Mac | x86_64 DMG | Gatekeeper 提示、首次启动、Keychain、工作目录、替换安装、数据保留 |

### 每台真实设备的执行记录
- 设备型号与 CPU 架构：
- 操作系统名称与完整版本：
- 安装包文件名：
- 安装包 SHA-256：
- 安装方式及结果：
- 首次启动及退出结果：
- SQLite 数据库是否创建：
- 默认工作目录是否创建：
- 自定义工作目录是否可保存并在重启后恢复：
- Credential Manager / Keychain 凭证写入、存在状态检查、删除是否成功：
- 替换安装后数据是否保留：
- 卸载后用户数据是否保留：
- 错误日志、截图或录屏：
- 最终结论：PASS / FAIL / BLOCKED

## 安全与发行边界
- 当前安装包未签名/未公证；本阶段仅用于受控 QA，不得公开分发。
- 不要把 AppSecret、Cookie、Token 或其他真实凭证发到聊天、Issue、PR 或日志。
- G3 自动化或实机通过都不代表淘宝 API / CDN 真实 POC 通过。
- 真实淘宝 POC 需要由用户在本机设置页录入 AppKey、AppSecret 和接口管理员分配的 source；聊天中不收集密钥。
- G3 未完成前，PR 继续 Draft，不合并、不发布。
