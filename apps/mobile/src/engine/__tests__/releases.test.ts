import { compareVersions, parseRepo, releaseOf } from '../releases';

describe('compareVersions', () => {
  it('a newer patch release should count as newer', () => {
    expect(compareVersions('0.1.6', '0.1.5')).toBe(1);
  });

  it('a tag with a leading v should equal the same plain version', () => {
    expect(compareVersions('v0.1.5', '0.1.5')).toBe(0);
  });

  it('numbers should compare numerically, not as text', () => {
    expect(compareVersions('0.1.10', '0.1.9')).toBe(1);
  });

  it('an older minor release should count as older', () => {
    expect(compareVersions('0.1.9', '0.2.0')).toBe(-1);
  });

  it('a suffix should be ignored', () => {
    expect(compareVersions('0.2.0-rc1', '0.2.0')).toBe(0);
  });
});

describe('parseRepo', () => {
  it('owner/repo should be kept as it is', () => {
    expect(parseRepo('m43i/better-matrix')).toBe('m43i/better-matrix');
  });

  it('a github.com link should become owner/repo', () => {
    expect(parseRepo('https://github.com/m43i/better-matrix.git/')).toBe('m43i/better-matrix');
  });

  it('an empty input should mean the default', () => {
    expect(parseRepo('  ')).toBe('');
  });

  it('a single word should be rejected', () => {
    expect(parseRepo('better-matrix')).toBeNull();
  });
});

describe('releaseOf', () => {
  const asset = (name: string) => ({
    name,
    browser_download_url: `https://example.org/${name}`,
    size: 1,
    digest: 'sha256:abc',
  });

  it('the Android APK should be picked over other assets', () => {
    const release = releaseOf({
      tag_name: 'v0.1.6',
      html_url: 'https://example.org/r',
      body: null,
      assets: [asset('better-matrix.dmg'), asset('app.apk'), asset('better-matrix-android.apk')],
    });

    expect(release.apk?.name).toBe('better-matrix-android.apk');
  });

  it('the asset digest should become its SHA-256', () => {
    const release = releaseOf({
      tag_name: 'v0.1.6',
      html_url: 'https://example.org/r',
      body: '',
      assets: [asset('a.apk')],
    });

    expect(release.apk?.sha256).toBe('abc');
  });

  it('a release without an APK should have none', () => {
    const release = releaseOf({ tag_name: 'v0.1.6', html_url: 'x', body: '', assets: [] });

    expect(release.apk).toBeNull();
  });

  it('the version should drop the tag leading v', () => {
    const release = releaseOf({ tag_name: 'v0.1.6', html_url: 'x', body: '', assets: [] });

    expect(release.version).toBe('0.1.6');
  });
});
