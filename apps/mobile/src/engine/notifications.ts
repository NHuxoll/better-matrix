// System notifications for `Event::Notification`, unless its room is on screen while the app is
// in front, and opening the room when one is tapped. Permission is asked once an account is
// signed in (Android 13+ and iOS ask the user then), never before. Owned by the shell area.
// Pushes (push.ts) show through `showPush` too, and each event shows once (`notified`).
//
// Messages offer Reply and Reply in thread, which answer from the notification: on iOS through
// expo-notifications' categories (the extension sets the category on pushes); on Android as a
// conversation with the sender's picture (`SystemNotifications.showMessage`). Calls ringing
// while the app isn't in front use the system's call screen (`SystemNotifications.showCall`):
// CallKit, or Android's call-style notification. Without the native module (Expo Go), messages
// fall back to expo-notifications and calls to the app's own ring cards.

import { router } from 'expo-router';
import * as Notifications from 'expo-notifications';
import { useEffect } from 'react';
import { AppState, Platform } from 'react-native';

import type {
  AccountId,
  FetchedPush,
  IncomingCall,
  MediaRef,
  Notification,
} from '@better-matrix/matrix-native/types';
import { type NotificationAction, SystemNotifications } from '../../modules/system-notifications';
import { t } from '../i18n';
import { routes } from '../routes';
import { AVATAR_SIZE } from '../ui/media';
import { roomOnScreen } from '../state/focus';
import type { NameFormat } from '../state/names';
import type { Settings } from '../state/settings';
import { mediaUri } from '../state/selectors';
import type { Store } from '../state/store';
import { act } from './notificationActions';
import {
  actionLabels,
  alreadyUp,
  type AlreadyUp,
  genericIn,
  contentOf,
  conversationOf,
  conversationsRead,
  firstWithin,
  inTurns,
  MESSAGE_CATEGORY,
  messageNotificationOf,
  type NotificationContent,
  pushContentOf,
  REPLY_ACTION,
  replyOf,
  replyTargetOf,
  responseKey,
  ringId,
  ringingOf,
  ringingOfPush,
  shouldPresent,
  SyncAlerts,
  type NotificationTarget,
  tapRoute,
  targetOf,
  THREAD_ACTION,
  THREAD_MESSAGE_CATEGORY,
} from './notificationRules';
import { isPush, leftToPush, Seen } from './pushRules';

/** How long a tap waits for its room to be known (the first sync after launch) before opening it. */
const TAP_WAIT_MS = 15_000;

/** How long a notification waits for its sender's picture before showing without it. */
const PICTURE_WAIT_MS = 2_000;

/** The Android channel messages notify on (the native module posts on it too). */
const CHANNEL = 'messages';

/** The system's call screens and Android's conversation notifications, where this build has them. */
const native = Platform.OS === 'web' ? null : SystemNotifications;

/** Android messages show as conversations with the sender's picture (the native module). */
const conversations = Platform.OS === 'android' && native !== null;

/** The events notified about in this JavaScript context, by the sync or a push. */
export const notified = new Seen();

/** A room a tapped notification opens once the app can navigate (launched by the tap). */
let pending: NotificationTarget | null = null;

let canNavigate = false;

let asked = false;

/** The running app's store, which says whether a tap is about an invitation. */
let appStore: Store | null = null;

/** The store of the running app in this JavaScript context, once it booted. */
export function runningStore(): Store | null {
  return appStore;
}

function open(target: NotificationTarget): void {
  if (!canNavigate || !appStore) {
    pending = target;

    return;
  }

  const store = appStore;

  // Opens once the account's lists say what the room is: an invitation or a conversation (after
  // `TAP_WAIT_MS` the room, whatever they say).
  const go = (waitedOut = false): boolean => {
    const route = tapRoute(store.getState(), target, waitedOut);

    if (route === 'wait') return false;

    if (route === 'invitation') router.push(routes.invitation(target.account, target.roomId));
    else router.push(routes.room(target.account, target.roomId, target.eventId));

    return true;
  };

  if (go()) return;

  const stop = store.subscribe(() => {
    if (go()) finish();
  });

  const timer = setTimeout(() => {
    go(true);
    finish();
  }, TAP_WAIT_MS);

  const finish = () => {
    stop();
    clearTimeout(timer);
  };
}

/** Responses acted on lately: each is heard once, though expo-notifications may hand it twice. */
const responded = firstWithin(10_000);

/** Does what the user did on one of expo-notifications' notifications: a tap, or a reply. */
function opened(response: Notifications.NotificationResponse | null): void {
  if (!response || !responded(responseKey(response))) return;
  const data = response.notification.request.content.data;
  Notifications.clearLastNotificationResponse();
  const reply = replyOf(replyTargetOf(data), response.actionIdentifier);

  if (reply) {
    // A reply that launched the app in the background: iOS lets it finish sending.
    const task = native?.beginBackgroundTask() ?? 0;
    handle({ type: 'reply', ...reply, text: response.userText ?? '', identifier: '' })
      .finally(() => native?.endBackgroundTask(task))
      .catch(() => undefined);

    return;
  }

  const target = targetOf(data);

  if (target) open(target);
}

/** Rings the system's call screen took an answer for: their ring leaving the store isn't an end. */
const answeredHere = new Set<string>();

/** When each ring last left the running store, by ring ID: a push read meanwhile stays down. */
const ringsEnded = new Map<string, number>();

/** Carries out an action from the system's call screen or a conversation notification. */
function handle(action: NotificationAction): Promise<void> {
  const store = appStore;

  if (!store) return Promise.resolve();

  if (action.type === 'answer') answeredHere.add(ringId(action.account, action.roomId));

  return act(store, action, {
    open,
    endCall: (id) => {
      answeredHere.delete(id);
      native?.endCall(id);
    },
    answerDropped: (id) => answeredHere.delete(id),
    showReply,
  }).catch(() => undefined);
}

/** Android: a room read takes its conversation's notification down. */
function installReadClearing(store: Store): void {
  if (!native || !conversations) return;
  const calls = native;
  let seen = store.getState().accounts;
  store.subscribe(() => {
    const now = store.getState().accounts;

    if (now === seen) return;

    const read = conversationsRead(seen, now);
    seen = now;

    if (read.length === 0) return;

    for (const conversation of read) calls.clearConversation(conversation);
    // A push's generic "New message" for one of them is the system's, not the conversation's.
    void Notifications.getPresentedNotificationsAsync()
      .then((shown) => {
        const presented = shown.map((n) => ({
          identifier: n.request.identifier,
          data: n.request.content.data,
        }));

        return Promise.all(
          genericIn(presented, read).map((id) => Notifications.dismissNotificationAsync(id)),
        );
      })
      .catch(() => undefined);
  });
}

/** Replies that failed this run: with the time, each failure's notification is its own. */
let failedReplies = 0;

/**
 * A reply's outcome (also from the action task with no screen): on Android one that went joins
 * its conversation's notification (iOS can't add to a delivered one). One that didn't is said
 * with its words in a notification of its own, everywhere: reading the room takes its
 * conversation down, and the words must outlive it. (Android stopped the conversation's spinner
 * when the reply was typed.)
 */
export async function showReply(
  room: { account: string; roomId: string },
  text: string,
  sent: boolean,
): Promise<void> {
  if (sent) {
    if (native && conversations) native.showReply(conversationOf(room.account, room.roomId), text);

    return;
  }

  const name = appStore
    ?.getState()
    .accounts.find((a) => a.summary.id === room.account)
    ?.rooms.find((r) => r.room_id === room.roomId)?.name;

  // Awaited: a task with no screen, or iOS's background time, may end once it returns.
  await presentContent({
    identifier: `reply-not-sent|${room.account}|${room.roomId}|${Date.now()}|${++failedReplies}`,
    title: name ?? '',
    body: text,
    thread: conversationOf(room.account, room.roomId),
    data: { account: room.account, roomId: room.roomId, eventId: '' },
  }).catch(() => undefined);
}

/** Asks to notify, once per run, while the system still lets the app ask. */
async function askPermission(): Promise<void> {
  if (asked) return;
  asked = true;
  // Android 13+ shows the prompt only once a channel exists.
  await ensureChannel();
  const current = await Notifications.getPermissionsAsync();

  if (current.granted || !current.canAskAgain) return;
  await Notifications.requestPermissionsAsync();
}

/** Android's channel for messages; creating it again changes nothing. */
async function ensureChannel(): Promise<void> {
  if (Platform.OS !== 'android') return;
  await Notifications.setNotificationChannelAsync(CHANNEL, {
    name: t('mobile.shell.channel_messages'),
    importance: Notifications.AndroidImportance.HIGH,
  });
}

/**
 * The words of the buttons, in the app's language: the native module's, and expo-notifications'
 * categories (iOS, and Android without the module). Again whenever the language changes.
 */
async function setUpActions(): Promise<void> {
  native?.setLabels(actionLabels());

  if (conversations) return;

  const reply = {
    identifier: REPLY_ACTION,
    buttonTitle: t('notify.reply'),
    textInput: { submitButtonTitle: t('notify.send'), placeholder: t('notify.reply_placeholder') },
    options: { opensAppToForeground: false },
  };

  const thread = { ...reply, identifier: THREAD_ACTION, buttonTitle: t('notify.reply_thread') };
  await Notifications.setNotificationCategoryAsync(MESSAGE_CATEGORY, [reply, thread]);
  await Notifications.setNotificationCategoryAsync(THREAD_MESSAGE_CATEGORY, [reply]);
}

/**
 * The plain path of `media` (a person's picture) once the running engine fetched it, or null
 * when there is none or it takes longer than `PICTURE_WAIT_MS`: the notification doesn't wait.
 */
export async function pictureOf(
  store: Store,
  account: AccountId,
  media: MediaRef | null | undefined,
): Promise<string | null> {
  if (!media) return null;

  const path = () =>
    mediaUri(store.getState(), media, AVATAR_SIZE)?.replace(/^file:\/\//, '') ?? null;

  const have = path();

  if (have) return have;

  const fetched = store
    .run({ type: 'FetchMedia', data: { account, media, size: AVATAR_SIZE } })
    .then(path, () => null);

  const late = new Promise<null>((resolve) => setTimeout(() => resolve(null), PICTURE_WAIT_MS));

  return Promise.race([fetched, late]);
}

function nameFormat(): NameFormat | undefined {
  return appStore?.getState().settings.nameFormat;
}

/**
 * Notifications posted per conversation in the order their messages came, from the running
 * engine or a push (which takes its turn when it arrives, before it is read).
 */
export const posting = inTurns();

/**
 * What is up already for a message (`alreadyUp`), asked of the system: the push that posted it
 * may have run in a JavaScript context gone since, or in the iOS extension.
 */
async function upFor(account: string, roomId: string, eventId: string): Promise<AlreadyUp> {
  const identifier = `${account}|${eventId}`;

  // Android's conversations keep their messages' identifiers inside: asked of the module.
  if (conversations && native?.showsMessage(conversationOf(account, roomId), identifier)) {
    return { type: 'full' };
  }

  const shown = await Notifications.getPresentedNotificationsAsync().catch(() => []);

  const presented = shown.map((n) => ({
    identifier: n.request.identifier,
    data: n.request.content.data,
  }));

  return alreadyUp(presented, account, eventId);
}

/**
 * Before a message's full notification: none when it is up in full already; else whether it
 * replaces a generic one (taken down first), so it doesn't alert again.
 */
async function makeRoom(
  account: string,
  roomId: string,
  eventId: string,
): Promise<{ quiet: boolean } | null> {
  const up = await upFor(account, roomId, eventId);

  if (up?.type === 'full') return null;

  if (up?.type === 'provisional') {
    await Notifications.dismissNotificationAsync(up.identifier).catch(() => undefined);

    return { quiet: true };
  }

  return { quiet: false };
}

/**
 * Shows a message the running engine notified about, unless a push showed it first: asked in
 * its conversation's turn, so whichever of the two came first posts it, in its place.
 */
async function present(store: Store, n: Notification, alerts: SyncAlerts): Promise<void> {
  const show = async (picture: string | null) => {
    if (!shouldPresent(AppState.currentState === 'active', roomOnScreen(n.account, n.room_id)))
      return;

    if (!notified.mark(n.account, n.event_id)) return;
    const room = await makeRoom(n.account, n.room_id, n.event_id);

    // Check after any picture or system lookup: the app may have resumed while it waited.
    if (!room || !alerts.shouldPost(n.sent_ms, room.quiet)) return;

    if (conversations && native)
      native.showMessage({ ...messageNotificationOf(n, picture, nameFormat()), ...room });
    else await presentContent(contentOf(n, nameFormat()), room.quiet);
  };

  if (conversations)
    await posting(
      conversationOf(n.account, n.room_id),
      pictureOf(store, n.account, n.sender_avatar),
      show,
    );
  else await show(null);
}

/**
 * Shows what a push turned out to be (also from a push task with no screen): a call on the
 * system's call screen, an Android message as its conversation, anything else as a plain
 * notification. `picture` is the sender's or caller's, as a plain path.
 */
export async function showPush(
  fetched: FetchedPush,
  settings: Pick<Settings, 'nameFormat' | 'ringSound'>,
  heardAt: number = Date.now(),
): Promise<void> {
  const { content, picture } = fetched;
  const format = settings.nameFormat;

  if (content.type === 'Call' && native) {
    const { account, room_id } = content.data;

    // The running engine saw it end while the push was read: it stays down.
    if ((ringsEnded.get(ringId(account, room_id)) ?? -Infinity) >= heardAt) return;
    native.showCall(ringingOfPush(content.data, picture, format, !settings.ringSound));

    return;
  }

  // In its conversation's turn already (`handlePushIn`).
  if (content.type === 'Message' && conversations && native) {
    const room = await makeRoom(content.data.account, content.data.room_id, content.data.event_id);

    if (room)
      native.showMessage({ ...messageNotificationOf(content.data, picture, format), ...room });

    return;
  }

  const shown = pushContentOf(content, format);

  if (!shown) return;
  const { account, roomId, eventId } = shown.data;

  // A generic one adds nothing to what is up for its message already.
  if (content.type === 'Hidden') {
    if (!(await upFor(account, roomId, eventId))) await presentContent(shown);

    return;
  }

  const room = await makeRoom(account, roomId, eventId);

  if (room) await presentContent(shown, room.quiet);
}

/** Shows a notification now (also from a push task with no screen). */
export async function presentContent(content: NotificationContent, quiet = false): Promise<void> {
  await ensureChannel();

  const shown: Notifications.NotificationContentInput = {
    title: content.title,
    body: content.body,
    data: quiet ? { ...content.data, quiet } : content.data,
    threadIdentifier: content.thread,
    sound: quiet ? false : 'default',
  };

  if (content.category) shown.categoryIdentifier = content.category;
  await Notifications.scheduleNotificationAsync({
    identifier: content.identifier,
    content: shown,
    trigger: Platform.OS === 'android' ? { channelId: CHANNEL } : null,
  });
}

function stillRinging(store: Store, id: string): boolean {
  return store.getState().call.rings.some((ring) => ringId(ring.account, ring.room_id) === id);
}

/**
 * Rings the system's call screen for rings heard while the app isn't in front, and takes it
 * down when the ring leaves (answered or declined in the app, ended, lapsed). A ring answered on
 * the call screen stays there until its call ends: CallKit holds the call.
 */
function installRings(store: Store): void {
  if (!native) return;
  const calls = native;
  let shown = new Set<string>();

  // Rings on the call screen once its picture came (or didn't in time), if it still rings and
  // the app is still out of front: in front its own ring card rings.
  const ringOutOfFront = (ring: IncomingCall) => {
    const id = ringId(ring.account, ring.room_id);
    pictureOf(store, ring.account, ring.caller.avatar)
      .then((picture) => {
        if (!stillRinging(store, id) || AppState.currentState === 'active') return;
        const settings = store.getState().settings;
        calls.showCall(ringingOf(ring, picture, settings.nameFormat, !settings.ringSound));
      })
      .catch(() => undefined);
  };

  const ended = (id: string) => {
    ringsEnded.set(id, Date.now());

    if (!answeredHere.has(id)) calls.endCall(id);
  };

  // In front on Android the ring card rings: the call screen goes unless answered there.
  const toCard = (ring: IncomingCall) => {
    const id = ringId(ring.account, ring.room_id);

    if (Platform.OS === 'android' && !answeredHere.has(id)) calls.endCall(id);
  };

  store.addEffect((event) => {
    if (event.type === 'IncomingCall') {
      // In front, also a call screen a push posted before the ring reached the store goes.
      if (AppState.currentState === 'active') toCard(event.data);
      else ringOutOfFront(event.data);
    } else if (event.type === 'RingEnded') {
      // Also a ring that ended before it reached the store (its caller still being looked up).
      ended(ringId(event.data.account, event.data.room_id));
    } else if (event.type === 'CallEnded') {
      const id = ringId(event.data.account, event.data.room_id);

      // Only the call screen of the call that ended: answering another ends this one first.
      if (answeredHere.delete(id)) calls.endCall(id);
    }
  });
  store.subscribe(() => {
    const now = new Set(
      store.getState().call.rings.map((ring) => ringId(ring.account, ring.room_id)),
    );

    for (const id of shown) {
      if (!now.has(id)) ended(id);
    }

    shown = now;
  });
  // What rings moves with the app: out of front to the call screen; back in front on Android to
  // the ring card (CallKit keeps a ring it shows: its own screen answers it).
  AppState.addEventListener('change', (state) => {
    const rings = store.getState().call.rings;

    if (state === 'background') {
      for (const ring of rings) ringOutOfFront(ring);
    } else if (state === 'active') {
      for (const ring of rings) toCard(ring);
    }
  });
}

export function installNotifications(store: Store): void {
  if (Platform.OS === 'web') return;
  appStore = store;
  // What the app scheduled was already chosen to show (`shouldPresent`): show it, in front too.
  // A push reaching the app in front stays quiet: the running engine notifies itself.
  Notifications.setNotificationHandler({
    handleNotification: async (notification) => {
      const show = !isPush(notification.request.trigger);
      // One replacing a generic notification already alerted for: in the list, no banner again.
      const alert = show && notification.request.content.data?.quiet !== true;

      return {
        shouldShowBanner: alert,
        shouldShowList: show,
        shouldPlaySound: alert,
        shouldSetBadge: false,
      };
    },
  });
  setUpActions().catch(() => undefined);
  let language = store.getState().settings.language;
  store.subscribe(() => {
    const now = store.getState().settings.language;

    if (now === language) return;
    language = now;
    setUpActions().catch(() => undefined);
  });
  const syncAlerts = new SyncAlerts(AppState.currentState !== 'active');
  AppState.addEventListener('change', (state) => syncAlerts.appStateChanged(state));
  store.addEffect((event) => {
    if (event.type === 'AccountAdded') {
      askPermission().catch(() => undefined);
    } else if (event.type === 'Notification') {
      const n = event.data;

      if (!shouldPresent(AppState.currentState === 'active', roomOnScreen(n.account, n.room_id)))
        return;
      const pushed = n.account in store.getState().pushers;

      if (leftToPush(Platform.OS === 'ios', AppState.currentState === 'active', pushed)) return;

      present(store, n, syncAlerts).catch(() => undefined);
    }
  });
  installRings(store);
  installReadClearing(store);
  Notifications.addNotificationResponseReceivedListener(opened);
  native?.addListener('onAction', (action) => void handle(action));

  // The tap or reply that launched the app, and what the call screen took before JavaScript ran.
  try {
    opened(Notifications.getLastNotificationResponse());
  } catch {
    // Nothing launched it.
  }

  for (const action of native?.takePendingActions() ?? []) void handle(action);
}

/**
 * Lets taps navigate while the calling screen is up, and opens the room of the tap that
 * launched the app. Home calls it: it is mounted once the app can show rooms.
 */
export function useNotificationOpener(): void {
  useEffect(() => {
    canNavigate = true;

    if (pending) {
      const target = pending;
      pending = null;
      open(target);
    }

    return () => {
      canNavigate = false;
    };
  }, []);
}
