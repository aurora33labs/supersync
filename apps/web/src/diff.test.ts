import { describe, expect, it } from 'vitest';
import { diffBlocks } from './Diff';

describe('diffBlocks', () => {
  it('pairs what was removed with what replaced it', () => {
    const blocks = diffBlocks('a\nold line\nz\n', 'a\nnew line\nz\n');
    expect(blocks).toEqual([
      { kind: 'same', text: 'a\n' },
      { kind: 'change', removed: 'old line\n', added: 'new line\n' },
      { kind: 'same', text: 'z\n' },
    ]);
  });
  it('keeps pure additions and removals as one-sided changes', () => {
    expect(diffBlocks('a\n', 'a\nb\n')).toEqual([
      { kind: 'same', text: 'a\n' },
      { kind: 'change', removed: '', added: 'b\n' },
    ]);
    expect(diffBlocks('a\nb\n', 'b\n')).toEqual([
      { kind: 'change', removed: 'a\n', added: '' },
      { kind: 'same', text: 'b\n' },
    ]);
  });
});
