import type { AudioRoute } from '../../../../modules/call-media';
import { routeLabel, tapRoute } from '../audioRoutes';

const PHONE: AudioRoute = { id: 'phone', kind: 'phone', name: null };

const SPEAKER: AudioRoute = { id: 'speaker', kind: 'speaker', name: null };

const AIRPODS: AudioRoute = { id: 'bt-1', kind: 'headset', name: 'AirPods' };

describe('tapRoute', () => {
  it('a tap should switch between the earpiece and the loudspeaker', () => {
    expect(tapRoute([PHONE, SPEAKER], 'phone')).toBe('speaker');
    expect(tapRoute([PHONE, SPEAKER], 'speaker')).toBe('phone');
  });

  it('a tap should ask once a headset is there', () => {
    expect(tapRoute([PHONE, SPEAKER, AIRPODS], 'bt-1')).toBeNull();
  });
});

describe('routeLabel', () => {
  it('a headset should be called by its own name', () => {
    expect(routeLabel(AIRPODS, true)).toBe('AirPods');
  });

  it('the earpiece should be called iPhone on iOS', () => {
    expect(routeLabel(PHONE, true)).toBe('iPhone');
  });
});
