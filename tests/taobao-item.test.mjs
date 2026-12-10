import test from 'node:test';
import assert from 'node:assert/strict';
import { parseTaobaoItem } from '../src/domain/taobao-item.mjs';

const valid = [
  [' 123456789012 ', '123456789012', 'unknown'],
  ['https://item.taobao.com/item.htm?id=123456789012&skuId=99', '123456789012', 'taobao'],
  ['https://detail.tmall.com/item.htm?id=9876543210', '9876543210', 'tmall'],
  ['https://detail.tmall.hk/item.htm?id=8', '8', 'tmall'],
  ['http://chaoshi.detail.tmall.com/item.htm?id=9', '9', 'tmall'],
  ['9223372036854775807', '9223372036854775807', 'unknown'],
  ['https://item.taobao.com/item.htm?id=9007199254740993#details', '9007199254740993', 'taobao'],
];
for (const [input, itemId, platform] of valid) {
  test('accepts ' + input, () => assert.deepEqual(parseTaobaoItem(input), { itemId, platform }));
}
const invalid = [
  '', '0', '001', '9223372036854775808', '-1', '1e3', '1.5', '１２３',
  'https://item.taobao.com/item.htm?id=1&id=2', 'https://item.taobao.com/item.htm?id=1&id=1',
  'https://item.taobao.com/item.htm', 'https://item.taobao.com/item.htm?id=',
  'https://item.taobao.com.evil.example/item.htm?id=1', 'https://item.taobao.com@evil.example/item.htm?id=1',
  'https://user:pass@item.taobao.com/item.htm?id=1', 'https://item.taobao.com:444/item.htm?id=1',
  'https://item.taobao.com/search?id=1', 'https://m.tb.cn/example', 'javascript:alert(1)',
  'https://item.taobao.com/item.htm?id=1%0A', 'https://item.taobao.com/item.htm?id=1.0',
  'https://item.taobao.com/item.htm?id=1\\', 'https://item.taobao.com/item.htm?id=1\n', 'https://item.taobao.com/item.htm?id=1\r', '\thttps://item.taobao.com/item.htm?id=1', null,
];
for (const input of invalid) {
  test('rejects ' + String(input), () => assert.throws(() => parseTaobaoItem(input), Error));
}
