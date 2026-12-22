export function lastValidCollectionTaskOffset(total, pageSize) {
  const safeTotal = Number.isFinite(total) ? Math.max(0, Math.trunc(total)) : 0;
  const safePageSize = Number.isFinite(pageSize) ? Math.max(1, Math.trunc(pageSize)) : 1;
  return safeTotal === 0
    ? 0
    : Math.floor((safeTotal - 1) / safePageSize) * safePageSize;
}

export function collectionTaskRetryMessage(summary) {
  const returnedCount = Number.isFinite(summary?.returnedCount)
    ? Math.max(0, Math.trunc(summary.returnedCount))
    : 0;
  const insertedCount = Number.isFinite(summary?.insertedCount)
    ? Math.max(0, Math.trunc(summary.insertedCount))
    : 0;
  return `查询成功：返回 ${returnedCount} 条评价，新增 ${insertedCount} 条。`;
}
