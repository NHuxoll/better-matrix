import { Fragment, useState } from 'react';
import { StyleSheet, View } from 'react-native';

import { t } from '../../i18n';
import { chooseCustomNameFormat, setNameFormat, updateSettings } from '../../state/actions/core';
import { customNameFormat, type NameFormat } from '../../state/names';
import { useAppStore, useStore } from '../../state/react';
import { Button, Divider, ListRow, ListSection, TextField } from '../../ui/components';
import { SettingsPage } from '../../ui/settings/common';
import { NAME_FORMATS, languageChoices } from '../../ui/settings/choices';

export default function GeneralScreen() {
  const store = useAppStore();
  const settings = useStore((s) => s.settings);
  const applyNameFormat = (format: NameFormat) => setNameFormat(store, format);
  // Each press of Custom refills its fields with the format applied, edits not applied dropped.
  const [customPresses, setCustomPresses] = useState(0);

  return (
    <SettingsPage title={t('settings.general')} testID="settings-general">
      <ListSection title={t('settings.language')} footer={t('settings.language_hint')}>
        {languageChoices().map((choice, index) => (
          <Fragment key={choice.id}>
            {index > 0 ? <Divider inset={16} /> : null}
            <ListRow
              testID={`language-${choice.id}`}
              title={choice.label}
              selected={settings.language === choice.id}
              onPress={() => updateSettings(store, { language: choice.id })}
              chevron={false}
            />
          </Fragment>
        ))}
      </ListSection>
      <ListSection title={t('settings.name_format')} footer={t('settings.name_format_hint')}>
        {NAME_FORMATS.map((choice) => (
          <Fragment key={choice.id}>
            {choice.id !== 'as_set' ? <Divider inset={16} /> : null}
            <ListRow
              testID={`name-format-${choice.id}`}
              title={t(choice.label)}
              selected={settings.nameFormat.kind === choice.id}
              onPress={() => applyNameFormat({ kind: choice.id })}
              chevron={false}
            />
          </Fragment>
        ))}
        <Divider inset={16} />
        <ListRow
          testID="name-format-custom"
          title={t('settings.name_format_custom')}
          subtitle={t('settings.name_format_custom_option')}
          selected={settings.nameFormat.kind === 'custom'}
          onPress={() => {
            chooseCustomNameFormat(store);
            setCustomPresses((n) => n + 1);
          }}
          chevron={false}
        />
      </ListSection>
      {settings.nameFormat.kind === 'custom' ? (
        <CustomNameFormat
          // A format applied (here or elsewhere), or Custom pressed again, refills the fields.
          key={`${customPresses}\u0000${settings.nameFormat.pattern}\u0000${settings.nameFormat.replacement}`}
          pattern={settings.nameFormat.pattern}
          replacement={settings.nameFormat.replacement}
          onApply={applyNameFormat}
        />
      ) : null}
      <ListSection title={t('settings.developer')} footer={t('settings.hidden_events_on_hint')}>
        <ListRow
          testID="hidden-events"
          icon="code"
          title={t('settings.hidden_events_on')}
          toggle={{
            value: settings.showHiddenEvents,
            onChange: (on) => updateSettings(store, { showHiddenEvents: on }),
          }}
        />
      </ListSection>
    </SettingsPage>
  );
}

/** The custom name format's pattern and replacement, kept by Apply. */
function CustomNameFormat({
  pattern,
  replacement,
  onApply,
}: {
  pattern: string;
  replacement: string;
  onApply: (format: NameFormat) => void;
}) {
  const [draft, setDraft] = useState({ pattern, replacement });
  // The pattern Apply refused: its notice shows while the field still holds it.
  const [refused, setRefused] = useState<string | null>(null);
  const changed = draft.pattern !== pattern || draft.replacement !== replacement;

  const apply = () => {
    const format = customNameFormat(draft.pattern, draft.replacement);

    setRefused(format ? null : draft.pattern);

    if (format) onApply(format);
  };

  return (
    <ListSection footer={t('settings.name_format_custom_hint')}>
      <View style={styles.form}>
        <TextField
          testID="name-format-pattern"
          label={t('settings.name_format_pattern')}
          value={draft.pattern}
          onChangeText={(text) => setDraft({ ...draft, pattern: text })}
          placeholder="^(\S+),\s*(.+)$"
          error={refused === draft.pattern ? t('settings.name_format_invalid') : null}
          autoCapitalize="none"
          autoCorrect={false}
          returnKeyType="done"
          onSubmitEditing={apply}
        />
        <TextField
          testID="name-format-replacement"
          label={t('settings.name_format_replacement')}
          value={draft.replacement}
          onChangeText={(text) => setDraft({ ...draft, replacement: text })}
          placeholder="$2 $1"
          autoCapitalize="none"
          autoCorrect={false}
          returnKeyType="done"
          onSubmitEditing={apply}
        />
        <Button
          testID="name-format-apply"
          title={t('settings.name_format_apply')}
          disabled={!changed}
          onPress={apply}
        />
      </View>
    </ListSection>
  );
}

const styles = StyleSheet.create({
  form: { padding: 16, gap: 12 },
});
