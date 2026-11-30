import type { Page } from './types';

/**
 * Folds a fresh first page into a longer list that has more pages loaded: new and changed items
 * at the top are replaced, everything already loaded below stays (with its cursor).
 */
export function mergeFirstPage<T extends { id: string }>(loaded: T[], cursor: number | null, page: Page<T>): { items: T[]; cursor: number | null } {
  const last = page.items.at(-1);
  if (!last || page.next_cursor === null) return { items: page.items, cursor: page.next_cursor };
  const at = loaded.findIndex((i) => i.id === last.id);
  if (at < 0 || at === loaded.length - 1) return { items: page.items, cursor: at < 0 ? page.next_cursor : cursor };
  return { items: [...page.items, ...loaded.slice(at + 1)], cursor };
}

/** Runs `action` on every item; reports which succeeded and the first error, without stopping. */
export async function settleAll<T>(list: T[], action: (item: T) => Promise<unknown>): Promise<{ done: T[]; failed: T[]; error: unknown }> {
  const results = await Promise.allSettled(list.map(action));
  const done = list.filter((_, i) => results[i].status === 'fulfilled');
  const failed = list.filter((_, i) => results[i].status === 'rejected');
  const firstError = results.find((r): r is PromiseRejectedResult => r.status === 'rejected');
  return { done, failed, error: firstError?.reason };
}
