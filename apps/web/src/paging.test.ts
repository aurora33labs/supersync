import { describe, expect, it } from 'vitest';
import { mergeFirstPage, settleAll } from './paging';

const items = (...ids: string[]) => ids.map((id) => ({ id }));

describe('mergeFirstPage', () => {
  it('keeps pages loaded below the fresh first page', () => {
    const loaded = items('c', 'b', 'a', 'z', 'y');
    const merged = mergeFirstPage(loaded, 7, { items: items('d', 'c', 'b'), next_cursor: 9 });
    expect(merged.items.map((i) => i.id)).toEqual(['d', 'c', 'b', 'a', 'z', 'y']);
    expect(merged.cursor).toBe(7);
  });
  it('starts over when the first page no longer meets the loaded list', () => {
    const merged = mergeFirstPage(items('a', 'b'), 3, { items: items('x', 'y'), next_cursor: 5 });
    expect(merged).toEqual({ items: items('x', 'y'), cursor: 5 });
  });
  it('uses the page alone when everything fits in it', () => {
    expect(mergeFirstPage(items('a', 'b', 'c'), 3, { items: items('a'), next_cursor: null })).toEqual({ items: items('a'), cursor: null });
  });
});

describe('settleAll', () => {
  it('reports partial failures without stopping', async () => {
    const result = await settleAll([1, 2, 3], async (n) => {
      if (n === 2) throw new Error('nope');
    });
    expect(result.done).toEqual([1, 3]);
    expect(result.failed).toEqual([2]);
    expect((result.error as Error).message).toBe('nope');
  });
});
