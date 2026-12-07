// Sharing a person or a room on the phone, as the desktop's share menu: the address under a
// name, which copies itself when tapped (its icon turns into a check for a moment), and the
// system share sheet with the link any Matrix app opens.

import * as Clipboard from 'expo-clipboard';
import { useEffect, useState } from 'react';
import { Platform, Share, StyleSheet, Text } from 'react-native';

import { t } from '../../i18n';
import { type Shared, sharedAddress, sharedLink } from '../../state/share';
import { font } from '../../theme/palette';
import { Touchable } from '../components';
import { Icon } from '../icons';
import { usePalette } from '../theme';

/** How long the check shows after a copy. */
const COPIED_MS = 1500;

/** `shared`'s address, small under its name; tapping copies it. */
export function AddressChip({ shared, testID }: { shared: Shared; testID: string }) {
  const palette = usePalette();
  const [copied, setCopied] = useState(false);
  const address = sharedAddress(shared);
  const label = shared.kind === 'person' ? t('share.copy_id') : t('share.copy_address');
  const done = shared.kind === 'person' ? t('share.id_copied') : t('share.address_copied');

  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), COPIED_MS);

    return () => clearTimeout(timer);
  }, [copied]);

  return (
    <Touchable
      testID={testID}
      accessibilityRole="button"
      accessibilityLabel={`${label}: ${address}`}
      accessibilityHint={copied ? done : undefined}
      onPress={() => {
        void Clipboard.setStringAsync(address).then(
          () => setCopied(true),
          () => setCopied(false),
        );
      }}
      style={styles.chip}
    >
      <Text
        style={[font.meta, styles.address, { color: copied ? palette.success : palette.textMuted }]}
        numberOfLines={2}
      >
        {address}
      </Text>
      <Icon
        name={copied ? 'check' : 'copy'}
        size={14}
        color={copied ? palette.success : palette.textMuted}
      />
    </Touchable>
  );
}

/** Opens the system share sheet with the link to `shared`. */
export function shareLink(shared: Shared, account: string): void {
  const link = sharedLink(shared, account);
  // iOS shares a URL as a link (a preview, AirDrop); Android shares text.
  const content = Platform.OS === 'ios' ? { url: link } : { message: link };

  // Closing the sheet without sharing is no failure.
  Share.share(content).catch(() => {});
}

const styles = StyleSheet.create({
  chip: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: 6,
    paddingHorizontal: 8,
    paddingVertical: 4,
    borderRadius: 6,
    maxWidth: '100%',
  },
  address: { fontFamily: Platform.select({ ios: 'Menlo', default: 'monospace' }), flexShrink: 1 },
});
