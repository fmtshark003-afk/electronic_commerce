const hosts = new Set(['item.taobao.com', 'detail.tmall.com', 'detail.tmall.hk', 'chaoshi.detail.tmall.com']);
const maxId = 9223372036854775807n;

function validatedId(value) {
  if (!/^[1-9][0-9]{0,18}$/.test(value) || BigInt(value) > maxId) {
    throw new Error('商品 ID 必须是有效的正整数。');
  }
  return value;
}

export function parseTaobaoItem(input) {
  if (typeof input !== 'string') throw new Error('请输入商品链接或 ID。');
  if (/[\\u0000-\\u001F\\u007F]/.test(input)) throw new Error('链接包含不支持的字符。');
  const value = input.trim();
  if (!value || value.length > 4096) throw new Error('请输入有效的商品链接或 ID。');
  if (/^[0-9]+$/.test(value)) return { itemId: validatedId(value), platform: 'unknown' };
  if (/[\u0000-\u0020\u007f\\]/.test(value)) throw new Error('链接包含不支持的字符。');
  let url;
  try { url = new URL(value); } catch { throw new Error('请粘贴完整商品详情链接或商品 ID。'); }
  if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password || url.port || !hosts.has(url.hostname) || url.pathname !== '/item.htm') {
    throw new Error('仅支持淘宝或天猫完整商品详情链接，不支持短链、跳转或其他页面。');
  }
  const ids = url.searchParams.getAll('id');
  if (ids.length !== 1) throw new Error('链接必须包含唯一的商品 ID。');
  return { itemId: validatedId(ids[0]), platform: url.hostname === 'item.taobao.com' ? 'taobao' : 'tmall' };
}
