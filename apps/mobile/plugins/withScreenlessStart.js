// Runs the app's JavaScript for a call or a reply that arrives while no screen is up (ADR 0010).
// Under the scene life cycle (Expo SDK 58) React Native starts only when a screen connects, and
// iOS launches the app for a CallKit answer, a VoIP push or a notification's reply without one,
// so nothing would carry them out until the app is opened (expo/expo#52878). The app delegate
// owns the React Native factory, which a module can't reach (its pod can't depend on Expo's), so
// this hands the module a way to start React Native without a screen: `ScreenlessStart.starter`
// (modules/system-notifications/ios/SystemNotificationsAppDelegate.swift). A screen connecting
// later uses the same JavaScript. Release builds only: debug builds start through the dev
// launcher, which picks the bundle.

const { WarningAggregator, withAppDelegate } = require('expo/config-plugins');

const NAME = 'withScreenlessStart';

const MARK = 'ScreenlessStart.starter';

const IMPORT = 'import React\n';

const FACTORY = '    reactNativeFactory = factory\n';

const STARTER = `    // Better Matrix: runs JavaScript for a call or reply that arrives with no screen up.
#if !DEBUG
    ScreenlessStart.starter = { [weak factory] in
      guard let factory, factory.rootViewFactory.value(forKey: "reactHost") == nil else { return false }
      factory.rootViewFactory.initializeReactHost(
        launchOptions: nil,
        bundleConfiguration: factory.bundleConfiguration,
        devMenuConfiguration: factory.devMenuConfiguration ?? RCTDevMenuConfiguration.default()
      )
      return true
    }
#endif
`;

/**
 * An app delegate an earlier version of this plugin wrote, brought up to date: a plain import of
 * the module and the `withLaunchOptions:` label, which Swift rejects with the SDK 58 template.
 */
function upgraded(contents) {
  return contents
    .replace(/^import SystemNotifications$/m, 'internal import SystemNotifications')
    .replace(
      'initializeReactHost(\n        withLaunchOptions:',
      'initializeReactHost(\n        launchOptions:',
    );
}

/** The app delegate with the starter handed over, or brought up to date when it is there. */
function withStarter(contents) {
  if (contents.includes(MARK)) return upgraded(contents);

  if (!contents.includes(IMPORT) || !contents.includes(FACTORY)) {
    WarningAggregator.addWarningIOS(
      NAME,
      'The AppDelegate is not the SDK 58 template: calls and replies with no screen up wait until the app opens.',
    );

    return contents;
  }

  return (
    contents
      // The app target's generated code imports the module `internal`; Swift rejects a plain
      // import of it next to that ("ambiguous implicit access level").
      .replace(IMPORT, `${IMPORT}internal import SystemNotifications\n`)
      .replace(FACTORY, `${FACTORY}${STARTER}`)
  );
}

module.exports = function withScreenlessStart(config) {
  return withAppDelegate(config, (config) => {
    if (config.modResults.language === 'swift') {
      config.modResults.contents = withStarter(config.modResults.contents);
    } else {
      WarningAggregator.addWarningIOS(NAME, 'The AppDelegate is not Swift.');
    }

    return config;
  });
};

module.exports.withStarter = withStarter;
