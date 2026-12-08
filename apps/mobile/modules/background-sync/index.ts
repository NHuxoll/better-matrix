// Background sync on Android without push (src/engine/backgroundSync.ts): a foreground service
// keeps the app's process and the engine's sync alive with no screen up, under a quiet ongoing
// notification, and runs the JavaScript task `BACKGROUND_SYNC_TASK` while it runs. Null elsewhere
// (iOS, Expo Go, tests, web).

import { Platform, requireOptionalNativeModule } from 'expo';

/** The headless JS task the service runs (`AppRegistry`). */
export const BACKGROUND_SYNC_TASK = 'BetterMatrixBackgroundSync';

interface BackgroundSyncModule {
  /** Starts the service; the words are its notification's title and text, and its channel's name. */
  start(title: string, text: string, channel: string): void;
  stop(): void;
  /** Whether it runs (or ran before a reboot and starts again). */
  isRunning(): boolean;
  isIgnoringBatteryOptimizations(): boolean;
  requestIgnoreBatteryOptimizations(): void;
}

export const BackgroundSync: BackgroundSyncModule | null =
  Platform.OS === 'android'
    ? requireOptionalNativeModule<BackgroundSyncModule>('BackgroundSync')
    : null;
