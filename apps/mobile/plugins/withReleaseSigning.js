// Signs release builds with the key named by BM_KEYSTORE (and its passwords), so every build
// can update the one before it. Without BM_KEYSTORE, release builds keep Expo's debug signing.

const { withAppBuildGradle } = require('expo/config-plugins');

const BLOCK = `
        release {
            if (System.getenv('BM_KEYSTORE')) {
                storeFile file(System.getenv('BM_KEYSTORE'))
                storePassword System.getenv('BM_KEYSTORE_PASSWORD')
                keyAlias System.getenv('BM_KEY_ALIAS')
                keyPassword System.getenv('BM_KEY_PASSWORD') ?: System.getenv('BM_KEYSTORE_PASSWORD')
            }
        }`;

module.exports = function withReleaseSigning(config) {
  return withAppBuildGradle(config, (config) => {
    let gradle = config.modResults.contents;

    if (!gradle.includes("System.getenv('BM_KEYSTORE')")) {
      gradle = gradle.replace(/signingConfigs\s*\{/, (m) => `${m}${BLOCK}`);
      // The release build type: use the release key when there is one.
      gradle = gradle.replace(
        /(buildTypes\s*\{[\s\S]*?release\s*\{[\s\S]*?)signingConfig signingConfigs\.debug/,
        "$1signingConfig System.getenv('BM_KEYSTORE') ? signingConfigs.release : signingConfigs.debug",
      );
    }

    config.modResults.contents = gradle;

    return config;
  });
};
