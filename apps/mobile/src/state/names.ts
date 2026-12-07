import type { RoomSummary } from '@better-matrix/matrix-native/types';

/** The name formats the General settings offer, as the desktop saves them. */
export type NameFormatPreset =
  | 'as_set'
  | 'comma_to_space'
  | 'comma_swap'
  | 'space_swap'
  | 'space_to_comma';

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
];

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
 * What a call's stage is titled: the room's name, else (a direct chat with none) the other
 * person's ID, else the room's, so the title is never blank.
 */
export function callTitle(
  room: RoomSummary | undefined,
  roomId: string,
  format: NameFormat,
): string {
  return (room && roomName(room, format).trim()) || room?.dm_users[0] || roomId;
}

/** Keep a mention's leading @ with the displayed name. */
export function mentionName(label: string, userId: string, format: NameFormat): string {
  if (label === userId || label === `@${userId}`) return label;

  if (!label.startsWith('@')) return personName(label, format);

  return `@${personName(label.slice(1), format)}`;
}
