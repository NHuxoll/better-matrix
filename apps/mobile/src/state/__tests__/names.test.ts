import { roomSummary } from '../../test/fixtures';
import {
  callTitle,
  customNameFormat,
  type NameFormat,
  mentionName,
  personName,
  roomName,
} from '../names';

const AS_SET: NameFormat = { kind: 'as_set' };

const COMMA_SWAP: NameFormat = { kind: 'comma_swap' };

const custom = (pattern: string, replacement: string): NameFormat => ({
  kind: 'custom',
  pattern,
  replacement,
});

describe('personName', () => {
  it('should preserve the original name when names show as set', () => {
    expect(personName('Hopper, Grace', AS_SET)).toBe('Hopper, Grace');
  });

  it('should swap both parts of a matching name and keep the comma', () => {
    expect(personName('  García Márquez, Gabriel José  ', COMMA_SWAP)).toBe(
      'Gabriel José, García Márquez',
    );
  });

  it('should show last comma first as first last', () => {
    expect(personName('Hopper, Grace', { kind: 'comma_to_space' })).toBe('Grace Hopper');
  });

  it('should put the last word first in the space swap', () => {
    expect(personName('Grace Brewster Hopper', { kind: 'space_swap' })).toBe(
      'Hopper Grace Brewster',
    );
  });

  it('should show first last as last comma first', () => {
    expect(personName(' Grace  Hopper ', { kind: 'space_to_comma' })).toBe('Hopper, Grace');
  });

  it.each([
    'Grace Hopper',
    'Hopper,',
    ', Grace',
    'Hopper, Grace, Jr.',
    '@hopper,grace:example.org',
  ])('should keep %s as entered in the comma formats', (name) =>
    expect(personName(name, COMMA_SWAP)).toBe(name),
  );

  it.each(['Grace', 'Hopper, Grace', '@grace hopper:example.org'])(
    'should keep %s as entered in the space formats',
    (name) => expect(personName(name, { kind: 'space_swap' })).toBe(name),
  );

  it('should replace the first match of a custom pattern with its groups', () => {
    const format = custom('^(\\w+)\\s+(\\w+)$', '$2, $1');
    expect([personName('Grace Hopper', format), personName('Grace B Hopper', format)]).toEqual([
      'Hopper, Grace',
      'Grace B Hopper',
    ]);
  });

  it('should end a custom group number where its digits do', () => {
    expect(personName('Grace', custom('(\\w+)', '$1x'))).toBe('Gracex');
  });

  it('should leave names alone when the custom pattern is empty or invalid', () => {
    expect([
      personName('Grace Hopper', custom('', '$1')),
      personName('Grace Hopper', custom('(unclosed', '$1')),
    ]).toEqual(['Grace Hopper', 'Grace Hopper']);
  });

  it('should read dollar forms as the desktop does', () => {
    expect([
      personName('Jane', custom('^(Jane)$', '$10 Jr.')),
      personName('Doe, Jane', custom('(\\S+), (\\S+)', '$2 [$&] $$ $0 $team $3')),
      personName('Jane Doe Jr', custom('(?<last>Doe)', "$<last>|$`|$'")),
    ]).toEqual(['Jane0 Jr.', 'Jane [Doe, Jane] $ $0 $team $3', 'Jane Doe|Jane | Jr Jr']);
  });

  it('should show a name as set when the custom pattern throws as it runs', () => {
    const replace = jest.spyOn(String.prototype, 'replace').mockImplementationOnce(() => {
      throw new RangeError('Maximum regex stack depth reached');
    });

    expect(personName('Grace Hopper', custom('^(\\w+)', '$1'))).toBe('Grace Hopper');
    replace.mockRestore();
  });

  it('should leave a missing name empty', () => {
    expect(personName('', custom('^(.*)$', '[$1]'))).toBe('');
  });

  it('should show a name as set when the custom pattern would empty it', () => {
    expect(personName('Grace Hopper', custom('.*', ''))).toBe('Grace Hopper');
  });

  it('should swap every look-alike letter for its digit in leetspeak', () => {
    expect(personName('Anna Müller', { kind: 'leet' })).toBe('4nn4 Mü113r');
  });

  it('should leave a user ID alone in leetspeak', () => {
    expect(personName('@alice:example.org', { kind: 'leet' })).toBe('@alice:example.org');
  });
});

describe('customNameFormat', () => {
  it('should refuse a pattern that is not a regular expression', () => {
    expect(customNameFormat('(unclosed', '')).toBeNull();
  });

  it('should accept an empty pattern, which changes no names', () => {
    expect(customNameFormat('', '$1')).toEqual({ kind: 'custom', pattern: '', replacement: '$1' });
  });
});

describe('roomName', () => {
  it('should show the reordered name of a direct chat partner without changing the room summary', () => {
    const room = { ...roomSummary('!dm:x', 'Hopper, Grace', 'Direct'), name_from_member: true };
    expect(roomName(room, COMMA_SWAP)).toBe('Grace, Hopper');
    expect(room.name).toBe('Hopper, Grace');
  });

  it('should leave an explicitly named direct chat alone', () => {
    const room = roomSummary('!dm:x', 'Design, Support', 'Direct');
    expect(roomName(room, COMMA_SWAP)).toBe('Design, Support');
  });
});

describe('callTitle', () => {
  const call = (...names: string[]) => ({
    room_id: '!dm:x',
    participants: names.map((name, i) => ({
      key: `@p${i}:x`,
      person: { id: `@p${i}:x`, name, avatar: null },
      muted: false,
      camera: null,
      screen: null,
    })),
  });

  const direct = { ...roomSummary('!dm:x', 'Grace Hopper', 'Direct'), dm_users: ['@grace:x'] };

  it('should title a group call with its room name', () => {
    expect(callTitle(roomSummary('!r:x', 'Design'), call('Grace Hopper'), AS_SET)).toBe('Design');
  });

  it('should title a direct call with the person in it', () => {
    expect(callTitle({ ...direct, name: 'Our chat' }, call('Grace Hopper'), AS_SET)).toBe(
      'Grace Hopper',
    );
  });

  it('should show the person’s name in the user’s name format', () => {
    expect(callTitle(direct, call('Hopper, Grace'), COMMA_SWAP)).toBe('Grace, Hopper');
  });

  it('should name someone in the call from two devices once', () => {
    const twice = call('Grace', 'Grace');
    const [first, second] = twice.participants;
    const participants = first && second ? [first, { ...second, person: first.person }] : [];
    expect(callTitle(direct, { ...twice, participants }, AS_SET)).toBe('Grace');
  });

  it('should title a direct call with two people in it with both names', () => {
    expect(callTitle(direct, call('Grace', 'Alan'), AS_SET)).toBe('Grace and Alan');
  });

  it('should title a direct call with many people in it with two names and a count', () => {
    expect(callTitle(direct, call('Grace', 'Alan', 'Kai', 'Ada'), AS_SET)).toBe(
      'Grace, Alan and 2 more',
    );
  });

  it('should title a direct call nobody joined yet with the chat’s name', () => {
    expect(callTitle(direct, call(), AS_SET)).toBe('Grace Hopper');
  });

  it('should title a call in an unnamed direct chat with the other person’s ID', () => {
    expect(callTitle({ ...direct, name: '' }, call(), AS_SET)).toBe('@grace:x');
  });

  it('should title a call in a room not yet known with its ID', () => {
    expect(callTitle(undefined, call(), AS_SET)).toBe('!dm:x');
  });
});

describe('mentionName', () => {
  it('should keep the mention prefix with the displayed name', () => {
    expect(mentionName('@Hopper, Grace', '@grace:x', COMMA_SWAP)).toBe('@Grace, Hopper');
  });

  it('should keep the user ID when there is no display label', () => {
    const id = '@hopper,grace:example.org';
    expect(mentionName(id, id, COMMA_SWAP)).toBe(id);
  });

  it('should reorder a mention label whose display name contains a colon', () => {
    expect(mentionName('@Hopper: Ops, Grace', '@grace:x', COMMA_SWAP)).toBe('@Grace, Hopper: Ops');
  });
});
