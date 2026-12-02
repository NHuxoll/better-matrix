// Matching shared with matrix-core::search; positions count Unicode scalar values.

/** How a matched term sits in the text's words, best first, as matrix-core's `Fit`. */
export type Fit = 'word' | 'start' | 'inside';

export const FIT_ORDER: Record<Fit, number> = { word: 0, start: 1, inside: 2 };

export interface FuzzyMatch {
  positions: number[];
  rank: number;
  /** How well the term that fits worst sits in its word. */
  fit: Fit;
}

/** Each query word as a case- and accent-insensitive subsequence: names. */
export function fuzzyMatch(text: string, query: string): FuzzyMatch | null {
  return findTerms(text, query.split(SPACE).filter(Boolean), false);
}

/**
 * Each query word as a case- and accent-insensitive run of characters, quoted words together as
 * one phrase: messages, as matrix-core's `word_match`.
 */
export function wordMatch(text: string, query: string): FuzzyMatch | null {
  return findTerms(text, phrases(query), true);
}

/** The query's words, and the words in double quotes as one term; an open quote runs on. */
function phrases(query: string): string[] {
  return query.split(/["“”„«»]/u).flatMap((part, i) => {
    const words = part.split(SPACE).filter(Boolean);

    if (i % 2 === 0) return words;

    return words.length === 0 ? [] : [words.join(' ')];
  });
}

// Whitespace as Rust's `split_whitespace` reads it: JavaScript's `\s` leaves out U+0085.
const SPACE = /[\s\u0085]+/u;

function findTerms(text: string, terms: string[], contiguous: boolean): FuzzyMatch | null {
  const folded = Array.from(text).flatMap((c, i) => fold(c).map((c) => ({ c, i })));
  const occurrences = new Map<string, number[]>();
  folded.forEach(({ c }, i) => {
    const indices = occurrences.get(c) ?? [];
    indices.push(i);
    occurrences.set(c, indices);
  });
  const positions = new Set<number>();
  let rank = 0;
  let fit: Fit = 'word';
  let asked = false;

  for (const term of terms) {
    const needle = Array.from(term).flatMap(fold);
    let best: FuzzyMatch | null = null;

    // A term of accents alone asks for nothing.
    if (needle.length === 0) continue;
    asked = true;

    if (needle.some((c) => !occurrences.has(c))) return null;

    for (const start of occurrences.get(needle[0] ?? '') ?? []) {
      // Folded indices: a dropped accent is no gap and no word's edge.
      const found = contiguous
        ? side(folded, needle, start)
        : scattered(occurrences, needle, start);

      if (found === null) continue;
      const first = found[0] ?? 0;
      const last = found[found.length - 1] ?? first;
      const gaps = Math.max(0, last - first + 1 - needle.length);

      // A term opening or closing with punctuation (`.html`) brings its own word edge.
      const boundary =
        !inWord(needle[0] ?? '') || first === 0 || !inWord(folded[first - 1]?.c ?? '');

      const ends = !inWord(needle[needle.length - 1] ?? '') || !inWord(folded[last + 1]?.c ?? '');
      const here: Fit = !boundary ? 'inside' : gaps === 0 && ends ? 'word' : 'start';
      const score = gaps * 100 + (boundary ? 0 : 10) + (folded[first]?.i ?? 0);

      const better =
        best === null ||
        (contiguous
          ? FIT_ORDER[here] - FIT_ORDER[best.fit] || score - best.rank
          : score - best.rank) < 0;

      if (better) best = { positions: found.map((i) => folded[i]?.i ?? 0), rank: score, fit: here };

      // Nothing later can beat a consecutive word start (a whole word, for messages).
      if (contiguous ? here === 'word' : gaps === 0 && boundary) break;
    }

    if (best === null) return null;
    rank += best.rank;

    if (FIT_ORDER[best.fit] > FIT_ORDER[fit]) fit = best.fit;
    best.positions.forEach((i) => positions.add(i));
  }

  // A message search for nothing searchable (a lone quote, an accent) finds nothing.
  if (!asked && contiguous) return null;

  return { positions: [...positions].sort((a, b) => a - b), rank, fit };
}

/** The needle's characters in order from `start`, each at its first place after the last. */
function scattered(
  occurrences: Map<string, number[]>,
  needle: string[],
  start: number,
): number[] | null {
  const found = [start];

  for (const c of needle.slice(1)) {
    const candidates = occurrences.get(c) ?? [];
    const at = found[found.length - 1] ?? start;
    let low = 0;
    let high = candidates.length;

    while (low < high) {
      const middle = Math.floor((low + high) / 2);

      if ((candidates[middle] ?? 0) <= at) low = middle + 1;
      else high = middle;
    }

    const index = candidates[low];

    if (index === undefined) return null;
    found.push(index);
  }

  return found;
}

/** The needle side by side from `start`, if it is there. */
function side(folded: { c: string }[], needle: string[], start: number): number[] | null {
  const indices = needle.map((_, offset) => start + offset);

  return indices.every((at, offset) => folded[at]?.c === needle[offset]) ? indices : null;
}

// Lowercase, without Latin, Greek and Cyrillic accents, Hebrew points or Arabic vowel marks, ß as
// ss, as matrix-core folds.
const ACCENT =
  /[\u0300-\u036f\u0591-\u05bd\u05bf\u05c1\u05c2\u05c4\u05c5\u05c7\u0610-\u061a\u064b-\u065f\u0670\u06d6-\u06dc\u06df-\u06e4\u06e7\u06e8\u06ea-\u06ed]/u;

function fold(char: string): string[] {
  const decomposed = char.normalize('NFD');
  const base = ACCENT.test(decomposed) ? decomposed : char;

  return Array.from(base.toLowerCase())
    .filter((c) => !ACCENT.test(c))
    .flatMap((c) => (c === 'ß' ? ['s', 's'] : [c === 'ς' ? 'σ' : c]));
}

// Scripts written without spaces (Chinese, Japanese, Thai, Lao, Khmer, Myanmar) have no word
// edges to find: each of their characters counts as one.
const SPACELESS = /[฀-໿က-႟ក-៿぀-ヿㇰ-ㇿ㐀-䶿一-鿿豈-﫿ｦ-ﾟ\u{20000}-\u{3134f}]/u;

const EMOJI_MARK = /[\u20e3\ufe00-\ufe0f\u{e0100}-\u{e01ef}]/u;

function inWord(c: string): boolean {
  // Marks (a virama, a vowel sign) belong to the letters they join; an emoji's (its
  // presentation selector, a keycap) belong to no word.
  return /[\p{Alphabetic}\p{N}\p{M}]/u.test(c) && !SPACELESS.test(c) && !EMOJI_MARK.test(c);
}
