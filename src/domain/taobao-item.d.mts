export type TaobaoItem = { itemId: string; platform: 'unknown' | 'taobao' | 'tmall' };
export function parseTaobaoItem(input: unknown): TaobaoItem;
