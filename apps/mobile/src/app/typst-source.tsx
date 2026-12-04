import * as Clipboard from 'expo-clipboard';
import { useLocalSearchParams } from 'expo-router';
import { useState } from 'react';
import { Platform, ScrollView, StyleSheet, Text, View } from 'react-native';

import { t } from '../i18n';
import { findMessage, typstSource } from '../state/messages';
import { useStore } from '../state/react';
import { timeline } from '../state/selectors';
import { roomKey, threadKey } from '../state/timeline';
import { font } from '../theme/palette';
import { EmptyState, ListRow, ListSection } from '../ui/components';
import { usePalette } from '../ui/theme';

const MONO = Platform.select({ ios: 'Menlo', default: 'monospace' });

export default function TypstSourceScreen() {
  const { account, roomId, eventId, thread } = useLocalSearchParams<{
    account: string;
    roomId: string;
    eventId: string;
    thread?: string;
  }>();

  const palette = usePalette();
  const [copied, setCopied] = useState(false);
  const key = thread ? threadKey(roomId, thread) : roomKey(roomId);

  const source = useStore((s) =>
    typstSource(findMessage(timeline(s, account, key).entries, eventId)),
  );

  if (source === undefined) {
    return <EmptyState icon="info" title={t('mobile.conversation.message_missing')} />;
  }

  return (
    <ScrollView
      testID="typst-source"
      style={{ backgroundColor: palette.bg }}
      contentContainerStyle={styles.sheet}
    >
      <Text style={[font.header, { color: palette.text }]}>{t('typst.source')}</Text>
      <ListSection>
        <ListRow
          testID="typst-source-copy"
          icon="copy"
          title={copied ? t('typst.source_copied') : t('actions.copy_code')}
          chevron={false}
          onPress={() => {
            void Clipboard.setStringAsync(source).then(setCopied, () => setCopied(false));
          }}
        />
      </ListSection>
      <View
        style={[styles.code, { backgroundColor: palette.surface, borderColor: palette.divider }]}
      >
        <Text selectable style={[font.body, { color: palette.text, fontFamily: MONO }]}>
          {source}
        </Text>
      </View>
    </ScrollView>
  );
}

const styles = StyleSheet.create({
  sheet: { padding: 16, gap: 14, paddingBottom: 40 },
  code: { padding: 12, borderRadius: 10, borderWidth: StyleSheet.hairlineWidth },
});
