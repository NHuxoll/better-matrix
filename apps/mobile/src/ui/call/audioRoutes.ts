// Where a call plays, as the stage's audio button offers it. With only the earpiece and the
// loudspeaker the button switches between them; once a headset is there it asks, as the phone's
// own call screen does. Where a call starts: `startRoute` in `engine/callMedia`.

import type { AudioRoute } from '../../../modules/call-media';
import { t } from '../../i18n';
import type { IconName } from '../icons';

/** The route a tap switches to, or `null` when there are more than two and the user picks. */
export function tapRoute(routes: readonly AudioRoute[], current: string | null): string | null {
  if (routes.length > 2) return null;

  return routes.find((route) => route.id !== current)?.id ?? null;
}

export function routeLabel(route: AudioRoute, ios: boolean): string {
  switch (route.kind) {
    case 'phone':
      return ios ? t('mobile.calls.route_iphone') : t('mobile.calls.route_phone');
    case 'speaker':
      return t('mobile.calls.route_speaker');
    case 'headset':
      return route.name || t('mobile.calls.route_headset');
  }
}

export function routeIcon(route: AudioRoute | undefined): IconName {
  switch (route?.kind) {
    case 'headset':
      return 'headphones';
    case 'phone':
      return 'earpiece';
    default:
      return 'speaker';
  }
}
