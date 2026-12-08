// The app's entry: the push task and the notification action task are defined before anything
// else loads, so a push or a notification's button that starts the app's JavaScript in the
// background finds them (src/engine/pushTask.ts, src/engine/notificationActionTask.ts); then the
// router.

import './src/engine/pushTask';
import './src/engine/notificationActionTask';
import './src/engine/locationTask';
import './src/engine/unifiedPushTask';
import './src/engine/backgroundSync';
import 'expo-router/entry';
