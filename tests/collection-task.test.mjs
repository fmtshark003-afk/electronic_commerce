import test from 'node:test';
import assert from 'node:assert/strict';
import {
  collectionTaskRetryMessage,
  lastValidCollectionTaskOffset,
} from '../src/domain/collection-task.mjs';

test('returns the first-page offset when there are no tasks', () => {
  assert.equal(lastValidCollectionTaskOffset(0, 30), 0);
});

test('keeps the current offset when it is still a valid page boundary', () => {
  assert.equal(lastValidCollectionTaskOffset(30, 30), 0);
  assert.equal(lastValidCollectionTaskOffset(31, 30), 30);
  assert.equal(lastValidCollectionTaskOffset(75, 30), 60);
});

test('moves back to the last available page after history shrinks', () => {
  assert.equal(lastValidCollectionTaskOffset(10, 30), 0);
  assert.equal(lastValidCollectionTaskOffset(61, 30), 60);
});

test('normalizes invalid page sizes and task counts safely', () => {
  assert.equal(lastValidCollectionTaskOffset(-5, 30), 0);
  assert.equal(lastValidCollectionTaskOffset(20, 0), 19);
  assert.equal(lastValidCollectionTaskOffset(Number.NaN, 30), 0);
});

test('reports actual retry counts, including a successful empty response', () => {
  assert.equal(
    collectionTaskRetryMessage({ returnedCount: 0, insertedCount: 0 }),
    '查询成功：返回 0 条评价，新增 0 条。',
  );
  assert.equal(
    collectionTaskRetryMessage({ returnedCount: 8, insertedCount: 3 }),
    '查询成功：返回 8 条评价，新增 3 条。',
  );
});

test('normalizes negative or invalid retry counts without displaying them', () => {
  assert.equal(
    collectionTaskRetryMessage({ returnedCount: -1, insertedCount: Number.NaN }),
    '查询成功：返回 0 条评价，新增 0 条。',
  );
});
