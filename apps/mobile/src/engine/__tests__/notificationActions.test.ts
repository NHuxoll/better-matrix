import { detachedEngine } from '@better-matrix/matrix-native/client';

import { Store } from '../../state/store';
import { ADA, roomSummary, summary } from '../../test/fixtures';
import { act, pushActionOf, replyCommand, replyShown, WAIT_MS } from '../notificationActions';

/** Finishes the last command sent: `null` for success, else its error. */
function finish(
  engine: ReturnType<typeof detachedEngine>['engine'],
  sent: ReturnType<typeof detachedEngine>['sent'],
  error: string | null,
) {
  const last = sent.at(-1);

  if (!last) throw new Error('nothing was sent');
  engine.emit({
    type: 'Finished',
    data: { request: last.request, result: error === null ? { Ok: null } : { Err: error } },
  });
}

const tick = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

/** The account restored and its room list synced, with `rooms` in it. */
function signIn(engine: ReturnType<typeof detachedEngine>['engine'], rooms = ['!r']) {
  engine.emit({ type: 'AccountAdded', data: summary(ADA) });
  engine.emit({
    type: 'RoomsUpdated',
    data: {
      account: ADA,
      list: { rooms: rooms.map((room) => roomSummary(room)), spaces: [], invitations: [] },
    },
  });
}

function setup() {
  const { engine, sent } = detachedEngine();
  const store = new Store(engine);
  const ended: string[] = [];
  const replies: string[] = [];

  const surfaces = {
    open: () => undefined,
    endCall: (id: string) => ended.push(id),
    answerDropped: () => undefined,
    showReply: (room: { account: string; roomId: string }, text: string) => {
      replies.push(`${room.account}|${room.roomId}: ${text}`);
    },
  };

  const commands = () => sent.map((s) => s.command.type);

  return { engine, sent, store, ended, replies, surfaces, commands };
}

describe('replyShown', () => {
  it('a sent reply should show its spoiler hidden, as the room sees it', () => {
    expect(replyShown('he ||dies|| sadly', true)).toBe('he [Spoiler] sadly');
  });

  it("a reply that didn't go should keep its words as typed", () => {
    expect(replyShown('he ||dies|| sadly', false)).toContain('he ||dies|| sadly');
  });
});

describe('replyCommand', () => {
  it('a reply should send its words into the conversation', () => {
    const command = replyCommand(ADA, '!r', null, ' on my way ');
    expect(command).toEqual({
      type: 'Send',
      data: {
        account: ADA,
        key: { room_id: '!r', thread: null },
        reply_to: null,
        message: {
          type: 'Text',
          data: { body: 'on my way', html: null, mentions: { user_ids: [], room: false } },
        },
      },
    });
  });

  it('a reply in a thread should go into the thread', () => {
    const command = replyCommand(ADA, '!r', '$root', 'yes');
    expect(command?.type === 'Send' ? command.data.key.thread : null).toBe('$root');
  });

  it('a reply of only spaces should send nothing', () => {
    expect(replyCommand(ADA, '!r', null, '   ')).toBeNull();
  });
});

describe('pushActionOf', () => {
  it('a reply should be sendable without the engine', () => {
    expect(
      pushActionOf({
        type: 'reply',
        account: ADA,
        roomId: '!r',
        threadRoot: '$t',
        text: 'ok',
        identifier: '',
      }),
    ).toEqual({
      type: 'Reply',
      data: {
        account: ADA,
        room_id: '!r',
        thread_root: '$t',
        body: 'ok',
        html: null,
        transaction_id: null,
      },
    });
  });

  it("a reply's spoiler should stay out of its plain body", () => {
    const reply = pushActionOf({
      type: 'reply',
      account: ADA,
      roomId: '!r',
      threadRoot: null,
      text: 'he ||dies|| sadly',
      identifier: '',
    });

    const sent = reply?.type === 'Reply' ? reply.data : null;
    expect(sent?.body).toBe('he [Spoiler] sadly');
    expect(sent?.html).toContain('dies');
  });

  it('a reply handed over twice should keep its transaction', () => {
    const reply = pushActionOf({
      type: 'reply',
      account: ADA,
      roomId: '!r',
      threadRoot: null,
      text: 'ok',
      identifier: '',
      transactionId: 'reply-1',
    });

    expect(reply?.type === 'Reply' ? reply.data.transaction_id : null).toBe('reply-1');
  });

  it('declining an invite should reject its call', () => {
    expect(pushActionOf({ type: 'decline', account: ADA, roomId: '!r', callId: 'c1' })).toEqual({
      type: 'Decline',
      data: { account: ADA, room_id: '!r', call_id: 'c1' },
    });
  });

  it('answering should need the app', () => {
    expect(pushActionOf({ type: 'answer', account: ADA, roomId: '!r', video: false })).toBeNull();
  });
});

describe('act', () => {
  afterEach(() => {
    jest.useRealTimers();
  });

  it('an answer whose ring never comes should take the call screen down', async () => {
    jest.useFakeTimers();
    const { store, ended, surfaces, commands } = setup();
    const done = act(store, { type: 'answer', account: ADA, roomId: '!r', video: false }, surfaces);
    jest.advanceTimersByTime(WAIT_MS);
    await done;
    expect(ended).toEqual([`${ADA}|!r`]);
    expect(commands()).toEqual([]);
  });

  it('hanging up before the answer reached its ring should decline it once it comes', async () => {
    const { engine, store, ended, surfaces, commands } = setup();
    const answering = { type: 'answer' as const, account: ADA, roomId: '!r', video: false };

    const answer = act(store, answering, surfaces);

    await act(store, { type: 'hangUp', account: ADA, roomId: '!r' }, surfaces);
    expect(commands()).toEqual([]);
    engine.emit({
      type: 'IncomingCall',
      data: {
        account: ADA,
        room_id: '!r',
        caller: { id: '@g:x', name: 'Grace', avatar: null },
        video: false,
        via: 'Rtc',
      },
    });
    await answer;
    expect(commands()).toEqual(['DeclineCall']);
    // The call screen keeps its memory of the ring: the engine hearing it doesn't ring again.
    expect(ended).toEqual([]);
  });

  it('a reply that launched the app should wait for its account to be restored', async () => {
    const { engine, sent, store, surfaces, commands } = setup();

    const action = {
      type: 'reply' as const,
      account: ADA,
      roomId: '!r',
      threadRoot: null,
      text: 'on my way',
      identifier: '',
    };

    const done = act(store, action, surfaces);
    await tick();
    expect(commands()).toEqual([]);
    signIn(engine);
    await tick();
    expect(commands()).toEqual(['Send']);
    finish(engine, sent, null);
    await done;
  });
});

describe('an answer from the call screen', () => {
  const answer = { type: 'answer' as const, account: ADA, roomId: '!r', video: false };

  const ring = {
    account: ADA,
    room_id: '!r',
    caller: { id: '@g:x', name: 'Grace', avatar: null },
    video: false,
    via: 'Rtc' as const,
  };

  const allowed = { microphone: true, camera: true };

  it('a hang-up while the microphone is asked for should decline instead of joining', async () => {
    const { engine, sent, store, ended, surfaces, commands } = setup();
    let grant: (permissions: typeof allowed) => void = () => undefined;

    const access = {
      prepare: () => undefined,
      known: () => null,
      ask: () => new Promise<typeof allowed>((resolve) => (grant = resolve)),
    };

    engine.emit({ type: 'IncomingCall', data: ring });
    const done = act(store, answer, surfaces, access);
    await tick();
    await act(store, { type: 'hangUp', account: ADA, roomId: '!r' }, surfaces);
    grant(allowed);
    await tick();
    finish(engine, sent, null);
    await done;
    expect(commands()).toEqual(['DeclineCall']);
    // Its End took the call screen down already.
    expect(ended).toEqual([]);
  });

  it('a hang-up as the ring comes, before the answer went out, should decline it', async () => {
    const { engine, sent, store, ended, surfaces, commands } = setup();
    const access = { prepare: () => undefined, known: () => allowed, ask: async () => allowed };
    engine.emit({ type: 'IncomingCall', data: ring });
    const done = act(store, answer, surfaces, access);
    const hangingUp = act(store, { type: 'hangUp', account: ADA, roomId: '!r' }, surfaces);
    await tick();
    finish(engine, sent, null);
    await Promise.all([done, hangingUp]);
    expect(commands()).toEqual(['DeclineCall']);
    expect(ended).toEqual([]);
  });

  it("the call screen's End after joining should leave only the call in its room", async () => {
    const { engine, sent, store, surfaces } = setup();
    const done = act(store, { type: 'hangUp', account: ADA, roomId: '!r' }, surfaces);
    finish(engine, sent, null);
    await done;
    expect(sent.map((s) => s.command)).toEqual([
      { type: 'HangUpIn', data: { account: ADA, room_id: '!r' } },
    ]);
  });

  it('an answer the engine refuses should take the call screen down', async () => {
    const { engine, sent, store, ended, surfaces } = setup();
    const access = { prepare: () => undefined, known: () => allowed, ask: async () => allowed };
    engine.emit({ type: 'IncomingCall', data: ring });
    const done = act(store, answer, surfaces, access);
    await tick();
    finish(engine, sent, 'no call');
    await done;
    expect(ended).toEqual([`${ADA}|!r`]);
  });
});

describe('a reply whose account is not signed back in', () => {
  const action = {
    type: 'reply' as const,
    account: ADA,
    roomId: '!r',
    threadRoot: null,
    text: 'on my way',
    identifier: '',
  };

  it('should say it was not sent once its account failed, and never go later', async () => {
    const { engine, store, replies, surfaces, commands } = setup();
    engine.emit({ type: 'Restoring', data: [ADA] });
    const done = act(store, action, surfaces);
    await tick();
    engine.emit({ type: 'AccountError', data: { account: ADA, error: 'offline' } });
    await done;
    signIn(engine);
    await tick();
    expect(replies).toEqual([`${ADA}|!r: Not sent: on my way`]);
    expect(commands()).toEqual([]);
  });

  it('should say at once it was not sent for an account not signed in at all', async () => {
    const { engine, store, replies, surfaces, commands } = setup();
    engine.emit({ type: 'Restoring', data: [] });
    await act(store, action, surfaces);
    expect(replies).toEqual([`${ADA}|!r: Not sent: on my way`]);
    expect(commands()).toEqual([]);
  });
});

describe('a reply to a room the first sync has not brought yet', () => {
  it('should wait for the room before it goes', async () => {
    const { engine, sent, store, surfaces, commands } = setup();

    const action = {
      type: 'reply' as const,
      account: ADA,
      roomId: '!new',
      threadRoot: null,
      text: 'hi',
      identifier: '',
    };

    signIn(engine, []);
    const done = act(store, action, surfaces);
    await tick();
    expect(commands()).toEqual([]);
    signIn(engine, ['!new']);
    await tick();
    expect(commands()).toEqual(['Send']);
    finish(engine, sent, null);
    await done;
  });
});

describe('a reply from a notification', () => {
  const action = {
    type: 'reply' as const,
    account: ADA,
    roomId: '!r',
    threadRoot: null,
    text: ' on my way ',
    identifier: '',
  };

  it('should join its conversation once it went', async () => {
    const { engine, sent, store, replies, surfaces } = setup();
    signIn(engine);
    const done = act(store, action, surfaces);
    await tick();
    finish(engine, sent, null);
    await done;
    expect(replies).toEqual([`${ADA}|!r: on my way`]);
  });

  it('one with a transaction of its own should go out under it', async () => {
    const { engine, sent, store, surfaces } = setup();
    signIn(engine);
    const done = act(store, { ...action, transactionId: 'reply-1' }, surfaces);
    await tick();
    finish(engine, sent, null);
    await done;
    expect(sent.map((s) => s.command)).toEqual([
      {
        type: 'ActOnPush',
        data: {
          type: 'Reply',
          data: {
            account: ADA,
            room_id: '!r',
            thread_root: null,
            body: 'on my way',
            html: null,
            transaction_id: 'reply-1',
          },
        },
      },
    ]);
  });

  it('should say so when it could not be sent', async () => {
    const { engine, sent, store, replies, surfaces } = setup();
    signIn(engine);
    const done = act(store, action, surfaces);
    await tick();
    finish(engine, sent, 'offline');
    await done;
    expect(replies).toEqual([`${ADA}|!r: Not sent: on my way`]);
  });
});
