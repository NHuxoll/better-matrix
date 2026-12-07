const { withStarter } = require('../withScreenlessStart');

/** The parts of the SDK 58 Swift app delegate the plugin edits. */
const TEMPLATE = `import Expo
import React
import ReactAppDependencyProvider

class AppDelegate: ExpoAppDelegate {
  override func application() -> Bool {
    reactNativeFactory = factory
    return true
  }
}
`;

it('should import the module internal and use the launchOptions label', () => {
  const contents = withStarter(TEMPLATE);

  expect(contents).toContain('\ninternal import SystemNotifications\n');
  expect(contents).toContain('launchOptions: nil');
  expect(contents).not.toContain('withLaunchOptions');
});

it('should leave an app delegate it already handled as it is', () => {
  const once = withStarter(TEMPLATE);

  expect(withStarter(once)).toBe(once);
});

it('should bring up to date what an earlier version wrote', () => {
  const earlier = withStarter(TEMPLATE)
    .replace('internal import SystemNotifications', 'import SystemNotifications')
    .replace('launchOptions: nil', 'withLaunchOptions: nil');

  expect(withStarter(earlier)).toBe(withStarter(TEMPLATE));
});
