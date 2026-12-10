// History lands whole (ADR 0010): a page of older messages reaches the list in several changes
// (the engine's diffs, then the page after it while the screen isn't full yet). Drawn as they
// come, rows appear one by one and the list lays itself out again under the reader. Until the
// paging stops and the changes settle, the list keeps drawing what it had.

import { useEffect, useState } from 'react';

import { bringsHistory, type Row } from '../../state/plan';

/** How long history has to stop changing before it lands. */
export const SETTLE_MS = 120;

/**
 * The rows to draw: `rows` as they are, but held back while the timeline is `opening` (its first
 * rows, or a thread's replies under its root, come in several changes), and while changes leave
 * the newest drawn row as it was (history arriving above it); shown once the timeline isn't
 * `paging` and the changes have stopped for `SETTLE_MS`.
 */
export function useLandedRows(rows: Row[], opening: boolean, paging: boolean): Row[] {
  const [landed, setLanded] = useState(rows);
  const holds = landed !== rows && (opening || bringsHistory(landed, rows));

  if (landed !== rows && !holds) setLanded(rows);

  useEffect(() => {
    if (!holds || opening || paging) return;
    const timer = setTimeout(() => setLanded(rows), SETTLE_MS);

    return () => clearTimeout(timer);
  }, [holds, opening, paging, rows]);

  return holds ? landed : rows;
}
