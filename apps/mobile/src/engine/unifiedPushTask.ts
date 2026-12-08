// Android's task for a UnifiedPush push: registered when the bundle loads (index.ts imports this
// before the router), because a push may start the app's JavaScript headless. The push is the
// homeserver's notify body; it is handled like an FCM push (push.ts `handlePush`).

import { AppRegistry, Platform } from 'react-native';
import { z } from 'zod';

import { UNIFIED_PUSH_TASK } from '../../modules/unified-push';
import { handlePush } from './push';
import { pushDataOf } from './unifiedPushRules';

/** The task's data, as MatrixPushService hands it over. */
const taskData = z.object({ message: z.string() });

if (Platform.OS === 'android') {
  AppRegistry.registerHeadlessTask(UNIFIED_PUSH_TASK, () => async (task) => {
    const parsed = taskData.safeParse(task);
    const data = parsed.success ? pushDataOf(parsed.data.message) : null;

    if (!data) return;
    await handlePush({ notification: null, data: { ...data } }).catch(() => undefined);
  });
}
