// Background sync on Android, for phones without a UnifiedPush distributor: a foreground service
// (modules/background-sync) keeps the engine syncing with no screen up, so the engine's own
// notifications keep coming. Its task is registered when the bundle loads (index.ts imports this
// before the router): after a reboot or when Android ended the app, the service starts the
// JavaScript headless and the task boots the engine; it lasts as long as the service.
//
// The choice is saved: 'on', 'off', or unset (auto: on while push has no distributor).

import * as SecureStore from 'expo-secure-store';
import { AppRegistry, Platform } from 'react-native';

import { BACKGROUND_SYNC_TASK, BackgroundSync } from '../../modules/background-sync';
import { t } from '../i18n';
import { boot } from './boot';
import { runningStore } from './notifications';
import { unifiedPushReady } from './unifiedPush';

export { BackgroundSync };

const KEY = 'background_sync';

export type BackgroundSyncChoice = 'on' | 'off' | 'auto';

if (Platform.OS === 'android') {
  AppRegistry.registerHeadlessTask(BACKGROUND_SYNC_TASK, () => async () => {
    if (!runningStore()) boot();
    // Finished by the service when it stops.
    await new Promise<void>(() => undefined);
  });
}

export async function backgroundSyncChoice(): Promise<BackgroundSyncChoice> {
  const saved = await SecureStore.getItemAsync(KEY);

  return saved === 'on' || saved === 'off' ? saved : 'auto';
}

export async function setBackgroundSyncChoice(choice: BackgroundSyncChoice): Promise<void> {
  if (choice === 'auto') await SecureStore.deleteItemAsync(KEY);
  else await SecureStore.setItemAsync(KEY, choice);
}

/** Whether background sync should run for `choice`, with or without accounts signed in. */
export function wantsBackgroundSync(choice: BackgroundSyncChoice, signedIn: boolean): boolean {
  if (!signedIn) return false;

  return choice === 'auto' ? !unifiedPushReady() : choice === 'on';
}

/** Starts or stops the service to match. */
export function applyBackgroundSync(run: boolean): void {
  if (!BackgroundSync) return;

  if (run) {
    BackgroundSync.start(
      t('app.name'),
      t('mobile.delivery.sync_running'),
      t('mobile.delivery.sync_channel'),
    );
  } else if (BackgroundSync.isRunning()) {
    BackgroundSync.stop();
  }
}
