// UnifiedPush's rules, pure so they are tested without the native module: what a push says
// (the homeserver's notify body, `event_id_only`), and where the pushers post (the distributor
// server's Matrix gateway, found from the endpoint as the UnifiedPush spec describes).

import { z } from 'zod';

import { NOTIFY_PATH } from './pushRules';

/** UnifiedPush's public Matrix gateway, for distributor servers without one of their own. */
export const FALLBACK_GATEWAY = `https://matrix.gateway.unifiedpush.org${NOTIFY_PATH}`;

/** A push's data as the push task reads it (`targetOfPush`). */
export interface PushData {
  account: string;
  room_id: string;
  event_id: string;
  unread: number | null;
}

const notify = z.object({
  notification: z.object({
    event_id: z.string().min(1),
    room_id: z.string().min(1),
    counts: z.object({ unread: z.number().optional() }).optional(),
    devices: z
      .array(
        z.object({
          data: z.object({ default_payload: z.object({ account: z.string().min(1) }) }).optional(),
        }),
      )
      .min(1),
  }),
});

/** The data of one push, from the message the distributor delivered; null when it names no event. */
export function pushDataOf(message: string): PushData | null {
  let json: unknown;

  try {
    json = JSON.parse(message);
  } catch {
    return null;
  }

  const parsed = notify.safeParse(json);

  if (!parsed.success) return null;

  const n = parsed.data.notification;
  const account = n.devices.map((d) => d.data?.default_payload.account).find(Boolean);

  return account
    ? { account, room_id: n.room_id, event_id: n.event_id, unread: n.counts?.unread ?? null }
    : null;
}

/** Where the distributor server would have its Matrix gateway: `NOTIFY_PATH` on the endpoint's host. */
export function gatewayCandidate(endpoint: string): string | null {
  try {
    return `${new URL(endpoint).origin}${NOTIFY_PATH}`;
  } catch {
    return null;
  }
}

/** Whether a GET on the candidate answered as a Matrix gateway (`{"unifiedpush":{"gateway":"matrix"}}`). */
export const isMatrixGateway = z
  .object({ unifiedpush: z.object({ gateway: z.literal('matrix') }) })
  .transform(() => true)
  .catch(false).parse;
