// What a system notification for `Event::Notification` says and when it shows. These rules
// run without the native module (notifications.ts presents what they decide).

import type { AppStateStatus } from 'react-native';
import { z } from 'zod';
import type {
  AccountId,
  IncomingCall,
  Notification,
  NotificationKind,
  PushCall,
  PushContent,
} from '@better-matrix/matrix-native/types';

import type {
  ActionLabels,
  MessageNotification,
  RingingCall,
} from '../../modules/system-notifications';
import { type Key, t } from '../i18n';
import { AS_SET, type NameFormat, personName } from '../state/names';
import type { AccountData, State } from '../state/types';

/** Whether to show a notification: not while its room is on screen in the foreground. */
export function shouldPresent(foreground: boolean, roomOnScreen: boolean): boolean {
  return !(foreground && roomOnScreen);
}

/** The engine survives suspension. Only messages sent since launch or resume can raise an alert. */
export class SyncAlerts {
  constructor(
    private awaitingForeground: boolean,
    private liveSince = Date.now(),
  ) {}

  appStateChanged(state: AppStateStatus, now = Date.now()): void {
    if (state === 'background') this.awaitingForeground = true;
    else if (this.awaitingForeground && (state === 'active' || state === 'inactive')) {
      this.liveSince = now;
      this.awaitingForeground = false;
    }
  }

  /** A generic push already alerted. Its silent replacement is useful even for an old message. */
  shouldPost(sentMs: number, quiet: boolean): boolean {
    return quiet || !(sentMs > 0 && sentMs < this.liveSince);
  }
}

/** Where a tapped notification leads, kept in its data. */
export interface NotificationTarget {
  account: AccountId;
  roomId: string;
  eventId: string;
}

/** The category of a message the user can answer from its notification: Reply, Reply in thread. */
export const MESSAGE_CATEGORY = 'message';

/** The category of a message already in a thread: Reply only, which answers in the thread. */
export const THREAD_MESSAGE_CATEGORY = 'message-in-thread';

/** The identifiers of the categories' actions (expo-notifications' `actionIdentifier`). */
export const REPLY_ACTION = 'reply';

export const THREAD_ACTION = 'thread';

export interface NotificationContent {
  /** One notification per event, so a repeat replaces it. */
  identifier: string;
  title: string;
  body: string;
  /** Groups a room's notifications (iOS thread, Android tag). */
  thread: string;
  /** Whose actions it offers (`MESSAGE_CATEGORY`, …); none for invitations and the like. */
  category?: string;
  data: {
    account: string;
    roomId: string;
    eventId: string;
    threadRoot?: string | null;
    /** A generic "New message" for a message a push couldn't read (`alreadyUp`). */
    provisional?: boolean;
    /** It replaces a generic one already alerted for: listed, without a banner or sound. */
    quiet?: boolean;
  };
}

/** What media says, in a one-to-one chat and in a group (`{{sender}}`), by kind. */
const KIND_WORDS: Partial<Record<NotificationKind, { alone: Key; by: Key }>> = {
  Image: { alone: 'notify.kind.image', by: 'notify.kind_by.image' },
  Video: { alone: 'notify.kind.video', by: 'notify.kind_by.video' },
  Audio: { alone: 'notify.kind.audio', by: 'notify.kind_by.audio' },
  Voice: { alone: 'notify.kind.voice', by: 'notify.kind_by.voice' },
  File: { alone: 'notify.kind.file', by: 'notify.kind_by.file' },
  Sticker: { alone: 'notify.kind.sticker', by: 'notify.kind_by.sticker' },
  Location: { alone: 'notify.kind.location', by: 'notify.kind_by.location' },
  Poll: { alone: 'notify.kind.poll', by: 'notify.kind_by.poll' },
};

/** Whether a notification is in a group: it then names its sender in the body. */
function inGroup(n: Notification): boolean {
  return !(n.one_to_one || n.sender_name === n.room_name);
}

/**
 * What a message's notification says, as the desktop and the iOS extension word it: the text
 * (after the sender in a group), an emote after the sender's name, and media by its kind
 * ("Sent an image", "Grace sent an image") rather than its file's name, unless it has a caption.
 */
export function messageBody(n: Notification, format: NameFormat = AS_SET): string {
  const sender = personName(n.sender_name, format);
  const group = inGroup(n);
  const kind = n.kind;
  const asText = () => (group ? t('overview.preview', { sender, body: n.body }) : n.body);

  if (kind === 'Emote') return t('notify.emote', { sender, body: n.body });

  const words = KIND_WORDS[kind];

  // Text, and media whose caption says more than its kind.
  if (!words || (kind !== 'Poll' && n.body.trim() !== '')) return asText();

  return t(group ? words.by : words.alone, { sender, body: n.body });
}

/**
 * A one-to-one direct chat names its sender. Group conversations use the room and sender.
 */
export function contentOf(n: Notification, format: NameFormat = AS_SET): NotificationContent {
  const sender = personName(n.sender_name, format);
  const threadRoot = n.thread_root;

  return {
    identifier: `${n.account}|${n.event_id}`,
    title: n.one_to_one ? sender : n.room_name,
    body: messageBody(n, format),
    thread: `${n.account}|${n.room_id}`,
    category: threadRoot ? THREAD_MESSAGE_CATEGORY : MESSAGE_CATEGORY,
    data: { account: n.account, roomId: n.room_id, eventId: n.event_id, threadRoot },
  };
}

/** The conversation a room's notifications join on Android: one per room and account. */
export function conversationOf(account: AccountId, roomId: string): string {
  return `${account}|${roomId}`;
}

/**
 * Whether each key is new, forgetting it after `windowMs`: one notification response heard twice
 * at once (expo-notifications' saved copy, read at start, and its event) acts once, while the
 * same reply typed again later still goes.
 */
export function firstWithin(windowMs: number): (key: string, now?: number) => boolean {
  const heard = new Map<string, number>();

  return (key, now = Date.now()) => {
    for (const [old, at] of heard) if (now - at >= windowMs) heard.delete(old);

    if (heard.has(key)) return false;
    heard.set(key, now);

    return true;
  };
}

/** One notification response, as `firstWithin` tells them apart. */
export function responseKey(response: {
  actionIdentifier: string;
  userText?: string;
  notification: { date: number; request: { identifier: string } };
}): string {
  const { notification } = response;

  return [
    notification.request.identifier,
    notification.date,
    response.actionIdentifier,
    response.userText ?? '',
  ].join('|');
}

/** Work run in turns per key: see `inTurns`. */
export type InTurns = <T>(
  key: string,
  ready: Promise<T>,
  then: (value: T) => void | Promise<void>,
) => Promise<void>;

/**
 * Runs work in turns per key, in the order asked: each `then` gets its `ready` value once the
 * key's earlier turns ran, so a slow wait (a sender's picture) never lets a later message post
 * first and take over its conversation's reply and tap.
 */
export function inTurns(): InTurns {
  const last = new Map<string, Promise<void>>();

  return (key, ready, then) => {
    const before = last.get(key) ?? Promise.resolve();
    const turn = before.then(() => ready).then(then);
    const settled = turn.catch(() => undefined);
    last.set(key, settled);
    void settled.then(() => {
      if (last.get(key) === settled) last.delete(key);
    });

    return turn;
  };
}

/** A message as Android's conversation notification shows it, with the sender's `picture`. */
export function messageNotificationOf(
  n: Notification,
  picture: string | null,
  format: NameFormat = AS_SET,
  now: number = Date.now(),
): MessageNotification {
  return {
    identifier: `${n.account}|${n.event_id}`,
    conversation: conversationOf(n.account, n.room_id),
    account: n.account,
    roomId: n.room_id,
    eventId: n.event_id,
    threadRoot: n.thread_root,
    group: n.one_to_one ? null : n.room_name,
    senderId: n.sender_id,
    senderName: personName(n.sender_name, format),
    // In its conversation the sender stands beside the message: only the words.
    body: messageBody({ ...n, one_to_one: true }, format),
    picture,
    // When it was sent, so a message read late still takes its place in its conversation.
    timestampMs: n.sent_ms > 0 ? n.sent_ms : now,
  };
}

/**
 * The conversations read since `before` (each room whose unread count fell to none): their
 * notifications go, so the next message doesn't bring the read ones back.
 */
export function conversationsRead(
  before: readonly AccountData[],
  after: readonly AccountData[],
): string[] {
  const unread = new Set(
    before.flatMap((a) =>
      a.rooms
        .filter((room) => room.unread > 0)
        .map((room) => conversationOf(a.summary.id, room.room_id)),
    ),
  );

  return after.flatMap((a) =>
    a.rooms
      .filter((room) => room.unread === 0)
      .map((room) => conversationOf(a.summary.id, room.room_id))
      .filter((conversation) => unread.has(conversation)),
  );
}

/** The ID a ring goes by on the system's call screen: one per room and account. */
export function ringId(account: AccountId, roomId: string): string {
  return `${account}|${roomId}`;
}

/** A ring the running engine heard, for the system's call screen. */
export function ringingOf(
  ring: IncomingCall,
  picture: string | null,
  format: NameFormat = AS_SET,
  silent = false,
  now: number = Date.now(),
): RingingCall {
  return {
    id: ringId(ring.account, ring.room_id),
    account: ring.account,
    roomId: ring.room_id,
    callerId: ring.caller.id,
    callerName: personName(ring.caller.name, format),
    picture,
    video: ring.video,
    // The engine keeps the ring's own lapse; the screen only needs to outlast it.
    untilMs: now + RING_SCREEN_MS,
    callId: null,
    silent,
  };
}

/** How long the system's call screen waits for a ring the engine heard: it ends it sooner. */
const RING_SCREEN_MS = 120_000;

/** A ring a push turned out to be, for the system's call screen. */
export function ringingOfPush(
  call: PushCall,
  picture: string | null,
  format: NameFormat = AS_SET,
  silent = false,
): RingingCall {
  return {
    id: ringId(call.account, call.room_id),
    account: call.account,
    roomId: call.room_id,
    callerId: call.caller.id,
    callerName: personName(call.caller.name, format),
    picture,
    video: call.video,
    untilMs: call.until_ms,
    callId: call.call_id,
    silent,
  };
}

/** The words notification buttons and channels use, in the app's language. */
export function actionLabels(): ActionLabels {
  return {
    reply: t('notify.reply'),
    replyInThread: t('notify.reply_thread'),
    placeholder: t('notify.reply_placeholder'),
    send: t('notify.send'),
    answer: t('call.answer'),
    answerVideo: t('call.answer_video'),
    decline: t('call.decline'),
    incomingCall: t('call.incoming'),
    incomingVideoCall: t('call.incoming_video'),
    you: t('overview.you'),
    callsChannel: t('mobile.shell.channel_calls'),
    silentCallsChannel: t('mobile.shell.channel_calls_silent'),
    messagesChannel: t('mobile.shell.channel_messages'),
  };
}

/**
 * The notification for what a push turned out to be (engine/push.ts): a message as the sync's,
 * an invite, or a generic text in its room when the event can't be read. Null for nothing.
 */
export function pushContentOf(
  content: PushContent,
  format: NameFormat = AS_SET,
): NotificationContent | null {
  switch (content.type) {
    case 'Message':
      return contentOf(content.data, format);
    case 'Invite': {
      const { account, room_id, room_name, event_id, sender_name } = content.data;

      return {
        identifier: `${account}|${event_id}`,
        title: room_name,
        body: t('mobile.push.invite', { sender: personName(sender_name, format) }),
        thread: `${account}|${room_id}`,
        data: { account, roomId: room_id, eventId: event_id },
      };
    }

    case 'Hidden': {
      const { account, room_id, room_name, event_id } = content.data;

      return {
        identifier: `${account}|${event_id}`,
        title: room_name ?? t('app.name'),
        body: t('mobile.push.new_message'),
        thread: `${account}|${room_id}`,
        data: { account, roomId: room_id, eventId: event_id, provisional: true },
      };
    }

    case 'Call': {
      // Only without the system's call screen (a build without it): a plain notification.
      const { account, room_id, event_id, caller, video } = content.data;

      return {
        identifier: `${account}|${event_id}`,
        title: personName(caller.name, format),
        body: t(video ? 'call.incoming_video' : 'call.incoming'),
        thread: `${account}|${room_id}`,
        data: { account, roomId: room_id, eventId: event_id },
      };
    }

    case 'Nothing':
      return null;
  }
}

/** Where a reply from a notification goes, read from its data (the app's own, or a push's). */
export interface ReplyTarget {
  account: AccountId;
  roomId: string;
  eventId: string;
  /** The thread the message is in. */
  threadRoot: string | null;
}

/**
 * The conversation a notification's data names, and the thread its message is in: the app's own
 * (`roomId`, `eventId`, `threadRoot`), or a push's as the extension kept it (`room_id`,
 * `event_id`, `thread_root`). Null for data that isn't ours.
 */
export const replyTargetOf = z
  .object({
    account: z.string(),
    roomId: z.string().optional(),
    room_id: z.string().optional(),
    eventId: z.string().optional(),
    event_id: z.string().optional(),
    threadRoot: z.string().nullish(),
    thread_root: z.string().nullish(),
  })
  .transform((fields) => ({
    account: fields.account,
    roomId: fields.roomId ?? fields.room_id,
    eventId: fields.eventId ?? fields.event_id,
    threadRoot: fields.threadRoot ?? fields.thread_root ?? null,
  }))
  .pipe(
    z.object({
      account: z.string(),
      roomId: z.string(),
      eventId: z.string(),
      threadRoot: z.string().nullable(),
    }),
  )
  .nullable()
  .catch(null).parse;

/** A notification up in the system's list: its identifier and its data. */
export interface Presented {
  identifier: string;
  data: unknown;
}

/**
 * What is up already for a message: its notification in full (it isn't shown again), a
 * generic "New message" a push posted when it couldn't read it (marked `provisional`, by the
 * app or the iOS extension; the full one replaces it without alerting again), or nothing.
 */
export type AlreadyUp = { type: 'full' } | { type: 'provisional'; identifier: string } | null;

const provisionalMark = z.object({ provisional: z.union([z.literal(true), z.literal('1')]) });

export function alreadyUp(
  presented: readonly Presented[],
  account: AccountId,
  eventId: string,
): AlreadyUp {
  const shown = presented.filter((p) => {
    const target = replyTargetOf(p.data);

    return (
      p.identifier === `${account}|${eventId}` ||
      (target?.account === account && target.eventId === eventId)
    );
  });

  const full = shown.find((p) => !provisionalMark.safeParse(p.data).success);

  if (full) return { type: 'full' };
  const generic = shown[0];

  return generic ? { type: 'provisional', identifier: generic.identifier } : null;
}

/**
 * The generic notifications (`provisional`) up for messages in `conversations`, just read: they
 * go with their conversation. Others stay, a "Not sent" reply's words among them.
 */
export function genericIn(
  presented: readonly Presented[],
  conversations: readonly string[],
): string[] {
  const read = new Set(conversations);

  return presented.flatMap((p) => {
    const target = replyTargetOf(p.data);
    const generic = provisionalMark.safeParse(p.data).success;

    return target && generic && read.has(conversationOf(target.account, target.roomId))
      ? [p.identifier]
      : [];
  });
}

/**
 * Where a reply typed into the notification of `target` goes: `REPLY_ACTION` answers in the
 * conversation, or in the message's thread when it is in one; `THREAD_ACTION` answers in a
 * thread on the message. Null for any other action, or no target.
 */
export function replyOf(
  target: ReplyTarget | null,
  actionIdentifier: string,
): { account: AccountId; roomId: string; threadRoot: string | null } | null {
  if (!target || (actionIdentifier !== REPLY_ACTION && actionIdentifier !== THREAD_ACTION)) {
    return null;
  }

  const threadRoot =
    actionIdentifier === THREAD_ACTION ? (target.threadRoot ?? target.eventId) : target.threadRoot;

  return { account: target.account, roomId: target.roomId, threadRoot };
}

/**
 * The room a tapped notification opens, if its data is one of ours: the app's own
 * (`roomId`, `eventId`), or a push's as the gateway sent it (`room_id`, `event_id`, which iOS
 * keeps when the Notification Service Extension rewrote the text).
 */
export const targetOf = z
  .object({
    account: z.string(),
    roomId: z.json().optional(),
    room_id: z.json().optional(),
    eventId: z.json().optional(),
    event_id: z.json().optional(),
  })
  .transform((fields) => ({
    account: fields.account,
    roomId: fields.roomId ?? fields.room_id,
    eventId: fields.eventId ?? fields.event_id,
  }))
  .pipe(z.object({ account: z.string(), roomId: z.string(), eventId: z.string() }))
  .nullable()
  .catch(null).parse;

/**
 * Where a tapped notification goes: the invitation's sheet when it is about a pending invitation
 * (an invited room isn't a conversation yet), the room when the account has joined it. `wait`
 * while the account's lists know neither: the room list from before the first sync may not have
 * a room joined or an invitation received while the app was closed. Once `waitedOut`, the room.
 */
export function tapRoute(
  state: State,
  target: NotificationTarget,
  waitedOut = false,
): 'wait' | 'invitation' | 'room' {
  const account = state.accounts.find((a) => a.summary.id === target.account);

  if (account?.invitations.some((invite) => invite.room_id === target.roomId)) return 'invitation';

  const joined =
    account?.rooms.some((room) => room.room_id === target.roomId) ||
    account?.spaces.some((space) => space.room_id === target.roomId);

  return joined || waitedOut ? 'room' : 'wait';
}
