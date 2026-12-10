// The timeline plan: a timeline's rows, worked out in one pass over its entries before any row
// is drawn (the desktop's `plan` in ui/timeline.rs). Messages from one sender close together
// share a header, joins and leaves in a row merge into one line, and the list shows where
// visible history starts, a failed or loading page, date dividers and the "New" marker. Changes
// only the room log lists take no row unless room changes show, and a date divider over a day
// with nothing drawn is left out. The list draws only the rows near the screen, each by its plan
// entry.

import type {
  HiddenEvent,
  Message,
  RoomEvent,
  TimelineEntry,
} from '@better-matrix/matrix-native/types';

import { logOnly } from './roomLog';
import { isStandIn } from './safety';
import type { ShownMarker } from './newMarker';
import type { Timeline } from './types';

/** Messages from one sender this close together share one header. */
export const GROUP_WINDOW_MS = 5 * 60_000;

export type Row =
  /** Where the room's visible history begins. */
  | { kind: 'start'; key: string }
  | { kind: 'historyFailed'; key: string; error: string }
  | { kind: 'loading'; key: string }
  /**
   * A message; `continues` the one before it (same sender, close in time) or not. `latestCall`:
   * the newest call card, the one that shows whether the room's call is under way.
   */
  | { kind: 'message'; key: string; message: Message; continues: boolean; latestCall: boolean }
  /** Room events shown as one line: one, or a run of joins (or leaves). */
  | { kind: 'events'; key: string; events: RoomEvent[] }
  | { kind: 'date'; key: string; at: number }
  /** The "New" marker: where the unread messages begin; `fading` once read past. */
  | { kind: 'new'; key: string; fading: boolean }
  /** Under a thread's root: how many replies follow. */
  | { kind: 'replies'; key: string; count: number }
  /** An event timelines otherwise leave out, while hidden events show. */
  | { kind: 'hidden'; key: string; event: HiddenEvent };

export type RowKind = Row['kind'];

export interface PlanOptions {
  /** The thread's root event when the timeline is a thread's. */
  thread: string | null;
  /** The thread's root as the room's timeline has it, shown until the thread's own arrives. */
  root?: Message | null;
  /**
   * The "New" divider to draw (`state/newMarker.ts`), in place of the SDK's read marker, which
   * moves as receipts advance. Left out, the SDK's marker is drawn where it is.
   */
  marker?: ShownMarker | null;
  /** Draw hidden events (developer tools); left out, they take no row. */
  showHidden?: boolean;
  /**
   * Draw room changes only the room log lists otherwise (`logOnly`): profile and room setup
   * changes. Left out, they take no row, as an undrawn hidden event.
   */
  showRoomChanges?: boolean;
  /**
   * People the user ignores, confirmed or on the way, and those whose ignore is being undone
   * until that is saved: nothing they sent takes a row (their hidden entries even with
   * `showHidden`).
   */
  ignored?: readonly string[];
}

function isStart(entry: TimelineEntry): boolean {
  return entry.kind.type === 'Start';
}

/** Whether there is nothing older to load: the room's start, or a thread's root, is in. */
export function atStart(timeline: Timeline, thread: string | null): boolean {
  if (timeline.reachedStart) return true;

  return timeline.entries.some((entry) =>
    thread === null
      ? isStart(entry)
      : entry.kind.type === 'Message' && entry.kind.data.event_id === thread,
  );
}

/** Joins (or leaves) in a row read as one line. */
function groups(event: RoomEvent): boolean {
  return event.change.type === 'Joined' || event.change.type === 'Left';
}

/** Rows with content of their own: a date divider before none of them is left out. */
function drawn(row: Row): boolean {
  switch (row.kind) {
    case 'message':
    case 'events':
    case 'hidden':
    case 'start':
    case 'replies':
      return true;
    case 'date':
    case 'new':
    case 'loading':
    case 'historyFailed':
      return false;
  }
}

/** The rows without date dividers that have nothing drawn after them before the next one. */
function withoutEmptyDays(rows: Row[]): Row[] {
  let content = false;
  const kept: Row[] = [];

  for (let i = rows.length - 1; i >= 0; i--) {
    const row = rows[i];

    if (row === undefined) continue;

    if (row.kind === 'date') {
      if (content) kept.push(row);
      content = false;
    } else {
      kept.push(row);
      content ||= drawn(row);
    }
  }

  return kept.reverse();
}

/** The rows of a timeline, oldest first. */
export function planTimeline(timeline: Timeline, options: PlanOptions): Row[] {
  const { thread } = options;
  const ignored = options.ignored ?? [];

  // A hidden event takes a row only under the developer setting, never one an ignored person
  // sent, and never a stand-in for an ignored person's message (ADR 0011).
  const draws = (entry: TimelineEntry, event: HiddenEvent) =>
    (options.showHidden ?? false) && !ignored.includes(event.sender.id) && !isStandIn(entry);

  // A room change only the room log lists takes no row unless room changes show.
  const shows = (event: RoomEvent) => (options.showRoomChanges ?? false) || !logOnly(event.change);

  // Entries that take no row: hidden ones not drawn, room changes left out.
  const leftOut = (entry: TimelineEntry) =>
    entry.kind.type === 'Hidden'
      ? !draws(entry, entry.kind.data)
      : entry.kind.type === 'RoomEvent' && !shows(entry.kind.data);

  const inThread = thread !== null;
  const entries = timeline.entries;
  const rows: Row[] = [];
  const prefix = inThread ? 'thread-' : '';
  const hasStart = entries.some(isStart);

  if (!inThread && timeline.reachedStart && !hasStart)
    rows.push({ kind: 'start', key: 'timeline-start' });

  if (timeline.historyError !== null) {
    rows.push({
      kind: 'historyFailed',
      key: `${prefix}timeline-history-failed`,
      error: timeline.historyError,
    });
  } else if (timeline.loadingOlder && !atStart(timeline, thread)) {
    rows.push({ kind: 'loading', key: `${prefix}timeline-loading` });
  }

  const rootLoaded =
    inThread && entries.some((e) => e.kind.type === 'Message' && e.kind.data.event_id === thread);

  // The thread's own copy of its root may lack the summary: the replies loaded count too.
  const loadedReplies = inThread
    ? entries.filter((e) => e.kind.type === 'Message' && e.kind.data.event_id !== thread).length
    : 0;

  let previous: Message | null = null;

  const pushMessage = (key: string, message: Message) => {
    // Nothing an ignored person sent draws, a thread's root from the room's timeline included.
    if (ignored.includes(message.sender_id)) return;
    const prev: Message | null = previous;

    const continues =
      prev !== null &&
      prev.sender_id === message.sender_id &&
      message.timestamp_ms - prev.timestamp_ms < GROUP_WINDOW_MS &&
      message.reply_to === null;

    rows.push({ kind: 'message', key, message, continues, latestCall: false });
    previous = message;

    if (inThread && message.event_id === thread) {
      rows.push({
        kind: 'replies',
        key: 'thread-replies',
        count: Math.max(message.thread?.replies ?? 0, loadedReplies),
      });
      // Replies start their own run under the root.
      previous = null;
    }
  };

  if (inThread && !rootLoaded && options.root) pushMessage(`${prefix}msg-root`, options.root);
  const marker = options.marker;
  let index = 0;

  for (let entry = entries[0]; entry !== undefined; entry = entries[index]) {
    index += 1;
    const kind = entry.kind;

    if (marker && entry.id === marker.boundary) {
      rows.push({ kind: 'new', key: `${prefix}new-marker`, fading: marker.fading });
    }

    switch (kind.type) {
      case 'RoomEvent': {
        // Left out, it is as an undrawn hidden entry: messages around it still group.
        if (!shows(kind.data)) break;
        const events = [kind.data];
        // Hidden entries and room changes left out between joins don't break the run.
        // A run stops at the "New" divider, which stands between two of its events.
        const atMarker = () => marker != null && entries[index]?.id === marker.boundary;

        for (
          let after = entries[index];
          groups(kind.data) && after !== undefined && !atMarker();
          after = entries[index]
        ) {
          const next = after.kind;

          if (next.type === 'RoomEvent' && next.data.change.type === kind.data.change.type)
            events.push(next.data);
          else if (!leftOut(after)) break;
          index += 1;
        }

        rows.push({ kind: 'events', key: `${prefix}${entry.id}`, events });
        previous = null;
        break;
      }

      case 'Message':
        pushMessage(`${prefix}msg-${entry.id}`, kind.data);
        break;
      case 'DateDivider':
        rows.push({ kind: 'date', key: `${prefix}${entry.id}`, at: kind.data });
        previous = null;
        break;
      case 'ReadMarker':
        if (marker === undefined)
          rows.push({ kind: 'new', key: `${prefix}${entry.id}`, fading: false });
        break;
      case 'Start':
        if (!inThread) {
          rows.push({ kind: 'start', key: entry.id });
          previous = null;
        }

        break;
      case 'Hidden':
        if (draws(entry, kind.data)) {
          rows.push({ kind: 'hidden', key: `${prefix}${entry.id}`, event: kind.data });
          previous = null;
        }

        break;
    }
  }

  const shown = withoutEmptyDays(rows);

  for (let i = shown.length - 1; i >= 0; i--) {
    const row = shown[i];

    if (row?.kind === 'message' && row.message.content.type === 'Call') {
      shown[i] = { ...row, latestCall: true };
      break;
    }
  }

  return shown;
}

/** The first rows of a plan, where the reader is at the start of the history loaded. */
const START_ROWS = 3;

/** The topmost row on screen, as the list last reported it: its key and place. */
export interface TopRow {
  key: string;
  index: number;
}

/**
 * Whether to ask for older history though the list didn't say its start was reached: the
 * timeline is idle with more to load, and either nothing draws (a page holding only room changes
 * left out, or hidden events, maybe under the "New" marker: the list has no start to reach), or
 * the topmost row on screen (`top`) is still one of the first. The list says so only on
 * reaching its start, not while it stays there, so a page that added little or nothing to see
 * would otherwise be the last. The row is found by its key, which stays with it when a page
 * lands above; a key no longer in the plan (a date divider the SDK replaced) means the rows on
 * screen didn't move, or the list would have reported them, so its last place stands.
 */
export function wantsOlder(
  rows: readonly Row[],
  timeline: Timeline,
  thread: string | null,
  top: TopRow | null = null,
): boolean {
  const idle =
    !atStart(timeline, thread) &&
    !timeline.opening &&
    !timeline.loadingOlder &&
    timeline.historyError === null;

  if (!idle) return false;

  if (!rows.some(drawn)) return true;

  if (top === null) return false;

  const found = rows.findIndex((row) => row.key === top.key);
  const at = found >= 0 ? found : top.index;

  return at < START_ROWS;
}

/**
 * Whether `next` changes only what is above the newest thing `shown` draws, which stays as it was: a
 * page of older messages arriving (which may join the top group of events), or a change further
 * up; or it brings the first content of a timeline that drew nothing. Such a change waits until
 * the changes have settled (`useLandedRows`), so a page shows at once rather than row by row; one
 * that reaches the newest row (a new message, an edit of it) shows as it comes.
 */
export function bringsHistory(shown: readonly Row[], next: readonly Row[]): boolean {
  const before = shown.filter(drawn);
  const after = next.filter(drawn);
  const newest = before.at(-1);
  const now = after.at(-1);

  // A thread showing only its root and replies divider has drawn none of its own yet.
  if (newest === undefined || newest.kind === 'replies') return after.length > before.length;

  return now !== undefined && shownLast(now) === shownLast(newest);
}

/**
 * What a row shows last, the same object while that stays as it was (the store keeps entries a
 * change leaves): a message, a group's newest event (older ones joining it change its key).
 */
function shownLast(row: Row): Message | RoomEvent | string | undefined {
  if (row.kind === 'message') return row.message;

  if (row.kind === 'events') return row.events.at(-1);

  return row.key;
}

/** The row showing the message with this event ID. */
export function rowOf(rows: readonly Row[], eventId: string): number {
  return rows.findIndex((row) => row.kind === 'message' && row.message.event_id === eventId);
}

/**
 * The newest message the server has, which marking the timeline read reaches: once it is on
 * screen and differs from the one last marked, the timeline is marked read again.
 */
export function newestSent(entries: readonly TimelineEntry[]): string | null {
  for (let i = entries.length - 1; i >= 0; i--) {
    const kind = entries[i]?.kind;

    if (kind?.type === 'Message' && !kind.data.pending && !kind.data.event_id.startsWith('local:'))
      return kind.data.event_id;
  }

  return null;
}

/** What marking read last sent: up to which message, and whether the fully-read marker moved. */
export interface Marked {
  eventId: string;
  fullyRead: boolean;
}

/**
 * Whether to mark read now: on screen at the newest, with a newer message than last marked, or
 * with the fully-read marker now allowed to follow (`fullyRead`) where it wasn't last time.
 * `positioned`: the list stands where it opens, at a linked message when it opened at one; until
 * then, being "at the newest" is only where the list starts drawing, not what the reader sees.
 */
export function shouldMarkRead(options: {
  focused: boolean;
  positioned: boolean;
  atLatest: boolean;
  newest: string | null;
  fullyRead: boolean;
  lastMarked: Marked | null;
}): boolean {
  const { focused, positioned, atLatest, newest, fullyRead, lastMarked } = options;

  if (!focused || !positioned || !atLatest || newest === null) return false;

  return newest !== lastMarked?.eventId || (fullyRead && !lastMarked.fullyRead);
}
