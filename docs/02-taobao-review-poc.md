# 淘宝真实评价媒体 POC

## 1. 目标

打通一条可复现的真实链路：

商品链接/ID → 解析 item_id → TOP 签名请求 → 调用评价查询 → 解析评价/追评/媒体元数据 → 用户确认权利与用途 → 下载允许保存的媒体 → SHA-256 校验 → 本地素材清单。

只拿到接口 JSON 不算完成；必须验证真实媒体下载、文件完整性和失败处理。

## 2. 官方接口依据

接口：taobao.pc.seo.review.query（商品评价查询）

- 官方文档：https://developer.alibaba.com/docs/api.htm?apiId=70274
- 正式环境 HTTPS 入口：https://eco.taobao.com/router/rest
- 官方通用调用与签名说明：https://developer.alibaba.com/docs/doc.htm?articleId=101617&docType=1&treeId=1
- 接口文档标注免费、无需用户 Session 授权。
- 仍然需要 TOP 分配的 AppKey、AppSecret，并对请求参数签名。
- 业务参数 req 必须包含 item_id 和 source；source 需要联系接口管理员分配。

“无需用户 Session”不等于“无需 AppKey/AppSecret”，也不等于无需接口开通或来源分配。

## 3. 请求参数与签名

公共参数至少包括：

- method = taobao.pc.seo.review.query
- app_key
- timestamp（GMT+8，yyyy-MM-dd HH:mm:ss）
- v = 2.0
- sign_method
- sign
- format = json
- req（接口业务对象）

业务对象：

- req.item_id：商品 ID
- req.source：接口管理员分配的来源标识

签名规则（以 TOP 通用官方文档为准）：

1. 对所有请求参数（不含 sign 和 byte[]）按参数名 ASCII 顺序排序。
2. 拼接参数名和值，中间不加分隔符。
3. 按 sign_method 使用 MD5(secret + 拼接串 + secret) 或 HMAC-MD5(拼接串)。
4. 结果转十六进制。
5. 该接口自己的文档声明 sign_method 可选 hmac / md5；虽然 TOP 通用文档还列出 hmac-sha256，本 POC 不擅自假设此接口接受该算法，先按接口级文档实现和验证。

请求对象 req 的序列化必须与 TOP 对象参数协议一致。优先使用经核验的 TOP SDK 或官方协议实现，不通过猜测参数编码方式来判定联调成功。

## 4. 响应字段

需要解析并保存（脱敏后的）：

- item_id
- sku_text
- review_word_content
- review_date
- review_pic_path_list
- append.appended_word_content
- append.interval_day
- append.review_pic_path_list
- append.video_list（url、conver_url、height、width）
- 顶层 video_list（url、conver_url、height、width）
- success、message、code

响应结构可能随接口版本变化；解析器必须容忍可选字段缺失，不能把空数组当成请求失败。

## 5. 商品链接解析

第一版支持明确的淘宝/天猫商品 URL 形式，提取 item_id。解析器应：

- 只解析 URL，不主动打开页面或读取浏览器 Cookie。
- 允许常见商品详情 URL 与纯数字 ID。
- 对不支持的短链/跳转链接返回“请粘贴完整商品链接或商品 ID”，不尝试绕过登录或风控。
- 对解析出的 item_id 做格式校验并在请求前向用户展示。

## 6. 媒体下载安全

接口返回媒体 URL 不自动代表用户拥有商业复用权。每批下载前必须提示来源和用途，用户确认其有权保存/使用。

下载器要求：

- 仅 HTTPS；拒绝 file://、localhost、私网 IP 和非预期协议。
- 校验主机名与每次重定向目标，防止 SSRF。
- 设置连接/读取超时、最大文件大小和并发上限。
- 以流式方式写入临时文件；完成后检查 MIME、文件头、长度并计算 SHA-256。
- 成功后原子移动到素材目录；失败保留错误码，不留下伪成功文件。
- 保存来源商品 ID、评价记录索引、原始媒体 URL（可脱敏）、下载时间、文件哈希和用户确认记录。
- 不去水印、不抹除作者信息、不改变来源元数据。

## 7. POC 验收用例

| ID | 用例 | 通过标准 |
|---|---|---|
| TB-01 | 配置凭证 | AppKey 可用；AppSecret 存 OS 密钥库；source 配置正确；仓库无凭证 |
| TB-02 | 商品 ID 解析 | 至少覆盖淘宝、天猫 URL 和纯 ID；错误输入可解释 |
| TB-03 | 签名单测 | ASCII 排序、空值、中文 UTF-8、特殊字符和算法向量全部通过 |
| TB-04 | 真实接口调用 | 返回真实响应；记录时间、HTTP 状态、TOP 错误码和脱敏 trace |
| TB-05 | 评价解析 | 评价、追评、图片、视频及空字段均正确映射 |
| TB-06 | 图片下载 | 至少下载一张经确认可保存的真实图片；MIME、大小、SHA-256 校验通过 |
| TB-07 | 视频下载 | 若真实响应含可用视频且用户有权保存，下载并验证容器/时长/大小/哈希；无视频时记录为 N/A，不伪造通过 |
| TB-08 | 失败恢复 | 无效 source、错误密钥、超时、限流、403/404、损坏文件均正确分类 |
| TB-09 | 隐私检查 | 日志、数据库和错误提示中无 AppSecret、Cookie、Access Token |
| TB-10 | 双系统 | Windows x64 与 macOS arm64/x64 各自构建并执行可重复测试 |

## 8. 当前阻塞与下一步

需要用户在本机安全配置中录入：

- TOP AppKey
- TOP AppSecret
- 接口管理员分配的 source

不要通过聊天、GitHub Issue 或代码提交这些值。

在凭证与 source 尚未配置前，可以完成解析器、签名单测、Mock 响应解析和下载器单测；不得把 Mock 测试标记为真实接口联调。
