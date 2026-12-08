// app.json, with what a release build of the Android APK sets through the environment (the
// release workflow's Android job; ADR 0010, Self-update). Without these, app.json stands as it is,
// so EAS builds keep their own versioning.
//
//   BM_VERSION        the release's version, e.g. 0.1.6; also gives the versionCode
//   BM_BUILD          0-99, a rebuild of the same version (default 0)
//   BM_UPDATE_REPO    owner/repo the app looks for updates in (default m43i/better-matrix)
//   BM_KEYSTORE, BM_KEYSTORE_PASSWORD, BM_KEY_ALIAS, BM_KEY_PASSWORD: release signing
//                     (plugins/withReleaseSigning.js)

const DEFAULT_UPDATE_REPO = 'm43i/better-matrix';

/** 1.2.3 → 1020300: two digits each for minor, patch and rebuilds; a pre-release's suffix counts as its release. */
function versionCode(version, build) {
  const [major = 0, minor = 0, patch = 0] = version
    .replace(/-.*$/, '')
    .split('.')
    .map((n) => Number.parseInt(n, 10) || 0);

  return major * 1_000_000 + minor * 10_000 + patch * 100 + build;
}

module.exports = ({ config }) => {
  const version = process.env.BM_VERSION;

  const build = Math.min(99, Number.parseInt(process.env.BM_BUILD ?? '0', 10) || 0);

  const released = version
    ? {
        version,
        android: { ...config.android, versionCode: versionCode(version, build) },
      }
    : {};

  return {
    ...config,
    ...released,
    extra: {
      ...config.extra,
      updateRepo: process.env.BM_UPDATE_REPO || DEFAULT_UPDATE_REPO,
    },
    plugins: [...(config.plugins ?? []), './plugins/withReleaseSigning'],
  };
};
