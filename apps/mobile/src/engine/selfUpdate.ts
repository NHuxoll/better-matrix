// Self-update for Android builds made outside the app stores. The app reads the latest release of
// a GitHub repository (by default the one named at build time, `extra.updateRepo` in
// app.config.js; changeable in Settings → Info). A release whose tag is newer than the installed
// version counts as an update: it installs when the release carries an .apk, otherwise the app
// only says it's out. The download is checked against the SHA-256 GitHub reports for the asset,
// and Android itself only accepts an APK signed with the same key as the installed app.

import Constants from 'expo-constants';
import * as SecureStore from 'expo-secure-store';
import { z } from 'zod';

import { SelfUpdate } from '../../modules/self-update';
import { compareVersions, parseRepo, type Release, releaseOf } from './releases';

export { SelfUpdate };

export type { Release };

const KEY_REPO = 'self_update.repo';

const KEY_LAST_CHECK = 'self_update.last_check';

const KEY_SKIPPED = 'self_update.skipped';

/** How often the app looks by itself. */
const CHECK_EVERY_MS = 6 * 60 * 60 * 1000;

export const DEFAULT_REPO: string = z
  .string()
  .min(1)
  .catch('m43i/better-matrix')
  .parse(Constants.expoConfig?.extra?.updateRepo);

export type CheckResult =
  | { kind: 'unsupported' }
  | { kind: 'current'; installed: string; latest: string }
  | { kind: 'available'; installed: string; release: Release };

export async function updateRepo(): Promise<string> {
  return (await SecureStore.getItemAsync(KEY_REPO)) || DEFAULT_REPO;
}

/** Sets where updates come from: `owner/repo` or a github.com link; empty restores the default. */
export async function setUpdateRepo(input: string): Promise<string> {
  const repo = parseRepo(input);

  if (repo === null) throw new Error('not a GitHub repository');

  if (repo === DEFAULT_REPO || repo === '') await SecureStore.deleteItemAsync(KEY_REPO);
  else await SecureStore.setItemAsync(KEY_REPO, repo);

  return repo || DEFAULT_REPO;
}

/** The repository's latest (non-draft, non-prerelease) release. */
export async function latestRelease(repo: string): Promise<Release> {
  const response = await fetch(`https://api.github.com/repos/${repo}/releases/latest`, {
    headers: { Accept: 'application/vnd.github+json' },
  });

  if (!response.ok) {
    throw new Error(
      response.status === 404
        ? `${repo} has no releases`
        : `GitHub answered ${response.status} for ${repo}`,
    );
  }

  return releaseOf(await response.json());
}

export async function checkForUpdate(): Promise<CheckResult> {
  if (!SelfUpdate) return { kind: 'unsupported' };

  const installed = SelfUpdate.installedVersion().name;
  const release = await latestRelease(await updateRepo());

  await SecureStore.setItemAsync(KEY_LAST_CHECK, String(Date.now()));

  return compareVersions(release.version, installed) > 0
    ? { kind: 'available', installed, release }
    : { kind: 'current', installed, latest: release.version };
}

/** The check at launch: at most every few hours, and quiet about a version the user skipped. */
export async function backgroundCheck(): Promise<Release | null> {
  if (!SelfUpdate) return null;

  const last = Number((await SecureStore.getItemAsync(KEY_LAST_CHECK)) ?? 0);

  if (Date.now() - last < CHECK_EVERY_MS) return null;

  const result = await checkForUpdate();

  if (result.kind !== 'available') return null;

  const skipped = await SecureStore.getItemAsync(KEY_SKIPPED);

  return skipped === result.release.version ? null : result.release;
}

export async function skipVersion(version: string): Promise<void> {
  await SecureStore.setItemAsync(KEY_SKIPPED, version);
}

/**
 * Downloads the release's APK and opens Android's installer on it. False when the user first has
 * to allow "Install unknown apps" for Better Matrix (that screen is opened for them).
 */
export async function install(release: Release): Promise<boolean> {
  if (!SelfUpdate || !release.apk) return false;

  if (!SelfUpdate.canInstall()) {
    SelfUpdate.openInstallSettings();

    return false;
  }

  await SelfUpdate.downloadAndInstall(release.apk.url, release.apk.sha256);

  return true;
}
