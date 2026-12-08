// Self-update UI (src/engine/selfUpdate.ts): the launch check that offers a newer release, the
// download's progress over the screen, and the Updates section of Settings → Info.

import { useEffect, useState } from 'react';
import { Alert, Linking, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import {
  backgroundCheck,
  checkForUpdate,
  DEFAULT_REPO,
  install,
  type Release,
  SelfUpdate,
  setUpdateRepo,
  skipVersion,
  updateRepo,
} from '../../engine/selfUpdate';
import { t } from '../../i18n';
import { font } from '../../theme/palette';
import { Divider, ListRow, ListSection, TextField } from '../components';
import { usePalette } from '../theme';

async function installNow(release: Release): Promise<void> {
  try {
    if (!(await install(release)))
      Alert.alert(t('mobile.update.title'), t('mobile.update.allow_install'));
  } catch (error) {
    const reason = error instanceof Error ? error.message : String(error);

    Alert.alert(t('mobile.update.title'), t('mobile.update.failed', { error: reason }));
  }
}

/** Asks whether to install `release` (or, without an APK, offers its page). */
export function offerUpdate(release: Release, installed: string): void {
  if (!release.apk) {
    Alert.alert(
      t('mobile.update.available_title'),
      t('mobile.update.no_apk', { version: release.version }),
      [
        { text: t('mobile.update.skip'), onPress: () => void skipVersion(release.version) },
        { text: t('mobile.update.later'), style: 'cancel' },
        { text: t('mobile.update.open_release'), onPress: () => void Linking.openURL(release.url) },
      ],
    );

    return;
  }

  Alert.alert(
    t('mobile.update.available_title'),
    t('mobile.update.available', { version: release.version, installed }),
    [
      { text: t('mobile.update.skip'), onPress: () => void skipVersion(release.version) },
      { text: t('mobile.update.later'), style: 'cancel' },
      { text: t('mobile.update.install'), onPress: () => void installNow(release) },
    ],
  );
}

/** The download's progress in percent, or null while none runs. */
function useDownloadProgress(): number | null {
  const [percent, setPercent] = useState<number | null>(null);
  useEffect(() => {
    if (!SelfUpdate) return;

    let timer: ReturnType<typeof setTimeout> | undefined;

    const subscription = SelfUpdate.addListener('onProgress', ({ received, total }) => {
      clearTimeout(timer);

      const value = total > 0 ? Math.floor((received * 100) / total) : 0;
      setPercent(value);
      // Hide once done, or if it stalls.
      timer = setTimeout(() => setPercent(null), value >= 100 ? 1500 : 30_000);
    });

    return () => {
      clearTimeout(timer);
      subscription.remove();
    };
  }, []);

  return percent;
}

/** Mounted once at the root: looks for an update after launch and shows a download's progress. */
export function UpdatePrompt() {
  const palette = usePalette();
  const insets = useSafeAreaInsets();
  const percent = useDownloadProgress();
  useEffect(() => {
    if (!SelfUpdate) return;

    const installed = SelfUpdate.installedVersion().name;

    const timer = setTimeout(() => {
      backgroundCheck()
        .then((release) => release && offerUpdate(release, installed))
        .catch(() => {});
    }, 5000);

    return () => clearTimeout(timer);
  }, []);

  if (percent === null) return null;

  return (
    <View
      pointerEvents="none"
      style={[styles.progress, { bottom: insets.bottom + 72, backgroundColor: palette.accent }]}
    >
      <Text style={[font.body, { color: '#fff' }]}>
        {t('mobile.update.downloading', { percent })}
      </Text>
    </View>
  );
}

/** Settings → Info: check now, and where updates come from. Nothing where self-update can't run. */
export function UpdatesSection() {
  const [checking, setChecking] = useState(false);
  const [repo, setRepo] = useState(DEFAULT_REPO);
  const [draft, setDraft] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    void updateRepo().then(setRepo);
  }, []);

  if (!SelfUpdate) return null;

  const check = async () => {
    setChecking(true);

    try {
      const result = await checkForUpdate();

      if (result.kind === 'available') offerUpdate(result.release, result.installed);
      else if (result.kind === 'current')
        Alert.alert(
          t('mobile.update.title'),
          t('mobile.update.current', { version: result.installed }),
        );
    } catch (e) {
      const reason = e instanceof Error ? e.message : String(e);

      Alert.alert(t('mobile.update.title'), t('mobile.update.failed', { error: reason }));
    } finally {
      setChecking(false);
    }
  };

  const save = async () => {
    try {
      setRepo(await setUpdateRepo(draft ?? ''));
      setDraft(null);
      setError(null);
    } catch {
      setError(t('mobile.update.invalid_repo'));
    }
  };

  return (
    <ListSection title={t('mobile.update.title')} footer={t('mobile.update.source_hint')}>
      <ListRow
        testID="update-check"
        icon="download"
        title={checking ? t('mobile.update.checking') : t('mobile.update.check')}
        onPress={checking ? undefined : () => void check()}
      />
      <Divider inset={16} />
      {draft === null ? (
        <ListRow
          testID="update-source"
          icon="link"
          title={t('mobile.update.source')}
          subtitle={repo}
          onPress={() => setDraft(repo)}
        />
      ) : (
        <View style={styles.edit}>
          <TextField
            testID="update-source-field"
            label={t('mobile.update.source')}
            value={draft}
            onChangeText={setDraft}
            placeholder={t('mobile.update.source_placeholder')}
            autoCapitalize="none"
            autoCorrect={false}
            returnKeyType="done"
            onSubmitEditing={() => void save()}
            error={error}
          />
          <ListRow
            testID="update-source-save"
            title={t('mobile.update.save')}
            onPress={() => void save()}
          />
        </View>
      )}
    </ListSection>
  );
}

const styles = StyleSheet.create({
  progress: {
    position: 'absolute',
    alignSelf: 'center',
    paddingHorizontal: 16,
    paddingVertical: 8,
    borderRadius: 18,
  },
  edit: { paddingHorizontal: 16, paddingTop: 8 },
});
