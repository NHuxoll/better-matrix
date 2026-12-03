// Android's task for what the user does on a notification while no screen is up (a Reply typed
// on the lock screen, Decline on a ringing call): registered when the bundle loads (index.ts
// imports this before the router), because the action may start the app's JavaScript headless,
// with no engine. With the app running, the running engine carries it out; without, replies and
// declines go without it (`actOnPushWithoutEngine`). iOS hands actions to the running app; one
// that arrives with no screen up starts the JavaScript without one (ScreenlessStart), and the
// engine boots here to carry it out.

import { actOnPushWithoutEngine } from '@better-matrix/matrix-native/native';
import { AppRegistry, Platform } from 'react-native';
import { z } from 'zod';

import {
  NOTIFICATION_ACTION_TASK,
  type NotificationAction,
  SystemNotifications,
} from '../../modules/system-notifications';
import { setLanguage } from '../i18n';
import { boot } from './boot';
import { act, pushActionOf, replyShown } from './notificationActions';
import { runningStore, showReply } from './notifications';
import { dataDirectory, pathOf, readSettings } from './paths';
import { pushAllowed } from './pushRules';
import { secureStore } from './secrets';

/** The task's data, as the native module hands it over. */
export const actionOf = z
  .discriminatedUnion('type', [
    z.object({
      type: z.literal('answer'),
      account: z.string(),
      roomId: z.string(),
      video: z.boolean(),
    }),
    z.object({
      type: z.literal('decline'),
      account: z.string(),
      roomId: z.string(),
      callId: z.string().nullable().catch(null),
    }),
    z.object({ type: z.literal('hangUp'), account: z.string(), roomId: z.string() }),
    z.object({
      type: z.literal('reply'),
      account: z.string(),
      roomId: z.string(),
      threadRoot: z.string().nullable().catch(null),
      text: z.string(),
      identifier: z.string().catch(''),
      transactionId: z.string().nullable().catch(null),
    }),
    z.object({
      type: z.literal('open'),
      account: z.string(),
      roomId: z.string(),
      eventId: z.string(),
    }),
  ])
  .nullable()
  .catch(null).parse;

/** Carries out one action handed to the task. */
export async function runAction(action: NotificationAction): Promise<void> {
  const store = runningStore();

  if (store) {
    // Opening needs a screen, which the activity's own intent brings.
    await act(store, action, {
      open: () => undefined,
      endCall: (id) => SystemNotifications?.endCall(id),
      answerDropped: () => undefined,
      showReply,
    });

    return;
  }

  const settings = readSettings();

  // An account push was turned off for still has its notifications up: they act as before.
  if (!pushAllowed(action.account, settings) && action.type !== 'reply') return;
  setLanguage(settings.language);
  const pushAction = pushActionOf(action);

  if (!pushAction) return;

  const sent = await actOnPushWithoutEngine(
    pathOf(dataDirectory().uri),
    pushAction,
    secureStore,
  ).then(
    () => true,
    () => false,
  );

  if (action.type === 'reply') await showReply(action, replyShown(action.text, sent), sent);
}

if (Platform.OS === 'android') {
  AppRegistry.registerHeadlessTask(NOTIFICATION_ACTION_TASK, () => async (data) => {
    const action = actionOf(data);

    if (action) await runAction(action).catch(() => undefined);
  });
}

// The screen, connecting later, finds this engine running (app/_layout.tsx).
if (Platform.OS === 'ios' && SystemNotifications?.startedWithoutScreen()) boot();
