import { detachedEngine } from '@better-matrix/matrix-native/client';
import type { CallInfo } from '@better-matrix/matrix-native/types';

import { Store } from '../../state/store';
import { ADA } from '../../test/fixtures';
import { installCallAudio } from '../callMedia';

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
