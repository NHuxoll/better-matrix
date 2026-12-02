import vectors from '../../../../../packages/matrix-core/src/search/matches.json';
import { fuzzyMatch, wordMatch } from '../search';

it.each(vectors)(
  'should highlight $query in $text using the shared Unicode positions',
  ({ text, query, positions, rank }) => {
    const match = fuzzyMatch(text, query);
    expect(match?.positions ?? null).toEqual(positions);

    if (rank !== undefined) expect(match?.rank).toBe(rank);
  },
);

it('should rank contiguous word matches before scattered characters', () => {
  expect(fuzzyMatch('green', 'gr')!.rank).toBeLessThan(fuzzyMatch('great room', 'grm')!.rank);
});

it('should find a message by the word as typed, not its letters scattered', () => {
  expect(wordMatch('kiwi-about.html', 'bot')).toBeNull();
  expect(wordMatch('eine Art Bot', 'bot')?.fit).toBe('word');
});

it('should match quoted words only together', () => {
  expect(wordMatch('the bot has art', '"art bot"')).toBeNull();
  expect(wordMatch('eine Art Bot', '„art bot“')?.positions).toEqual([5, 6, 7, 8, 9, 10, 11]);
});

it('should find no message for a lone quote', () => {
  expect(wordMatch('anything', '"')).toBeNull();
});

it('should split words at every space Rust splits at', () => {
  expect(wordMatch('art bot', 'art\u0085bot')?.fit).toBe('word');
});

it('should count a word right after an emoji as a whole word', () => {
  expect(wordMatch('\u26a0\ufe0fWarning: disk', 'warning')?.fit).toBe('word');
});
