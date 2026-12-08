// How notifications reach this Android phone without Google: UnifiedPush through a distributor
// app, or background sync (src/engine/backgroundSync.ts). The starter keeps the service in step
// with the accounts and the choice; the section is part of Settings → Notifications.

import { useCallback, useEffect, useState } from 'react';
import { AppState, Linking } from 'react-native';

import {
  applyBackgroundSync,
  BackgroundSync,
  type BackgroundSyncChoice,
  backgroundSyncChoice,
  setBackgroundSyncChoice,
  wantsBackgroundSync,
} from '../../engine/backgroundSync';
import { unifiedPushReady } from '../../engine/unifiedPush';
import { t } from '../../i18n';
import { useStore } from '../../state/react';
import { UnifiedPush } from '../../../modules/unified-push';
import { Divider, ListRow, ListSection } from '../components';

/** Where to get a distributor: ntfy on F-Droid. */
const DISTRIBUTOR_URL = 'https://f-droid.org/packages/io.heckel.ntfy/';

/** Mounted once at the root: runs background sync while it is wanted. */
export function BackgroundSyncStarter() {
  const signedIn = useStore((s) => s.accounts.length > 0);
  useEffect(() => {
    if (!BackgroundSync) return;

    let live = true;

    const apply = () =>
      void backgroundSyncChoice().then((choice) => {
        if (live) applyBackgroundSync(wantsBackgroundSync(choice, signedIn));
      });

    apply();

    // A distributor installed or removed meanwhile changes what auto means.
    const subscription = AppState.addEventListener(
      'change',
      (state) => state === 'active' && apply(),
    );

    return () => {
      live = false;
      subscription.remove();
    };
  }, [signedIn]);

  return null;
}

interface DeliveryState {
  choice: BackgroundSyncChoice;
  distributor: string | null;
  endpoint: string | null;
  unrestricted: boolean;
}

function readDelivery(choice: BackgroundSyncChoice): DeliveryState {
  return {
    choice,
    distributor: UnifiedPush?.savedDistributor() ?? null,
    endpoint: UnifiedPush?.endpoint() ?? null,
    unrestricted: BackgroundSync?.isIgnoringBatteryOptimizations() ?? true,
  };
}

/** Settings → Notifications on Android: UnifiedPush's state and background sync. */
export function DeliverySection() {
  const signedIn = useStore((s) => s.accounts.length > 0);
  const [state, setState] = useState<DeliveryState | null>(null);

  const refresh = useCallback(() => {
    void backgroundSyncChoice().then((choice) => setState(readDelivery(choice)));
  }, []);

  useEffect(() => {
    refresh();
    // Back from the system's battery dialog or the distributor app.
    const subscription = AppState.addEventListener('change', (s) => s === 'active' && refresh());
    const endpoint = UnifiedPush?.addListener('onEndpoint', refresh);

    return () => {
      subscription.remove();
      endpoint?.remove();
    };
  }, [refresh]);

  if (!BackgroundSync || !state) return null;

  const ready = unifiedPushReady();
  const running = wantsBackgroundSync(state.choice, signedIn);

  const setSync = (on: boolean) => {
    // The default follows UnifiedPush: saving it as it is would pin it.
    const choice: BackgroundSyncChoice = on === !ready ? 'auto' : on ? 'on' : 'off';

    void setBackgroundSyncChoice(choice).then(() => {
      applyBackgroundSync(wantsBackgroundSync(choice, signedIn));
      refresh();
    });
  };

  const pushSubtitle = !ready
    ? t('mobile.delivery.no_distributor')
    : state.endpoint
      ? t('mobile.delivery.connected', { distributor: state.distributor ?? '' })
      : t('mobile.delivery.connecting');

  return (
    <ListSection
      title={t('mobile.delivery.title')}
      footer={ready ? t('mobile.delivery.push_hint') : t('mobile.delivery.sync_hint')}
    >
      <ListRow
        testID="unified-push"
        icon="bell"
        title={t('mobile.delivery.unified_push')}
        subtitle={pushSubtitle}
        onPress={ready ? undefined : () => void Linking.openURL(DISTRIBUTOR_URL)}
      />
      <Divider inset={16} />
      <ListRow
        testID="background-sync"
        icon="download"
        title={t('mobile.delivery.sync')}
        subtitle={t('mobile.delivery.sync_subtitle')}
        toggle={{ value: running, onChange: setSync }}
      />
      {running && !state.unrestricted ? (
        <>
          <Divider inset={16} />
          <ListRow
            testID="battery-unrestricted"
            icon="external"
            title={t('mobile.delivery.battery')}
            subtitle={t('mobile.delivery.battery_hint')}
            onPress={() => BackgroundSync?.requestIgnoreBatteryOptimizations()}
          />
        </>
      ) : null}
    </ListSection>
  );
}
