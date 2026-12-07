// Sharing a person or a room, as the desktop shares them (apps/desktop/src/state/share.rs): their
// address (a Matrix ID, a room's main alias, else its ID) and the matrix.to link any Matrix app
// opens.

import type { RoomSummary } from '@better-matrix/matrix-native/types';

import { mentionLink, roomShareLink } from './permalinks';

/** What the user shares. */
export type Shared =
  | { kind: 'person'; id: string }
  | { kind: 'room'; id: string; alias: string | null };

/**
 * What sharing a conversation shares: a direct chat with one person shares the person (a link to
 * the chat opens only for the two of them); the note to self shares nothing.
 */
export function conversationShared(room: RoomSummary): Shared | null {
  if (room.note_to_self) return null;
  const [person, ...others] = room.dm_users;

  if (room.kind === 'Direct' && person !== undefined && others.length === 0)
    return { kind: 'person', id: person };

  return { kind: 'room', id: room.room_id, alias: room.alias };
}

/** Its address: the Matrix ID, or the room's main alias, else its ID. */
export function sharedAddress(shared: Shared): string {
  return shared.kind === 'room' ? (shared.alias ?? shared.id) : shared.id;
}

/** The link to it that any Matrix app opens; a room without an alias routes through `account`'s server. */
export function sharedLink(shared: Shared, account: string): string {
  return shared.kind === 'room'
    ? roomShareLink(shared.id, shared.alias, account)
    : mentionLink(shared.id);
}
