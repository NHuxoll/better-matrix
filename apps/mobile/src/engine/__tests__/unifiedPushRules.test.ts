import {
  FALLBACK_GATEWAY,
  gatewayCandidate,
  isMatrixGateway,
  pushDataOf,
} from '../unifiedPushRules';

const notify = (devices: unknown[] = [{ data: { default_payload: { account: '@me:x.org' } } }]) =>
  JSON.stringify({
    notification: {
      event_id: '$e',
      room_id: '!r:x.org',
      counts: { unread: 2 },
      prio: 'high',
      devices: devices.map((d) => ({
        app_id: 'chat.bettermatrix.mobile',
        pushkey: 'k',
        ...Object(d),
      })),
    },
  });

describe('pushDataOf', () => {
  it('a homeserver notify body should become the push data with its account', () => {
    expect(pushDataOf(notify())).toEqual({
      account: '@me:x.org',
      room_id: '!r:x.org',
      event_id: '$e',
      unread: 2,
    });
  });

  it('a body without an account should be dropped', () => {
    expect(pushDataOf(notify([{}]))).toBeNull();
  });

  it('a badge-only push without an event should be dropped', () => {
    expect(
      pushDataOf(JSON.stringify({ notification: { counts: { unread: 0 }, devices: [] } })),
    ).toBeNull();
  });

  it('a message that is not JSON should be dropped', () => {
    expect(pushDataOf('hello')).toBeNull();
  });
});

describe('gatewayCandidate', () => {
  it('should be the notify path on the endpoint host', () => {
    expect(gatewayCandidate('https://ntfy.example.org/upAbC?up=1')).toBe(
      'https://ntfy.example.org/_matrix/push/v1/notify',
    );
  });

  it('should be null for an endpoint that is not a URL', () => {
    expect(gatewayCandidate('nope')).toBeNull();
  });
});

describe('isMatrixGateway', () => {
  it('the UnifiedPush discovery answer should count as a Matrix gateway', () => {
    expect(isMatrixGateway({ unifiedpush: { gateway: 'matrix' } })).toBe(true);
  });

  it('any other answer should not', () => {
    expect(isMatrixGateway({ error: 'not found' })).toBe(false);
  });

  it('the fallback should be the public UnifiedPush gateway', () => {
    expect(FALLBACK_GATEWAY).toBe('https://matrix.gateway.unifiedpush.org/_matrix/push/v1/notify');
  });
});
