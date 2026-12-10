import type { TimelineEntry } from '@better-matrix/matrix-native/types';

import {
  atStart,
  bringsHistory,
  GROUP_WINDOW_MS,
  newestSent,
  planTimeline,
  rowOf,
  shouldMarkRead,
  wantsOlder,
} from '../plan';
import { hiddenEntry as hiddenStandIn } from '../safety';
import {
  ADA,
  entry,
  GRACE,
  hiddenEntry,
  message,
  messageEntry,
  person,
  roomEventEntry,
  timelineOf,
  withContent,
} from '../../test/fixtures';

const room = { thread: null };

const kinds = (entries: TimelineEntry[], change = {}) =>
  planTimeline(timelineOf(entries, change), room).map((r) => r.kind);

const ada = person(ADA, 'Ada');

const grace = person(GRACE, 'Grace');

const T = 1_700_000_000_000;

const marked = (eventId: string) => ({ eventId, fullyRead: false });

describe('planTimeline', () => {
  it('should give each message a row', () => {
    expect(kinds([entry('a'), entry('b')])).toEqual(['message', 'message']);
  });

  it('should continue a message from the same sender soon after', () => {
    const rows = planTimeline(
      timelineOf([messageEntry('a'), messageEntry('b', { timestamp_ms: T + 60_000 })]),
      room,
    );

    expect(rows.map((r) => r.kind === 'message' && r.continues)).toEqual([false, true]);
  });

  it('should start a new group after the group window', () => {
    const rows = planTimeline(
      timelineOf([messageEntry('a'), messageEntry('b', { timestamp_ms: T + GROUP_WINDOW_MS })]),
      room,
    );

    expect(rows.map((r) => r.kind === 'message' && r.continues)).toEqual([false, false]);
  });

  it('should start a new group for another sender', () => {
    const rows = planTimeline(
      timelineOf([messageEntry('a'), messageEntry('b', { sender_id: ADA })]),
      room,
    );

    expect(rows.map((r) => r.kind === 'message' && r.continues)).toEqual([false, false]);
  });

  it('should start a new group for a reply', () => {
    const reply = { event_id: 'a', sender_name: 'Grace', body: 'a', call: null };

    const rows = planTimeline(
      timelineOf([messageEntry('a'), messageEntry('b', { reply_to: reply })]),
      room,
    );

    expect(rows.map((r) => r.kind === 'message' && r.continues)).toEqual([false, false]);
  });

  it('should start a new group after a date divider', () => {
    const divider: TimelineEntry = { id: 'd', kind: { type: 'DateDivider', data: T } };
    const rows = planTimeline(timelineOf([messageEntry('a'), divider, messageEntry('b')]), room);
    expect(rows.map((r) => r.kind === 'message' && r.continues)).toEqual([false, false, false]);
  });

  it('should merge joins in a row into one line', () => {
    const rows = planTimeline(
      timelineOf([
        roomEventEntry('1', ada, { type: 'Joined' }),
        roomEventEntry('2', grace, { type: 'Joined' }),
      ]),
      room,
    );

    expect(rows.map((r) => (r.kind === 'events' ? r.events.length : 0))).toEqual([2]);
  });

  it('should merge joins across hidden entries', () => {
    const hidden = hiddenEntry('h');

    const rows = planTimeline(
      timelineOf([
        roomEventEntry('1', ada, { type: 'Joined' }),
        hidden,
        roomEventEntry('2', grace, { type: 'Joined' }),
      ]),
      room,
    );

    expect(rows.map((r) => (r.kind === 'events' ? r.events.length : 0))).toEqual([2]);
  });

  it('should not merge a join with a leave', () => {
    const entries = [
      roomEventEntry('1', ada, { type: 'Joined' }),
      roomEventEntry('2', grace, { type: 'Left' }),
    ];

    expect(kinds(entries)).toEqual(['events', 'events']);
  });

  it('should not merge other room events', () => {
    const entries = [
      roomEventEntry('1', ada, { type: 'Invited', data: grace }),
      roomEventEntry('2', ada, { type: 'Invited', data: grace }),
    ];

    expect(kinds(entries)).toEqual(['events', 'events']);
  });

  it('should show the read marker as the new row', () => {
    expect(kinds([entry('a'), { id: 'r', kind: { type: 'ReadMarker' } }, entry('b')])).toEqual([
      'message',
      'new',
      'message',
    ]);
  });

  it('should show the start of history once reached', () => {
    expect(kinds([entry('a')], { reachedStart: true })).toEqual(['start', 'message']);
  });

  it('should show the start entry once', () => {
    expect(
      kinds([{ id: 's', kind: { type: 'Start' } }, entry('a')], { reachedStart: true }),
    ).toEqual(['start', 'message']);
  });

  it('should show a page loading above the messages', () => {
    expect(kinds([entry('a')], { loadingOlder: true })).toEqual(['loading', 'message']);
  });

  it('should show a failed page in place of loading', () => {
    expect(kinds([entry('a')], { loadingOlder: true, historyError: 'offline' })).toEqual([
      'historyFailed',
      'message',
    ]);
  });

  it('should leave hidden entries out', () => {
    expect(kinds([hiddenEntry('h')])).toEqual([]);
  });

  it('should give hidden entries a row while hidden events show', () => {
    const rows = planTimeline(timelineOf([hiddenEntry('h')]), { ...room, showHidden: true });

    expect(rows.map((r) => (r.kind === 'hidden' ? r.event.event_type : r.kind))).toEqual([
      'm.room.server_acl',
    ]);
  });

  it('should never draw what an ignored person sent, even while hidden events show', () => {
    const rows = planTimeline(
      timelineOf([hiddenEntry('h'), messageEntry('$m', { sender_id: ADA })]),
      {
        ...room,
        showHidden: true,
        ignored: [GRACE],
      },
    );

    expect(rows.map((r) => r.kind)).toEqual(['message']);
  });

  it('should merge joins across an ignored person’s hidden event, even while hidden events show', () => {
    const rows = planTimeline(
      timelineOf([
        roomEventEntry('1', ada, { type: 'Joined' }),
        hiddenEntry('h'),
        roomEventEntry('2', grace, { type: 'Joined' }),
      ]),
      { ...room, showHidden: true, ignored: [GRACE] },
    );

    expect(rows.map((r) => r.kind)).toEqual(['events']);
  });

  it('should never draw a stand-in for an ignored person’s message, even once they aren’t', () => {
    const standIn = hiddenStandIn('s', message('$spam'));
    const rows = planTimeline(timelineOf([standIn]), { ...room, showHidden: true, ignored: [] });

    expect(rows).toEqual([]);
  });

  it('should not draw a thread’s root from the room’s timeline when its sender is ignored', () => {
    const rows = planTimeline(timelineOf([]), {
      thread: '$root',
      root: message('$root'),
      ignored: [GRACE],
    });

    expect(rows.map((r) => r.kind)).toEqual([]);
  });

  it('should not merge joins across a hidden event that shows', () => {
    const rows = planTimeline(
      timelineOf([
        roomEventEntry('1', ada, { type: 'Joined' }),
        hiddenEntry('h'),
        roomEventEntry('2', grace, { type: 'Joined' }),
      ]),
      { ...room, showHidden: true },
    );

    expect(rows.map((r) => r.kind)).toEqual(['events', 'hidden', 'events']);
  });

  it('should leave a room change only the room log lists out by default', () => {
    expect(kinds([roomEventEntry('1', ada, { type: 'ProfilePicture' })])).toEqual([]);
  });

  it('should draw a room change only the room log lists while room changes show', () => {
    const rows = planTimeline(timelineOf([roomEventEntry('1', ada, { type: 'ProfilePicture' })]), {
      ...room,
      showRoomChanges: true,
    });

    expect(rows.map((r) => r.kind)).toEqual(['events']);
  });

  it('should merge joins across a room change left out', () => {
    const rows = planTimeline(
      timelineOf([
        roomEventEntry('1', ada, { type: 'Joined' }),
        roomEventEntry('2', ada, { type: 'DisplayName', data: 'Ada L.' }),
        roomEventEntry('3', grace, { type: 'Joined' }),
      ]),
      room,
    );

    expect(rows.map((r) => (r.kind === 'events' ? r.events.length : 0))).toEqual([2]);
  });

  it('should continue a message group across a room change left out', () => {
    const rows = planTimeline(
      timelineOf([
        messageEntry('a'),
        roomEventEntry('e', grace, { type: 'ProfilePicture' }),
        messageEntry('b', { timestamp_ms: T + 60_000 }),
      ]),
      room,
    );

    expect(rows.map((r) => r.kind === 'message' && r.continues)).toEqual([false, true]);
  });

  it('should leave out a date divider over a day with nothing drawn', () => {
    const entries: TimelineEntry[] = [
      { id: 'd1', kind: { type: 'DateDivider', data: T } },
      roomEventEntry('e', ada, { type: 'RoomTopic', data: 'Plans' }),
      hiddenEntry('h'),
      { id: 'd2', kind: { type: 'DateDivider', data: T + 86_400_000 } },
      messageEntry('a'),
    ];

    expect(planTimeline(timelineOf(entries), room).map((r) => r.key)).toEqual(['d2', 'msg-a']);
  });

  it('should leave out a date divider over a day only an ignored person wrote in', () => {
    const entries: TimelineEntry[] = [
      messageEntry('a', { sender_id: ADA }),
      { id: 'd', kind: { type: 'DateDivider', data: T } },
      messageEntry('b', { sender_id: GRACE }),
    ];

    const rows = planTimeline(timelineOf(entries), { ...room, ignored: [GRACE] });

    expect(rows.map((r) => r.key)).toEqual(['msg-a']);
  });

  it('should keep a date divider over a day with something drawn', () => {
    const entries: TimelineEntry[] = [
      { id: 'd', kind: { type: 'DateDivider', data: T } },
      roomEventEntry('e', ada, { type: 'RoomTopic', data: 'Plans' }),
      messageEntry('a'),
    ];

    expect(planTimeline(timelineOf(entries), room).map((r) => r.key)).toEqual(['d', 'msg-a']);
  });

  it('should not count the New divider as something drawn on its day', () => {
    const entries: TimelineEntry[] = [
      messageEntry('a'),
      { id: 'd', kind: { type: 'DateDivider', data: T } },
      { id: 'r', kind: { type: 'ReadMarker' } },
    ];

    expect(kinds(entries)).toEqual(['message', 'new']);
  });

  it('should mark only the newest call card as the latest', () => {
    const call = { type: 'Call' as const, data: { video: true, direct: false, declined_by: [] } };

    const entries = ['a', 'b'].map((id): TimelineEntry => ({
      id,
      kind: { type: 'Message', data: withContent(id, call) },
    }));

    const rows = planTimeline(timelineOf(entries), room);
    expect(rows.map((r) => r.kind === 'message' && r.latestCall)).toEqual([false, true]);
  });

  it('should key rows by their entries', () => {
    expect(planTimeline(timelineOf([entry('a')]), room).map((r) => r.key)).toEqual(['msg-a']);
  });
});

describe('planning a thread', () => {
  const thread = { thread: 'root' };

  it('should show the root from the room until the thread has it', () => {
    const rows = planTimeline(timelineOf([entry('reply')]), { ...thread, root: message('root') });
    expect(rows.map((r) => r.kind)).toEqual(['message', 'replies', 'message']);
  });

  it('should show the thread own root once it has it', () => {
    const rows = planTimeline(timelineOf([entry('root'), entry('reply')]), {
      ...thread,
      root: message('root'),
    });

    expect(rows.map((r) => r.key)).toEqual([
      'thread-msg-root',
      'thread-replies',
      'thread-msg-reply',
    ]);
  });

  it('should start a new group for the first reply', () => {
    const rows = planTimeline(timelineOf([entry('root'), entry('reply')]), thread);
    expect(rows.flatMap((r) => (r.kind === 'message' ? [r.continues] : []))).toEqual([
      false,
      false,
    ]);
  });

  it('should count the replies loaded when the root has no summary', () => {
    const rows = planTimeline(timelineOf([entry('root'), entry('r1'), entry('r2')]), thread);
    expect(rows.find((r) => r.kind === 'replies')).toMatchObject({ count: 2 });
  });

  it('should count the replies the root summary has when more than are loaded', () => {
    const summary = { replies: 7, latest: null, latest_at: null, unread: false };

    const rows = planTimeline(
      timelineOf([messageEntry('root', { thread: summary }), entry('r1')]),
      thread,
    );

    expect(rows.find((r) => r.kind === 'replies')).toMatchObject({ count: 7 });
  });

  it('should not show the start of history', () => {
    expect(
      planTimeline(timelineOf([entry('root')], { reachedStart: true }), thread).map((r) => r.kind),
    ).toEqual(['message', 'replies']);
  });
});

describe('atStart', () => {
  it('should be at the start once the start entry is in', () => {
    expect(atStart(timelineOf([{ id: 's', kind: { type: 'Start' } }]), null)).toBe(true);
  });

  it('should be at the start of a thread once its root is in', () => {
    expect(atStart(timelineOf([entry('root')]), 'root')).toBe(true);
  });

  it('should not be at the start before either', () => {
    expect(atStart(timelineOf([entry('a')]), 'root')).toBe(false);
  });
});

describe('bringsHistory', () => {
  // The same entries across changes, as the store keeps those a change leaves.
  const entries = new Map<string, TimelineEntry>();

  const at = (id: string, make: () => TimelineEntry = () => entry(id)) => {
    const known = entries.get(id) ?? make();
    entries.set(id, known);

    return known;
  };

  beforeEach(() => entries.clear());
  const rows = (...ids: string[]) => planTimeline(timelineOf(ids.map((id) => at(id))), room);
  const join = (id: string) => at(id, () => roomEventEntry(id, ada, { type: 'Joined' }));

  const replies = (...ids: string[]) =>
    planTimeline(timelineOf(ids.map((id) => at(id))), { thread: 'root', root: message('root') });

  it('should hold a page of older messages arriving above what is drawn', () => {
    expect(bringsHistory(rows('c', 'd'), rows('a', 'b', 'c', 'd'))).toBe(true);
  });

  it('should hold the first content of a timeline that drew nothing', () => {
    expect(bringsHistory([], rows('a'))).toBe(true);
  });

  it('should show a new message at once', () => {
    expect(bringsHistory(rows('c', 'd'), rows('a', 'b', 'c', 'd', 'e'))).toBe(false);
  });

  it('should show an edit of the newest message at once', () => {
    const shown = rows('c', 'd');
    entries.set('d', messageEntry('d', { edited: true }));

    expect(bringsHistory(shown, rows('c', 'd'))).toBe(false);
  });

  it('should show an edit of the newest message at once while history arrives', () => {
    const shown = rows('c', 'd');
    entries.set('d', messageEntry('d', { edited: true }));

    expect(bringsHistory(shown, rows('b', 'c', 'd'))).toBe(false);
  });

  it('should hold the first replies of a thread showing only its root', () => {
    expect(bringsHistory(replies(), replies('a'))).toBe(true);
  });

  it('should hold older replies arriving under a thread root that stays on top', () => {
    expect(bringsHistory(replies('c', 'd'), replies('a', 'b', 'c', 'd'))).toBe(true);
  });

  it('should hold older history whose events join the top group of events', () => {
    const shown = planTimeline(timelineOf([join('b'), at('2')]), room);
    const next = planTimeline(timelineOf([at('1'), join('a'), join('b'), at('2')]), room);

    expect(bringsHistory(shown, next)).toBe(true);
  });

  it('should hold older events joining a group that is all that is drawn', () => {
    const shown = planTimeline(timelineOf([join('b')]), room);
    const next = planTimeline(timelineOf([join('a'), join('b')]), room);

    expect(bringsHistory(shown, next)).toBe(true);
  });

  it('should show a new event joining the newest group at once', () => {
    const shown = planTimeline(timelineOf([join('a')]), room);
    const next = planTimeline(timelineOf([join('a'), join('b')]), room);

    expect(bringsHistory(shown, next)).toBe(false);
  });

  it('should hold older events that only extend the top group of events', () => {
    const shown = planTimeline(timelineOf([join('b'), at('2')]), room);
    const next = planTimeline(timelineOf([join('a'), join('b'), at('2')]), room);

    expect(bringsHistory(shown, next)).toBe(true);
  });
});

describe('wantsOlder', () => {
  const topic = () => roomEventEntry('topic', ada, { type: 'RoomTopic', data: 'News' });

  it('should ask for older history when a page holds only changes left out', () => {
    const timeline = timelineOf([topic()]);
    expect(wantsOlder(planTimeline(timeline, room), timeline, null)).toBe(true);
  });

  it('should ask though the New marker stands over changes left out', () => {
    const timeline = timelineOf([{ id: 'marker', kind: { type: 'ReadMarker' } }, topic()]);
    expect(wantsOlder(planTimeline(timeline, room), timeline, null)).toBe(true);
  });

  it('should ask while the reader stays at the start of what is loaded', () => {
    const timeline = timelineOf([topic(), entry('a'), entry('b'), entry('c'), entry('d')]);
    const rows = planTimeline(timeline, room);
    expect(wantsOlder(rows, timeline, null, { key: rows[0]?.key ?? '', index: 0 })).toBe(true);
  });

  it('should not ask once a page moved the start off screen', () => {
    const timeline = timelineOf([entry('a'), entry('b'), entry('c'), entry('d'), entry('e')]);
    const rows = planTimeline(timeline, room);
    expect(wantsOlder(rows, timeline, null, { key: rows[4]?.key ?? '', index: 0 })).toBe(false);
  });

  it("should keep the top row's place when the SDK replaced it with a new key", () => {
    const timeline = timelineOf([
      { id: 'day-2', kind: { type: 'DateDivider', data: T } },
      entry('a'),
      entry('b'),
    ]);

    const rows = planTimeline(timeline, room);
    expect(wantsOlder(rows, timeline, null, { key: 'day-1', index: 0 })).toBe(true);
  });

  it('should not ask while the reader is away from the start', () => {
    const timeline = timelineOf([entry('a')]);
    expect(wantsOlder(planTimeline(timeline, room), timeline, null)).toBe(false);
  });

  it('should not ask while a page is on its way', () => {
    const timeline = timelineOf([topic()], { loadingOlder: true });
    expect(wantsOlder([], timeline, null)).toBe(false);
  });

  it('should not ask once the start is in', () => {
    const timeline = timelineOf([topic()], { reachedStart: true });
    expect(wantsOlder([], timeline, null)).toBe(false);
  });
});

describe('rowOf', () => {
  it('should find the row of a message', () => {
    const rows = planTimeline(timelineOf([entry('a'), entry('b')]), room);
    expect(rowOf(rows, 'b')).toBe(1);
  });
});

describe('marking read', () => {
  it('should reach the newest message the server has', () => {
    expect(newestSent([entry('a'), messageEntry('b', { pending: true })])).toBe('a');
  });

  it('should mark read when the newest is on screen and new', () => {
    expect(
      shouldMarkRead({
        positioned: true,
        focused: true,
        atLatest: true,
        newest: 'b',
        fullyRead: false,
        lastMarked: marked('a'),
      }),
    ).toBe(true);
  });

  it('should not mark read again for the same message', () => {
    expect(
      shouldMarkRead({
        positioned: true,
        focused: true,
        atLatest: true,
        newest: 'b',
        fullyRead: false,
        lastMarked: marked('b'),
      }),
    ).toBe(false);
  });

  it('should not mark read while scrolled up', () => {
    expect(
      shouldMarkRead({
        positioned: true,
        focused: true,
        atLatest: false,
        newest: 'b',
        fullyRead: false,
        lastMarked: null,
      }),
    ).toBe(false);
  });

  it('should mark read again once the fully-read marker may follow', () => {
    expect(
      shouldMarkRead({
        positioned: true,
        focused: true,
        atLatest: true,
        newest: 'b',
        fullyRead: true,
        lastMarked: marked('b'),
      }),
    ).toBe(true);
  });

  it('should not mark read again once the fully-read marker followed', () => {
    const last = { eventId: 'b', fullyRead: true };
    expect(
      shouldMarkRead({
        positioned: true,
        focused: true,
        atLatest: true,
        newest: 'b',
        fullyRead: true,
        lastMarked: last,
      }),
    ).toBe(false);
  });

  it('should not mark read before the list scrolled to a linked message', () => {
    expect(
      shouldMarkRead({
        positioned: false,
        focused: true,
        atLatest: true,
        newest: 'b',
        fullyRead: false,
        lastMarked: null,
      }),
    ).toBe(false);
  });

  it('should not mark read while another screen is on top', () => {
    expect(
      shouldMarkRead({
        positioned: true,
        focused: false,
        atLatest: true,
        newest: 'b',
        fullyRead: false,
        lastMarked: null,
      }),
    ).toBe(false);
  });
});

describe('the New divider', () => {
  const marker = { id: 'marker', kind: { type: 'ReadMarker' as const } };

  it('should stand before its boundary even after the read marker moved', () => {
    const rows = planTimeline(
      timelineOf([messageEntry('$1'), messageEntry('$2'), marker, messageEntry('$3')]),
      {
        thread: null,
        marker: { boundary: '$2', fading: true },
      },
    );

    expect(rows.map((r) => (r.kind === 'new' ? `new:${r.fading}` : r.key))).toEqual([
      'msg-$1',
      'new:true',
      'msg-$2',
      'msg-$3',
    ]);
  });

  it('should draw no divider when none is shown', () => {
    const rows = planTimeline(timelineOf([messageEntry('$1'), marker, messageEntry('$2')]), {
      thread: null,
      marker: null,
    });

    expect(rows.some((r) => r.kind === 'new')).toBe(false);
  });
});
