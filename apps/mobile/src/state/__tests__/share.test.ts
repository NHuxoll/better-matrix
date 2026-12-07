import { roomSummary } from '../../test/fixtures';
import { conversationShared, sharedAddress, sharedLink } from '../share';

describe('conversationShared', () => {
  it('a direct chat with one person should share the person', () => {
    const room = { ...roomSummary('!dm', 'Grace', 'Direct'), dm_users: ['@grace:x.org'] };

    expect(conversationShared(room)).toEqual({ kind: 'person', id: '@grace:x.org' });
  });

  it('a group room should share itself with its main address', () => {
    const room = { ...roomSummary('!r:x.org'), alias: '#rust:x.org' };

    expect(conversationShared(room)).toEqual({
      kind: 'room',
      id: '!r:x.org',
      alias: '#rust:x.org',
    });
  });

  it('the note to self should share nothing', () => {
    expect(
      conversationShared({ ...roomSummary('!n', 'Notes', 'Direct'), note_to_self: true }),
    ).toBe(null);
  });
});

describe('sharedAddress', () => {
  it('a room without an alias should be addressed by its ID', () => {
    expect(sharedAddress({ kind: 'room', id: '!r:x.org', alias: null })).toBe('!r:x.org');
  });
});

describe('sharedLink', () => {
  it('a person should be linked to by their Matrix ID', () => {
    expect(sharedLink({ kind: 'person', id: '@grace:x.org' }, '@ada:y.org')).toBe(
      'https://matrix.to/#/@grace:x.org',
    );
  });

  it('a room without an alias should route through the account’s server', () => {
    expect(sharedLink({ kind: 'room', id: '!r:x.org', alias: null }, '@ada:y.org')).toBe(
      'https://matrix.to/#/!r:x.org?via=y.org',
    );
  });
});
