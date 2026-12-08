// UnifiedPush on Android (src/engine/unifiedPush.ts): pushes through a distributor app the user
// picks (ntfy, NextPush, Sunup…) instead of Google's FCM. The distributor gives this device an
// endpoint; the homeservers' pushers post to the distributor server's Matrix gateway with it, and
// each push reaches the JavaScript task `UNIFIED_PUSH_TASK` as the homeserver's notify body.
// Null elsewhere (iOS, Expo Go, tests, web).

import { type EventSubscription, Platform, requireOptionalNativeModule } from 'expo';

/** The headless JS task a push runs in (`AppRegistry`); its data is `{ message }`. */
export const UNIFIED_PUSH_TASK = 'BetterMatrixUnifiedPush';

interface UnifiedPushModule {
  /** The installed distributors' package names. */
  distributors(): string[];
  savedDistributor(): string | null;
  /** This device's endpoint, once the distributor gave one. */
  endpoint(): string | null;
  /** Registers with the distributor in use or the default one; false when there is none. */
  register(label: string): Promise<boolean>;
  useDistributor(distributor: string, label: string): void;
  unregister(): void;
  addListener(
    event: 'onEndpoint',
    listener: (change: { endpoint: string | null }) => void,
  ): EventSubscription;
}

export const UnifiedPush: UnifiedPushModule | null =
  Platform.OS === 'android' ? requireOptionalNativeModule<UnifiedPushModule>('UnifiedPush') : null;
