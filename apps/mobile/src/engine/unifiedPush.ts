// UnifiedPush on Android: this device's endpoint from the distributor app, and the gateway the
// homeservers' pushers post it to. push.ts uses the endpoint as the device's push token when a
// distributor is installed; pushes then run in `UNIFIED_PUSH_TASK` (unifiedPushTask.ts).

import { UnifiedPush } from '../../modules/unified-push';
import { t } from '../i18n';
import { FALLBACK_GATEWAY, gatewayCandidate, isMatrixGateway } from './unifiedPushRules';

/** How long registering waits for the distributor's endpoint. */
const ENDPOINT_WAIT_MS = 30_000;

/** Whether push goes through UnifiedPush: on Android with a distributor app installed. */
export function unifiedPushReady(): boolean {
  try {
    return UnifiedPush !== null && UnifiedPush.distributors().length > 0;
  } catch {
    return false;
  }
}

/** The gateway for `endpoint`: the distributor server's own, else UnifiedPush's public one. */
export async function gatewayFor(endpoint: string): Promise<string> {
  const candidate = gatewayCandidate(endpoint);

  if (!candidate) return FALLBACK_GATEWAY;

  try {
    const response = await fetch(candidate);

    return response.ok && isMatrixGateway(await response.json()) ? candidate : FALLBACK_GATEWAY;
  } catch {
    return FALLBACK_GATEWAY;
  }
}

function waitForEndpoint(): Promise<string> {
  const module = UnifiedPush;

  if (!module) return Promise.reject(new Error('UnifiedPush is not available'));

  const known = module.endpoint();

  if (known) return Promise.resolve(known);

  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      subscription.remove();
      reject(new Error('the distributor gave no endpoint'));
    }, ENDPOINT_WAIT_MS);

    const subscription = module.addListener('onEndpoint', ({ endpoint }) => {
      if (!endpoint) return;
      clearTimeout(timer);
      subscription.remove();
      resolve(endpoint);
    });
  });
}

/** Registers with the distributor and answers this device's endpoint and its gateway. */
export async function unifiedPushEndpoint(): Promise<{ endpoint: string; gateway: string }> {
  if (!UnifiedPush) throw new Error('UnifiedPush is not available');

  if (!(await UnifiedPush.register(t('app.name')))) throw new Error('no UnifiedPush distributor');

  const endpoint = await waitForEndpoint();

  return { endpoint, gateway: await gatewayFor(endpoint) };
}

/** Calls `changed` with the endpoint whenever the distributor gives one or takes it away. */
export function onEndpointChange(changed: (endpoint: string | null) => void): void {
  UnifiedPush?.addListener('onEndpoint', ({ endpoint }) => changed(endpoint));
}
