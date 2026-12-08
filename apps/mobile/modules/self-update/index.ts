// Installs newer builds of the app on Android (see src/engine/selfUpdate.ts). Null elsewhere
// (iOS, Expo Go, tests, web): the app then never offers updates.

import { type EventSubscription, Platform, requireOptionalNativeModule } from 'expo';

export interface InstalledVersion {
  name: string;
  code: number;
}

export interface DownloadProgress {
  received: number;
  /** -1 when the server didn't say. */
  total: number;
}

interface SelfUpdateModule {
  installedVersion(): InstalledVersion;
  canInstall(): boolean;
  openInstallSettings(): void;
  downloadAndInstall(url: string, sha256: string | null): Promise<void>;
  addListener(
    event: 'onProgress',
    listener: (progress: DownloadProgress) => void,
  ): EventSubscription;
}

export const SelfUpdate: SelfUpdateModule | null =
  Platform.OS === 'android' ? requireOptionalNativeModule<SelfUpdateModule>('SelfUpdate') : null;
