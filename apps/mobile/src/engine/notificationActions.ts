// What the user does on a notification, carried out: answering or declining a call from the
// system's call screen, hanging up from it, and replying from a message's notification. Through
// the running engine when there is one; otherwise (Android's headless task, with no screen up)
// replies and declines go without it (`actOnPushWithoutEngine`). The pure parts are tested;
// notifications.ts and the headless task call these.

import type { AccountId, Command, PushAction } from '@better-matrix/matrix-native/types';

import type { NotificationAction } from '../../modules/system-notifications';
import {
  answerCall,
  type CallAccess,
  callAccess,
  declineCall,
  hangUpIn,
} from '../state/actions/calls';
import { keyOf } from '../state/actions/composer';
import { outgoingText } from '../state/format';
import type { Store } from '../state/store';
import type { State } from '../state/types';
import { t } from '../i18n';
import { ringId } from './notificationRules';

/**
 * How long an action waits for what it needs to reach the store: its ring, or its account (a cold
 * start's restore and first sync).
 */
export const WAIT_MS = 30_000;

/**
 * The command a reply typed into a notification sends: the words as the composer would send
 * them (Markdown, no pills), into the room or the thread. Null for nothing but spaces.
 */
export function replyCommand(
  account: AccountId,
  roomId: string,
  threadRoot: string | null,
  text: string,
): Command | null {
  const message = outgoingText(text.trim());

  if (!message || message.body === '') return null;

  return {
    type: 'Send',
    data: {
      account,
      key: keyOf(roomId, threadRoot),
      reply_to: null,
      message: { type: 'Text', data: message },
    },
  };
}

/** What an action does without the engine; null for those that need the app (answer, open). */
export function pushActionOf(action: NotificationAction): PushAction | null {
  switch (action.type) {
    case 'reply': {
      // As the composer sends it: a spoiler's words in the HTML only, never the plain body.
      const message = outgoingText(action.text.trim());

      if (!message || message.body === '') return null;

      return {
        type: 'Reply',
        data: {
          account: action.account,
          room_id: action.roomId,
          thread_root: action.threadRoot,
          body: message.body,
          html: message.html,
          transaction_id: action.transactionId ?? null,
        },
      };
    }

    case 'decline':
      return {
        type: 'Decline',
        data: { account: action.account, room_id: action.roomId, call_id: action.callId },
      };
    default:
      return null;
  }
}

/** Whether `account`'s ring in `roomId` is known to the store. */
function ringing(state: State, account: AccountId, roomId: string): boolean {
  return state.call.rings.some((ring) => ring.account === account && ring.room_id === roomId);
}

/** Whether `account` is signed in again (at launch the engine restores accounts one by one). */
function signedIn(state: State, account: AccountId): boolean {
  return state.accounts.some((a) => a.summary.id === account);
}

function knowsRoom(state: State, account: AccountId, roomId: string): boolean {
  return state.accounts.some(
    (a) => a.summary.id === account && a.rooms.some((room) => room.room_id === roomId),
  );
}

/** How long a reply waits for a room its account's first sync hasn't brought yet. */
const ROOM_WAIT_MS = 10_000;

/**
 * How long a reply waits for its account to be signed back in: with the room's wait, within
 * the 25 s iOS gives a reply that launched the app (`ReplyTime`).
 */
const RESTORE_WAIT_MS = 12_000;

/**
 * Whether waiting for `account` is over: signed in, or no longer among the accounts being
 * signed back in (it failed, or it was signed out) once the engine said which those are.
 */
function settled(state: State, account: AccountId): boolean {
  return signedIn(state, account) || (state.started && !state.restoring.includes(account));
}

/** An action waiting for what it needs. */
export interface Waiting {
  /** Whether it ran. */
  done: Promise<boolean>;
  /** Gives up waiting: it never runs. */
  cancel(): void;
}

/**
 * Runs `then` once `ready` holds for the store's state: at once when it already does, else when
 * it comes to, at most `waitMs`, and never once `cancel` was called. The promise says whether
 * `then` ran.
 */
export function when(
  store: Store,
  ready: (state: State) => boolean,
  then: () => void,
  waitMs: number = WAIT_MS,
): Waiting {
  if (ready(store.getState())) {
    then();

    return { done: Promise.resolve(true), cancel: () => undefined };
  }

  let finish: (ran: boolean) => void = () => undefined;

  const done = new Promise<boolean>((resolve) => {
    const stop = store.subscribe(() => {
      if (ready(store.getState())) finish(true);
    });

    const timer = setTimeout(() => finish(false), waitMs);

    finish = (ran) => {
      stop();
      clearTimeout(timer);
      finish = () => undefined;

      if (ran) then();
      resolve(ran);
    };
  });

  return { done, cancel: () => finish(false) };
}

/**
 * Runs `then` once the ring in `roomId` reaches the store: an answer from the lock screen can
 * launch the app before its first sync.
 */
export function whenRinging(
  store: Store,
  account: AccountId,
  roomId: string,
  then: () => void,
  waitMs: number = WAIT_MS,
): Waiting {
  return when(store, (state) => ringing(state, account, roomId), then, waitMs);
}

/** What `act` needs of the system's surfaces. */
export interface Surfaces {
  /** Opens a tapped notification's room. */
  open(target: { account: AccountId; roomId: string; eventId: string }): void;
  /** Takes a ring's call screen down: an answer that never reached its ring. */
  endCall(id: string): void;
  /** An answer from the call screen that didn't join: its ring is the app's again. */
  answerDropped(id: string): void;
  /** Shows a reply in its conversation's notification: what went, or that it didn't. */
  showReply(
    room: { account: AccountId; roomId: string },
    text: string,
    sent: boolean,
  ): void | Promise<void>;
}

/**
 * What a reply's conversation shows once it went (its plain body, a spoiler hidden as the room
 * sees it), or didn't (the words as typed: the only copy left of them).
 */
export function replyShown(text: string, sent: boolean): string {
  if (!sent) return t('mobile.shell.reply_not_sent', { text: text.trim() });

  return outgoingText(text.trim())?.body ?? text.trim();
}

/** What a hang-up before the answer went makes the permissions: nothing allowed, so it declines. */
const REFUSED = { microphone: false, camera: false };

/** Answers from the call screen still waiting for their ring, by ring ID: a hang-up cancels one. */
const answering = new Map<string, () => void>();

/** Carries out `action` through the running engine. */
export async function act(
  store: Store,
  action: NotificationAction,
  surfaces: Surfaces,
  access: CallAccess = callAccess,
): Promise<void> {
  switch (action.type) {
    case 'answer': {
      const id = ringId(action.account, action.roomId);
      let hungUp = false;
      const waiting = whenRinging(store, action.account, action.roomId, () => undefined);

      // Until the engine took the answer, a hang-up cancels it: before its ring came, or while
      // the system asks for the microphone (then it declines).
      answering.set(id, () => {
        hungUp = true;
        waiting.cancel();
      });

      const guarded: CallAccess = {
        prepare: access.prepare,
        known: (video) => (hungUp ? REFUSED : access.known(video)),
        ask: (video) => access.ask(video).then((allowed) => (hungUp ? REFUSED : allowed)),
      };

      const rang = await waiting.done;
      const tried = rang && !hungUp;

      const answered =
        tried &&
        (await answerCall(store, action.account, action.roomId, action.video, guarded).catch(
          () => false,
        ));

      answering.delete(id);

      if (answered) {
        // Hung up while the engine took it: the call it started ends (`CallEnded` then).
        if (hungUp) await hangUpIn(store, action.account, action.roomId);

        return;
      }

      surfaces.answerDropped(id);

      if (hungUp) {
        // The call screen's End before the engine took the answer is a decline: its screen is
        // down already, and remembers the ring until the engine ends it.
        if (!rang) {
          await whenRinging(store, action.account, action.roomId, () => {
            declineCall(store, action.account, action.roomId).catch(() => undefined);
          }).done;
        } else if (!tried) {
          // Hung up as the ring came, before the answer went out.
          await declineCall(store, action.account, action.roomId).catch(() => undefined);
        }

        return;
      }

      // The call screen took the answer, but nothing joins: it goes.
      surfaces.endCall(id);

      return;
    }

    case 'decline':
      await whenRinging(store, action.account, action.roomId, () => {
        declineCall(store, action.account, action.roomId).catch(() => undefined);
      }).done;

      return;
    case 'hangUp': {
      const pending = answering.get(ringId(action.account, action.roomId));

      // Hung up before the answer reached its ring: it never joins.
      if (pending) {
        pending();

        return;
      }

      // The engine, not the store (which may lag), tells whether the call screen's call is
      // still the one under way: a late End leaves a newer call alone.
      await hangUpIn(store, action.account, action.roomId);

      return;
    }

    case 'reply': {
      // One with a transaction of its own (Android) goes straight out under it, so a reply
      // handed over twice is sent once; else it is queued and goes once the server is reachable.
      const pushAction = action.transactionId ? pushActionOf(action) : null;

      const command: Command | null = pushAction
        ? { type: 'ActOnPush', data: pushAction }
        : replyCommand(action.account, action.roomId, action.threadRoot, action.text);

      if (!command) return;

      // A reply that launched the app waits for its account to be restored (one that failed
      // or isn't signed in at all says so at once), and a while for its room: one joined
      // elsewhere a moment ago comes with the first sync.
      await when(
        store,
        (state) => settled(state, action.account),
        () => undefined,
        RESTORE_WAIT_MS,
      ).done;
      const restored = signedIn(store.getState(), action.account);

      if (restored) {
        await when(
          store,
          (state) => knowsRoom(state, action.account, action.roomId),
          () => undefined,
          ROOM_WAIT_MS,
        ).done;
      }

      const sent =
        restored &&
        (await store.run(command).then(
          () => true,
          () => false,
        ));

      await surfaces.showReply(action, replyShown(action.text, sent), sent);

      return;
    }

    case 'open':
      surfaces.open({ account: action.account, roomId: action.roomId, eventId: action.eventId });
  }
}
