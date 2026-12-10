import type { CallInfo, RoomSummary } from '@better-matrix/matrix-native/types';

import { t, tp } from '../i18n';

/** The name formats the General settings offer, as the desktop saves them. */
export type NameFormatPreset =
  | 'as_set'
  | 'comma_to_space'
  | 'comma_swap'
  | 'space_swap'
  | 'space_to_comma'
  | 'leet';

/**
 * How people's display names show on this device: as set, reordered by a preset, or rewritten by
 * the user's own regular expression (its first match, `$1`, `$2` standing for its groups).
 */
export type NameFormat = { kind: NameFormatPreset } | ({ kind: 'custom' } & CustomNames);

/** A custom name format's pattern and replacement. */
export interface CustomNames {
  pattern: string;
  replacement: string;
}

export const AS_SET: NameFormat = { kind: 'as_set' };

/** The presets in the order the settings list them: as set first. */
export const NAME_FORMAT_PRESETS: readonly NameFormatPreset[] = [
  'as_set',
  'comma_to_space',
  'comma_swap',
  'space_swap',
  'space_to_comma',
  'leet',
];

/** The letters the leetspeak format swaps for look-alike digits. */
const LEET = new Map([
  ['a', '4'],
  ['b', '8'],
  ['e', '3'],
  ['g', '9'],
  ['i', '1'],
  ['l', '1'],
  ['o', '0'],
  ['s', '5'],
  ['t', '7'],
]);

function leetLetter(letter: string): string {
  return LEET.get(letter.toLowerCase()) ?? letter;
}

/** A "Last, First" name's two parts, trimmed: exactly one comma, with words on both sides. */
function lastCommaFirst(name: string): [string, string] | null {
  const comma = name.indexOf(',');

  if (comma < 0 || comma !== name.lastIndexOf(',')) return null;
  const last = name.slice(0, comma).trim();
  const first = name.slice(comma + 1).trim();

  return last && first ? [last, first] : null;
}

/** A "First Last" name's parts: the last word is the last name, the words before it the first. */
function firstSpaceLast(name: string): [string, string] | null {
  const trimmed = name.trim();

  if (trimmed.includes(',')) return null;
  const match = /^(.*\S)\s+(\S+)$/su.exec(trimmed);

  return match?.[1] && match[2] ? [match[1], match[2]] : null;
}

const compiled = new Map<string, RegExp | null>();

/** `pattern` as a regular expression, or null when it isn't one. */
export function nameRegex(pattern: string): RegExp | null {
  const known = compiled.get(pattern);

  if (known !== undefined) return known;
  let regex: RegExp | null;

  try {
    regex = new RegExp(pattern, 'u');
  } catch {
    regex = null;
  }

  compiled.set(pattern, regex);

  return regex;
}

/**
 * The custom format the fields hold, or null when the pattern isn't a regular expression. An
 * empty pattern changes no names.
 */
export function customNameFormat(pattern: string, replacement: string): NameFormat | null {
  return pattern && !nameRegex(pattern) ? null : { kind: 'custom', pattern, replacement };
}

/** Format a person's name for display while keeping the Matrix profile and user ID intact. */
export function personName(name: string, format: NameFormat): string {
  if (!name || (name.startsWith('@') && name.includes(':'))) return name;

  switch (format.kind) {
    case 'as_set':
      return name;
    case 'comma_to_space': {
      const parts = lastCommaFirst(name);

      return parts ? `${parts[1]} ${parts[0]}` : name;
    }

    case 'comma_swap': {
      const parts = lastCommaFirst(name);

      return parts ? `${parts[1]}, ${parts[0]}` : name;
    }

    case 'space_swap': {
      const parts = firstSpaceLast(name);

      return parts ? `${parts[1]} ${parts[0]}` : name;
    }

    case 'space_to_comma': {
      const parts = firstSpaceLast(name);

      return parts ? `${parts[1]}, ${parts[0]}` : name;
    }

    case 'leet':
      return name.replace(/[abegilost]/giu, leetLetter);

    case 'custom': {
      const regex = format.pattern ? nameRegex(format.pattern) : null;

      if (!regex) return name;
      let shown: string;

      try {
        shown = name.replace(regex, format.replacement);
      } catch {
        // A pattern that backtracks past the engine's limit throws as it runs: as set, then.
        return name;
      }

      // A pattern that empties a name would leave a blank where the person was.
      return shown.trim() ? shown : name;
    }
  }
}

/** A direct chat can take its name from the other person. Explicit room names are kept as typed. */
export function roomName(room: RoomSummary, format: NameFormat): string {
  return room.name_from_member ? personName(room.name, format) : room.name;
}

/**
 * What a call's stage is titled: a group room's name; in a direct chat, the people in the call as
 * the user's name format shows them (the person called, while it rings out), else the chat's
 * name; else the other person's ID or the room's, so the title is never blank.
 */
export function callTitle(
  room: RoomSummary | undefined,
  call: Pick<CallInfo, 'room_id' | 'participants'>,
  format: NameFormat,
): string {
  if (room?.kind === 'Direct' && !room.note_to_self) {
    // Someone in the call from two devices is one person.
    const once = call.participants.filter(
      (p, i, all) => all.findIndex((q) => q.person.id === p.person.id) === i,
    );

    const people = once
      .map((p) => personName(p.person.name.trim() || p.person.id, format).trim())
      .filter((name) => name !== '');

    if (people.length > 0) return peopleNames(people);
  }

  return (room && roomName(room, format).trim()) || room?.dm_users[0] || call.room_id;
}

/** A few people's names in a line: "Ada", "Ada and Grace", "Ada, Grace and Alan", "…and 2 more". */
export function peopleNames(names: readonly string[]): string {
  const [first = '', second = '', third = ''] = names;

  switch (names.length) {
    case 0:
    case 1:
      return first;
    case 2:
      return t('mobile.calls.title_two', { first, second });
    case 3:
      return t('mobile.calls.title_three', { first, second, third });
    default:
      return tp('mobile.calls.title_many', names.length - 2, { first, second });
  }
}

/** Keep a mention's leading @ with the displayed name. */
export function mentionName(label: string, userId: string, format: NameFormat): string {
  if (label === userId || label === `@${userId}`) return label;

  if (!label.startsWith('@')) return personName(label, format);

  return `@${personName(label.slice(1), format)}`;
}
