import type { Notification } from '@better-matrix/matrix-native/types';

import { ADA, roomSummary, summary } from '../../test/fixtures';
import { apply, initialState } from '../../state/reducer';
import {
  alreadyUp,
  genericIn,
  contentOf,
  conversationsRead,
  firstWithin,
  inTurns,
  responseKey,
  MESSAGE_CATEGORY,
  messageBody,
  messageNotificationOf,
  pushContentOf,
  replyOf,
  replyTargetOf,
  ringingOfPush,
  shouldPresent,
  SyncAlerts,
  tapRoute,
  targetOf,
  THREAD_ACTION,
  THREAD_MESSAGE_CATEGORY,
  REPLY_ACTION,
} from '../notificationRules';

function notification(change: Partial<Notification> = {}): Notification {
  return {
    account: ADA,
    room_id: '!r',
    room_name: 'Team',
    one_to_one: false,
    event_id: '$e',
    sender_name: 'Grace',
    sender_id: '@grace:example.org',
    sender_avatar: null,
    kind: 'Text',
    body: 'hi',
    thread_root: null,
    sent_ms: 0,
    ...change,
  };
}

describe('shouldPresent', () => {
  it('a notification for the room on screen should stay quiet while the app is in front', () => {
    expect(shouldPresent(true, true)).toBe(false);
  });

  it('a notification for another room should show while the app is in front', () => {
    expect(shouldPresent(true, false)).toBe(true);
  });

  it('a notification should show while the app is in the background', () => {
    expect(shouldPresent(false, true)).toBe(true);
  });
});

describe('SyncAlerts', () => {
  it('opening the phone should alert only for live messages when sync catches up', () => {
    const alerts = new SyncAlerts(false, 1_000);
    alerts.appStateChanged('background', 2_000);
    alerts.appStateChanged('inactive', 5_000);
    alerts.appStateChanged('active', 5_100);

    expect([2_500, 4_999, 5_000].filter((sent) => alerts.shouldPost(sent, false))).toEqual([5_000]);
  });

  it('a first foreground after a screenless launch should skip the intervening messages', () => {
    const alerts = new SyncAlerts(true, 1_000);
    alerts.appStateChanged('active', 5_000);
    expect(alerts.shouldPost(4_999, false)).toBe(false);
  });

  it('an old message should still fill in a provisional push silently', () => {
    const alerts = new SyncAlerts(false, 1_000);
    expect(alerts.shouldPost(999, true)).toBe(true);
  });

  it('a message with no known timestamp should still notify', () => {
    const alerts = new SyncAlerts(false, 1_000);
    expect(alerts.shouldPost(0, false)).toBe(true);
  });

  it('a cold launch should leave older messages quiet', () => {
    const alerts = new SyncAlerts(false, 1_000);
    expect(alerts.shouldPost(999, false)).toBe(false);
  });

  it('a live message should notify while the phone still runs in the background', () => {
    const alerts = new SyncAlerts(false, 1_000);
    alerts.appStateChanged('background', 2_000);
    expect(alerts.shouldPost(2_100, false)).toBe(true);
  });

  it('a brief interruption in the foreground should keep a live message eligible', () => {
    const alerts = new SyncAlerts(false, 1_000);
    alerts.appStateChanged('inactive', 2_000);
    alerts.appStateChanged('active', 3_000);
    expect(alerts.shouldPost(2_500, false)).toBe(true);
  });
});

describe('contentOf', () => {
  it('a notification should be titled by its room and name its sender', () => {
    const content = contentOf(notification());
    expect([content.title, content.body]).toEqual(['Team', 'Grace: hi']);
  });

  it('a direct chat named after the sender should not repeat the name', () => {
    expect(contentOf(notification({ room_name: 'Grace' })).body).toBe('hi');
  });

  it('a one-to-one chat should use the sender instead of the computed room name', () => {
    const content = contentOf(notification({ room_name: 'Grace, Ada', one_to_one: true }));
    expect([content.title, content.body]).toEqual(['Grace', 'hi']);
  });

  it('a notification should show the reordered sender name and retain its event target', () => {
    const raw = notification({ sender_name: 'Hopper, Grace' });
    const content = contentOf(raw, { kind: 'comma_swap' });
    expect(content.body).toBe('Grace, Hopper: hi');
    expect(content.data).toEqual(contentOf(raw).data);
  });

  it('the same event should notify once', () => {
    expect(contentOf(notification()).identifier).toBe(contentOf(notification()).identifier);
  });
});

describe('targetOf', () => {
  it('a tapped notification should lead to its room and event', () => {
    expect(targetOf(contentOf(notification()).data)).toEqual({
      account: ADA,
      roomId: '!r',
      eventId: '$e',
    });
  });

  it('a notification may mix the app and gateway field names', () => {
    expect(targetOf({ account: ADA, roomId: '!r', event_id: '$e' })).toEqual({
      account: ADA,
      roomId: '!r',
      eventId: '$e',
    });
  });

  it.each([null, [], 7, { account: ADA, room_id: 7, event_id: '$e' }])(
    'malformed notification data should lead nowhere: %j',
    (data) => {
      expect(targetOf(data)).toBeNull();
    },
  );

  it('a notification of another kind should lead nowhere', () => {
    expect(targetOf({ url: 'https://example.org' })).toBeNull();
  });
});

describe('pushContentOf', () => {
  it('a pushed message should read as the sync would show it', () => {
    expect(pushContentOf({ type: 'Message', data: notification() })).toEqual(
      contentOf(notification()),
    );
  });

  it('an unreadable push should say something generic in its room', () => {
    const shown = pushContentOf({
      type: 'Hidden',
      data: { account: ADA, room_id: '!r', room_name: 'Team', event_id: '$e' },
    });

    expect([shown?.title, shown?.body]).toEqual(['Team', 'New message']);
  });

  it('an unreadable push from an unknown room should be titled by the app', () => {
    const shown = pushContentOf({
      type: 'Hidden',
      data: { account: ADA, room_id: '!r', room_name: null, event_id: '$e' },
    });

    expect(shown?.title).toBe('Better Matrix');
  });

  it('an invite should name who invited', () => {
    const invite = {
      account: ADA,
      room_id: '!r',
      room_name: 'Team',
      event_id: '$e',
      sender_name: 'Grace',
    };

    expect(pushContentOf({ type: 'Invite', data: invite })?.body).toBe('Grace invited you');
  });

  it('a push that turned out to be nothing should show nothing', () => {
    expect(pushContentOf({ type: 'Nothing' })).toBeNull();
  });
});

describe('targetOf a push', () => {
  it('a tapped push should lead to its room and event', () => {
    expect(targetOf({ account: ADA, room_id: '!r', event_id: '$e', unread: 1 })).toEqual({
      account: ADA,
      roomId: '!r',
      eventId: '$e',
    });
  });
});

describe('tapRoute', () => {
  const target = { account: ADA, roomId: '!new:x', eventId: '$invite' };
  const signedIn = () => apply(initialState(), { type: 'AccountAdded', data: summary(ADA) });

  const listed = (invited: boolean) =>
    apply(signedIn(), {
      type: 'RoomsUpdated',
      data: {
        account: ADA,
        list: {
          rooms: invited ? [] : [roomSummary('!new:x')],
          spaces: [],
          invitations: invited
            ? [
                {
                  room_id: '!new:x',
                  name: 'New',
                  topic: null,
                  avatar: null,
                  space: false,
                  kind: 'Group',
                  inviter: null,
                  stranger: false,
                },
              ]
            : [],
        },
      },
    });

  it('a tapped invitation should open its sheet', () => {
    expect(tapRoute(listed(true), target)).toBe('invitation');
  });

  it('a tapped message should open its room', () => {
    expect(tapRoute(listed(false), target)).toBe('room');
  });

  it('a tap before the room list is in should wait', () => {
    expect(tapRoute(signedIn(), target)).toBe('wait');
  });

  it('a tap the cached room list knows nothing about should wait for sync', () => {
    const cached = apply(signedIn(), {
      type: 'RoomsUpdated',
      data: { account: ADA, list: { rooms: [roomSummary('!old:x')], spaces: [], invitations: [] } },
    });

    expect(tapRoute(cached, target)).toBe('wait');
  });

  it('a tap that waited out sync should open the room', () => {
    expect(tapRoute(signedIn(), target, true)).toBe('room');
  });
});

describe('messageBody', () => {
  it('an image in a one-to-one chat should say it was sent rather than its file name', () => {
    expect(messageBody(notification({ kind: 'Image', body: '', one_to_one: true }))).toBe(
      'Sent an image',
    );
  });

  it('an image in a group should name who sent it', () => {
    expect(messageBody(notification({ kind: 'Image', body: '' }))).toBe('Grace sent an image');
  });

  it('a captioned image should show its caption', () => {
    expect(messageBody(notification({ kind: 'Image', body: 'the view' }))).toBe('Grace: the view');
  });

  it('a voice memo should be called one', () => {
    expect(messageBody(notification({ kind: 'Voice', body: '', one_to_one: true }))).toBe(
      'Sent a voice memo',
    );
  });

  it('an emote should follow the senders name', () => {
    expect(messageBody(notification({ kind: 'Emote', body: 'waves' }))).toBe('Grace waves');
  });

  it('a poll should say its question', () => {
    expect(messageBody(notification({ kind: 'Poll', body: 'Lunch?' }))).toBe(
      'Grace started a poll: Lunch?',
    );
  });
});

describe('categories', () => {
  it('a message should offer a reply and a reply in thread', () => {
    expect(contentOf(notification()).category).toBe(MESSAGE_CATEGORY);
  });

  it('a message in a thread should offer only a reply into it', () => {
    const content = contentOf(notification({ thread_root: '$root' }));
    expect([content.category, content.data.threadRoot]).toEqual([THREAD_MESSAGE_CATEGORY, '$root']);
  });
});

describe('replyOf', () => {
  const data = { account: ADA, roomId: '!r', eventId: '$e', threadRoot: null };

  it('a reply should answer in the conversation', () => {
    expect(replyOf(replyTargetOf(data), REPLY_ACTION)).toEqual({
      account: ADA,
      roomId: '!r',
      threadRoot: null,
    });
  });

  it('a reply to a message in a thread should answer in that thread', () => {
    expect(replyOf(replyTargetOf({ ...data, threadRoot: '$root' }), REPLY_ACTION)?.threadRoot).toBe(
      '$root',
    );
  });

  it('a reply in thread should start a thread on the message', () => {
    expect(replyOf(replyTargetOf(data), THREAD_ACTION)?.threadRoot).toBe('$e');
  });

  it('a pushs data as the extension kept it should be read too', () => {
    const push = { account: ADA, room_id: '!r', event_id: '$e', thread_root: '$root' };
    expect(replyOf(replyTargetOf(push), REPLY_ACTION)).toEqual({
      account: ADA,
      roomId: '!r',
      threadRoot: '$root',
    });
  });

  it('a tap should not count as a reply', () => {
    expect(replyOf(replyTargetOf(data), 'expo.modules.notifications.actions.DEFAULT')).toBeNull();
  });
});

describe('messageNotificationOf', () => {
  it('a conversation notification should carry the picture and only the words', () => {
    const shown = messageNotificationOf(notification(), '/data/p', undefined, 5);
    expect([shown.body, shown.picture, shown.group, shown.conversation]).toEqual([
      'hi',
      '/data/p',
      'Team',
      `${ADA}|!r`,
    ]);
  });

  it('a one-to-one conversation should have no group name', () => {
    expect(messageNotificationOf(notification({ one_to_one: true }), null).group).toBeNull();
  });

  it('a message read late should still take its place at the time it was sent', () => {
    const late = messageNotificationOf(notification({ sent_ms: 1_000 }), null, undefined, 9_000);
    expect(late.timestampMs).toBe(1_000);
  });

  it('a message whose sending time is unknown should take its place now', () => {
    const unknown = messageNotificationOf(notification({ sent_ms: 0 }), null, undefined, 9_000);
    expect(unknown.timestampMs).toBe(9_000);
  });
});

describe('ringingOfPush', () => {
  it('a ringing push should ring until it lapses, with its caller', () => {
    const ring = ringingOfPush(
      {
        account: ADA,
        room_id: '!r',
        room_name: 'Grace',
        event_id: '$e',
        caller: { id: '@grace:example.org', name: 'Grace', avatar: null },
        video: true,
        until_ms: 31_000,
        call_id: null,
      },
      null,
    );

    expect([ring.id, ring.callerName, ring.video, ring.untilMs]).toEqual([
      `${ADA}|!r`,
      'Grace',
      true,
      31_000,
    ]);
  });
});

describe('inTurns', () => {
  it('a later message should post after an earlier one still waiting for its picture', async () => {
    const posted: string[] = [];
    const turn = inTurns();
    let picture: (path: string) => void = () => undefined;

    const first = turn('a|!r', new Promise<string>((resolve) => (picture = resolve)), (p) => {
      posted.push(`first ${p}`);
    });

    const second = turn('a|!r', Promise.resolve('none'), (p) => {
      posted.push(`second ${p}`);
    });

    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(posted).toEqual([]);
    picture('face');
    await Promise.all([first, second]);
    expect(posted).toEqual(['first face', 'second none']);
  });

  it('another conversation should not wait for it', async () => {
    const posted: string[] = [];
    const turn = inTurns();
    void turn('a|!r', new Promise<string>(() => undefined), () => {
      posted.push('stuck');
    });

    await turn('a|!other', Promise.resolve('none'), () => {
      posted.push('other');
    });
    expect(posted).toEqual(['other']);
  });
});

describe('firstWithin', () => {
  const reply = {
    actionIdentifier: 'reply',
    userText: 'on my way',
    notification: { date: 1000, request: { identifier: 'n1' } },
  };

  it('one reply handed over twice at once should act once', () => {
    const first = firstWithin(10_000);
    expect(first(responseKey(reply), 0)).toBe(true);
    expect(first(responseKey(reply), 5)).toBe(false);
  });

  it('the same reply typed again later should go again', () => {
    const first = firstWithin(10_000);
    first(responseKey(reply), 0);
    expect(first(responseKey(reply), 10_000)).toBe(true);
  });

  it('another reply to the same notification should go', () => {
    const first = firstWithin(10_000);
    first(responseKey(reply), 0);
    expect(first(responseKey({ ...reply, userText: 'running late' }), 1)).toBe(true);
  });
});

describe('conversationsRead', () => {
  function accounts(unread: number) {
    let state = apply(initialState(), { type: 'AccountAdded', data: summary(ADA) });
    state = apply(state, {
      type: 'RoomsUpdated',
      data: {
        account: ADA,
        list: { rooms: [{ ...roomSummary('!r'), unread }], spaces: [], invitations: [] },
      },
    });

    return state.accounts;
  }

  it('a room read should take its conversation down', () => {
    expect(conversationsRead(accounts(2), accounts(0))).toEqual([`${ADA}|!r`]);
  });

  it('a room still unread should keep it', () => {
    expect(conversationsRead(accounts(2), accounts(1))).toEqual([]);
  });
});

describe('alreadyUp', () => {
  const ours = { account: ADA, roomId: '!r', eventId: '$e' };
  // The iOS extension's: the push's own identifier and data.
  const pushed = { account: ADA, room_id: '!r', event_id: '$e' };

  it('nothing up for the message should leave it to show', () => {
    const other = { identifier: 'other', data: { ...ours, eventId: '$o' } };
    expect(alreadyUp([other], ADA, '$e')).toBeNull();
  });

  it('a message the extension showed in full should not show again', () => {
    const full = { identifier: 'apns-1', data: pushed };
    expect(alreadyUp([full], ADA, '$e')).toEqual({ type: 'full' });
  });

  it("the extension's generic notification should give way to the full one", () => {
    const generic = { identifier: 'apns-1', data: { ...pushed, provisional: '1' } };
    expect(alreadyUp([generic], ADA, '$e')).toEqual({
      type: 'provisional',
      identifier: 'apns-1',
    });
  });

  it("the app's own generic notification should give way to the full one", () => {
    const generic = { identifier: `${ADA}|$e`, data: { ...ours, provisional: true } };
    expect(alreadyUp([generic], ADA, '$e')).toEqual({
      type: 'provisional',
      identifier: `${ADA}|$e`,
    });
  });

  it("another account's notification of the same event should not count", () => {
    const theirs = { identifier: 'apns-1', data: { ...pushed, account: '@b:x' } };
    expect(alreadyUp([theirs], ADA, '$e')).toBeNull();
  });
});

describe('genericIn', () => {
  const generic = (account: string, roomId: string, identifier: string) => ({
    identifier,
    data: { account, roomId, eventId: '$e', provisional: true },
  });

  it('a room read should take its generic notifications down with it', () => {
    const shown = [generic(ADA, '!r', 'a'), generic(ADA, '!other', 'b')];
    expect(genericIn(shown, [`${ADA}|!r`])).toEqual(['a']);
  });

  it("a reply's Not sent notification should stay, its words the only copy", () => {
    const notSent = { identifier: 'n', data: { account: ADA, roomId: '!r', eventId: '' } };
    expect(genericIn([notSent], [`${ADA}|!r`])).toEqual([]);
  });
});
