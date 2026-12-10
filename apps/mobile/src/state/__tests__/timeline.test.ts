import { applyDiffs } from '../timeline';
import { entry, messageEntry } from '../../test/fixtures';

const ids = (entries: ReturnType<typeof applyDiffs>) => entries.map((e) => e.id);

describe('applyDiffs', () => {
  it('should insert at an index', () => {
    expect(
      ids(
        applyDiffs(
          [entry('a'), entry('c')],
          [{ type: 'Insert', data: { index: 1, entry: entry('b') } }],
        ),
      ),
    ).toEqual(['a', 'b', 'c']);
  });

  it('should replace at an index', () => {
    expect(
      ids(applyDiffs([entry('a')], [{ type: 'Set', data: { index: 0, entry: entry('z') } }])),
    ).toEqual(['z']);
  });

  it('should remove at an index', () => {
    expect(
      ids(applyDiffs([entry('a'), entry('b')], [{ type: 'Remove', data: { index: 0 } }])),
    ).toEqual(['b']);
  });

  it('should keep only the first entries on truncate', () => {
    expect(
      ids(
        applyDiffs(
          [entry('a'), entry('b'), entry('c')],
          [{ type: 'Truncate', data: { length: 1 } }],
        ),
      ),
    ).toEqual(['a']);
  });

  it('should add at both ends', () => {
    const diffs = [
      { type: 'PushFront' as const, data: entry('a') },
      { type: 'PushBack' as const, data: entry('c') },
    ];

    expect(ids(applyDiffs([entry('b')], diffs))).toEqual(['a', 'b', 'c']);
  });

  it('should keep the entries a reset leaves as they were', () => {
    const kept = entry('b');
    const next = applyDiffs([kept], [{ type: 'Reset', data: [entry('a'), entry('b')] }]);

    expect(next[1]).toBe(kept);
  });

  it('should keep an entry a set leaves as it was', () => {
    const kept = entry('b');
    const next = applyDiffs([kept], [{ type: 'Set', data: { index: 0, entry: entry('b') } }]);

    expect(next[0]).toBe(kept);
  });

  it('should take the entries a reset changes', () => {
    const changed = messageEntry('b', { timestamp_ms: 9 });
    const next = applyDiffs([entry('b')], [{ type: 'Reset', data: [changed] }]);

    expect(next[0]).toBe(changed);
  });

  it('should leave the entries it was given untouched', () => {
    const before = [entry('a')];
    applyDiffs(before, [{ type: 'Clear' }]);
    expect(ids(before)).toEqual(['a']);
  });
});
