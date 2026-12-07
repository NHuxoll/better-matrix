import { detachedEngine } from '@better-matrix/matrix-native/client';
import type { CallInfo } from '@better-matrix/matrix-native/types';

import { Store } from '../../state/store';
import { ADA } from '../../test/fixtures';
import type { AudioRoute } from '../../../modules/call-media';
import { installCallAudio, sameRoutes, startRoute } from '../callMedia';

function call(change: Partial<CallInfo> = {}): CallInfo {
  return {
    call: 1,
    account: ADA,
    room_id: '!r',
    via: 'Rtc',
    phase: 'Connected',
    video: false,
    microphone: true,
    camera: null,
    screen: null,
    participants: [],
    ...change,
  };
}

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

function setup() {
  const { engine } = detachedEngine();
  const store = new Store(engine);
  const routes: string[] = [];
  installCallAudio(store, (active, video) => routes.push(`${active} ${video}`));

  return { engine, routes };
}

describe('installCallAudio', () => {
  it('a video call answered with no screen up should start on the loudspeaker', async () => {
    const { engine, routes } = setup();
    engine.emit({ type: 'CallUpdated', data: call({ video: true }) });
    await flush();
    expect(routes).toEqual(['false false', 'true true']);
  });

  it("a call's camera changing should leave the route alone", async () => {
    const { engine, routes } = setup();
    engine.emit({ type: 'CallUpdated', data: call() });
    await flush();
    engine.emit({ type: 'CallUpdated', data: call({ camera: 3 }) });
    await flush();
    expect(routes).toEqual(['false false', 'true false']);
  });

  it("a call's end should end the phone's call audio", async () => {
    const { engine, routes } = setup();
    engine.emit({ type: 'CallUpdated', data: call() });
    await flush();
    engine.emit({
      type: 'CallEnded',
      data: { account: ADA, room_id: '!r', call: 1, reason: { type: 'Declined' } },
    });
    await flush();
    expect(routes.at(-1)).toBe('false false');
  });
});

const PHONE: AudioRoute = { id: 'phone', kind: 'phone', name: null };

const SPEAKER: AudioRoute = { id: 'speaker', kind: 'speaker', name: null };

const AIRPODS: AudioRoute = { id: 'bt-1', kind: 'headset', name: 'AirPods' };

describe('startRoute', () => {
  it('a video call should start on the loudspeaker', () => {
    expect(startRoute([PHONE, SPEAKER], true)).toBe('speaker');
  });

  it('a voice call should start on the earpiece', () => {
    expect(startRoute([PHONE, SPEAKER], false)).toBe('phone');
  });

  it('a call should stay on a connected headset', () => {
    expect(startRoute([PHONE, SPEAKER, AIRPODS], true)).toBeNull();
  });
});

describe('sameRoutes', () => {
  const phone: AudioRoute = { id: 'phone', kind: 'phone', name: null };
  const speaker: AudioRoute = { id: 'speaker', kind: 'speaker', name: null };

  it('a second reading of the same routes should count as the same', () => {
    expect(
      sameRoutes(
        { routes: [phone, speaker], current: 'phone' },
        { routes: [{ ...phone }, { ...speaker }], current: 'phone' },
      ),
    ).toBe(true);
  });

  it('another route playing should count as a change', () => {
    expect(
      sameRoutes(
        { routes: [phone, speaker], current: 'phone' },
        { routes: [phone, speaker], current: 'speaker' },
      ),
    ).toBe(false);
  });

  it('a headset coming should count as a change', () => {
    const headset: AudioRoute = { id: '7', kind: 'headset', name: 'AirPods' };
    expect(
      sameRoutes(
        { routes: [phone, speaker], current: 'phone' },
        { routes: [phone, speaker, headset], current: 'phone' },
      ),
    ).toBe(false);
  });
});
