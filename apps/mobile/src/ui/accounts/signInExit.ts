// Where the sign-in page goes once an account is signed in. An added account's page was pushed
// over the app, so it closes. The first account's page is the stack's only screen: guarding Home
// on accounts makes Home reachable but doesn't move there, so the page replaces itself with it.

/** How the sign-in page leaves, or `null` while it stays. */
export type SignInExit = 'back' | 'home' | null;

export function signInExit({
  done,
  canGoBack,
  signedIn,
}: {
  /** The sign-in finished. */
  done: boolean;
  /** A screen lies under the page. */
  canGoBack: boolean;
  /** An account is signed in, so Home is no longer guarded. */
  signedIn: boolean;
}): SignInExit {
  if (!done) return null;

  if (canGoBack) return 'back';

  return signedIn ? 'home' : null;
}
