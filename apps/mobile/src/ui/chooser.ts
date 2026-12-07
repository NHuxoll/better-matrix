// Picking one of a few choices in the platform's own chooser: an action sheet on iOS, an alert on
// Android, which holds three buttons, so longer lists page with a "more" button.

import { ActionSheetIOS, Alert, type AlertButton, Platform } from 'react-native';

import { t } from '../i18n';

/** The most choices Android's alert holds. */
const ALERT_CHOICES = 3;

export interface Choice {
  label: string;
  onPress: () => void;
}

/** Shows `choices` under `title`; `more` labels Android's button to the next page. */
export function choose(title: string, choices: readonly Choice[], more: string, from = 0): void {
  if (Platform.OS === 'ios') {
    ActionSheetIOS.showActionSheetWithOptions(
      {
        title,
        options: [...choices.map((choice) => choice.label), t('common.cancel')],
        cancelButtonIndex: choices.length,
      },
      (index) => choices[index]?.onPress(),
    );

    return;
  }

  const hasMore = choices.length - from > ALERT_CHOICES;
  const end = from + (hasMore ? ALERT_CHOICES - 1 : ALERT_CHOICES);

  const buttons: AlertButton[] = choices
    .slice(from, end)
    .map((choice) => ({ text: choice.label, onPress: choice.onPress }));

  if (hasMore) buttons.push({ text: more, onPress: () => choose(title, choices, more, end) });

  Alert.alert(title, undefined, buttons, { cancelable: true });
}
