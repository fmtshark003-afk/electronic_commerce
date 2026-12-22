export type CollectionTaskQuerySummary = {
  returnedCount: number;
  insertedCount: number;
};

export function lastValidCollectionTaskOffset(total: number, pageSize: number): number;
export function collectionTaskRetryMessage(summary: CollectionTaskQuerySummary): string;
