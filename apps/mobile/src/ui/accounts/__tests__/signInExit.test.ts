import { signInExit } from '../signInExit';

describe('signInExit', () => {
  it('should stay while the sign-in runs', () => {
    expect(signInExit({ done: false, canGoBack: true, signedIn: true })).toBeNull();
  });

  it('should close the page of an added account', () => {
    expect(signInExit({ done: true, canGoBack: true, signedIn: true })).toBe('back');
  });

  it('should open Home after the first account signs in', () => {
    expect(signInExit({ done: true, canGoBack: false, signedIn: true })).toBe('home');
  });

  it('should wait for the account before leaving the only screen', () => {
    expect(signInExit({ done: true, canGoBack: false, signedIn: false })).toBeNull();
  });
});
