// GitHub releases as self-update reads them (src/engine/selfUpdate.ts): where updates come from,
// which version is newer, and which asset of a release is the Android build. Pure, so it is
// tested without the native module.

import { z } from 'zod';

export interface Release {
  /** The tag without a leading `v`. */
  version: string;
  tag: string;
  /** The release's page, for its notes. */
  url: string;
  notes: string;
  apk: { name: string; url: string; size: number; sha256: string | null } | null;
}

/** `owner/repo` from that or a github.com link; '' for an empty input, null when it is neither. */
export function parseRepo(input: string): string | null {
  const trimmed = input
    .trim()
    .replace(/^https?:\/\/(www\.)?github\.com\//, '')
    .replace(/\/+$/, '')
    .replace(/\.git$/, '');

  if (trimmed === '') return '';

  const match = /^([\w.-]+)\/([\w.-]+)$/.exec(trimmed);

  return match ? `${match[1]}/${match[2]}` : null;
}

/** -1, 0 or 1 as `a` is older than, equal to or newer than `b` (dotted numbers; suffixes ignored). */
export function compareVersions(a: string, b: string): number {
  const parts = (v: string) =>
    v
      .replace(/^v/, '')
      .replace(/[-+].*$/, '')
      .split('.')
      .map((n) => Number.parseInt(n, 10) || 0);

  const x = parts(a);
  const y = parts(b);

  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const d = (x[i] ?? 0) - (y[i] ?? 0);

    if (d !== 0) return d < 0 ? -1 : 1;
  }

  return 0;
}

const gitHubRelease = z.object({
  tag_name: z.string(),
  html_url: z.string(),
  body: z.string().nullable().catch(null),
  assets: z.array(
    z.object({
      name: z.string(),
      browser_download_url: z.string(),
      size: z.number(),
      digest: z.string().nullable().optional(),
    }),
  ),
});

/** Prefers an Android, universal or arm64 build when a release carries several APKs. */
function score(name: string): number {
  return (
    (/android/i.test(name) ? 4 : 0) +
    (/universal/i.test(name) ? 2 : 0) +
    (/arm64/i.test(name) ? 1 : 0)
  );
}

/** A release from GitHub's REST answer (`GET /repos/{repo}/releases/latest`); throws on another shape. */
export const releaseOf = gitHubRelease.transform((body): Release => {
  const apks = body.assets.filter((a) => a.name.toLowerCase().endsWith('.apk'));
  const asset = apks.toSorted((a, b) => score(b.name) - score(a.name))[0];

  return {
    version: body.tag_name.replace(/^v/, ''),
    tag: body.tag_name,
    url: body.html_url,
    notes: body.body ?? '',
    apk: asset
      ? {
          name: asset.name,
          url: asset.browser_download_url,
          size: asset.size,
          sha256: asset.digest?.startsWith('sha256:') ? asset.digest.slice(7) : null,
        }
      : null,
  };
}).parse;
