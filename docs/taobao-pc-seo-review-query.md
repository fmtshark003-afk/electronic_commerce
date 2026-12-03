# 淘宝商品评价 POC：官方 TOP API

## 目标接口

- API：`taobao.pc.seo.review.query`
- HTTPS 网关：`https://gw.api.taobao.com/router/rest`
- 官方目录标记：免费 API、不需要用户授权
- 必须参数：公共参数 `app_key`、`timestamp`、`v`、`sign_method`、`sign`，以及业务参数 `req.item_id`、`req.source`
- `source` 由接口管理员分配，不能自行猜测或伪造
- 响应模型包含主评内容、追评内容、评价图片、视频及封面信息

官方接口文档：https://developer.alibaba.com/docs/api.htm?apiId=70274

## 签名

接口文档明确列出 `hmac` 与 `md5`。本 POC 使用 `hmac`（HMAC-MD5）以符合该接口页面列出的算法。

TOP 通用签名规则：https://developer.alibaba.com/docs/doc.htm?articleId=101617&docType=1&source=search&treeId=153

1. 参数名称按 ASCII 顺序排序。
2. 排除 `sign` 参数及二进制参数。
3. 拼接参数名和值，不加分隔符。
4. 对 UTF-8 字节执行 HMAC-MD5，输出大写十六进制。
5. 请求仅通过 HTTPS 发出。

MD5/HMAC-MD5 仅作为 TOP 旧协议互操作，不用于本项目其他安全用途。

## 当前实现边界

Rust 已实现离线参数生成、HMAC-MD5 签名、表单编码和本机凭证读取；下一步接入受限超时的 HTTPS 请求与响应解析。没有真实 AppKey/AppSecret/source 可用于验证平台侧权限、配额和响应。

拿到真实 source 与凭证后，才进入真实 POC。不得把离线签名通过等同于淘宝服务器验签通过。
