# 抖音官方发布 POC

## 1. 目标

使用抖音开放平台官方 OAuth 与内容发布 API，实现用户主动确认后的视频发布。不得通过网页自动化、模拟客户端或 F2 下载能力替代官方发布接口。

## 2. 官方文档基线

- 内容发布接入方案：https://open.douyin.com/platform/resource/docs/ability/content-management/douyin-publish-solution/
- 上传视频（v1 接口）：https://partner.open-douyin.com/docs/resource/zh-CN/dop/develop/openapi/video-management/douyin/create-video/upload-video
- 创建视频（v1 接口）：https://developer.open-douyin.com/docs/resource/zh-CN/dop/develop/openapi/video-management/douyin/create-video/video-create

当前候选流程使用官方文档中的：

1. OAuth 授权并获取用户 access_token / open_id。
2. upload_video 上传本地视频，取得加密 video_id。
3. create_video 创建发布任务。
4. 保存平台响应、item_id/video_id、logid 和最终可见状态（如接口可查询）。

官方文档中不同版本接口的 Scope 命名存在差异：v1 路径文档列出 video.create.bind，另一套路径列出 video.create。实现时必须以开发者控制台为该应用实际开通的接口版本与权限为准，不混用不同版本的 URL、参数和 Scope。

## 3. 权限与用户确认

- 应用必须申请对应视频发布能力。
- 用户必须完成 OAuth 授权。
- 发布操作必须在产品界面中让用户明确感知；不能后台静默代用户创建视频。
- 每次发布前展示目标账号、素材预览、文案、话题、封面和可见范围。
- 用户点击“确认发布”后才发起请求。
- POC 首次测试优先使用仅自己可见的可见范围；公开发布必须单独二次确认。

## 4. 文件与请求约束

- 视频先完成本地格式、大小、时长和可读性检查。
- 小文件先走普通上传；大文件按所选官方接口版本的分片规则实现。
- 官方不同文档版本对分片阈值存在差异，不能把不同版本的限制混在一起；开发前固定所用接口版本并按该版本执行。
- 不在日志中输出 access_token。
- 上传超时后先核查上传结果，不盲目重复创建发布任务。

## 5. 状态机

```text
DRAFT
  → USER_CONFIRMED
  → UPLOADING
  → UPLOADED
  → PUBLISHING
  → SUBMITTED
  → REVIEWING / VISIBLE / REJECTED / FAILED / UNKNOWN
```

UNKNOWN 表示客户端未能确认平台结果。必须先执行状态核查或提示用户到抖音确认，不能自动重发。

## 6. 验收标准

- OAuth 账号授权与撤销流程通过。
- access_token 安全存储、刷新和过期处理通过。
- 小体积测试视频成功上传并取得 video_id。
- 用户明确确认后成功创建发布任务。
- 能记录 open_id、脱敏 logid、item_id/video_id 和平台错误码。
- 用户拒绝确认时不产生上传/发布请求。
- 网络超时、Token 过期、权限不足、素材格式不合规等错误可解释。
- Windows 与 macOS 分别完成真实账号授权和发布测试。
