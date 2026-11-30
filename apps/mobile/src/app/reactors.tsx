// Who reacted to a message with one reaction (sheet, from a long press on its chip), earliest
// first. A reactor who is a member opens the member sheet, as the readers' list does.

import { useLocalSearchParams, useRouter } from 'expo-router';
import { useEffect } from 'react';
import { FlatList, StyleSheet, Text } from 'react-native';

import { tp } from '../i18n';
import { routes } from '../routes';
import { listAllMembers } from '../state/actions/people';
import { memberOf } from '../state/people';
import { reactorsOf, readerOf } from '../state/readers';
import { useAppStore, useStore } from '../state/react';
import { account as accountOf } from '../state/selectors';
import { roomKey, threadKey } from '../state/timeline';
import { font } from '../theme/palette';
import { Divider } from '../ui/components';
import { PersonRow } from '../ui/people/rows';
import { usePalette } from '../ui/theme';

export default function ReactorsScreen() {
  const { account, roomId, eventId, reaction, thread } = useLocalSearchParams<{
    account: string;
    roomId: string;
    eventId: string;
    reaction: string;
    thread?: string;
  }>();

  const store = useAppStore();
  const router = useRouter();
  const palette = usePalette();
  const key = thread ? threadKey(roomId, thread) : roomKey(roomId);
  const reactors = useStore((s) => reactorsOf(s, account, key, eventId, reaction));
  const data = useStore((s) => accountOf(s, account));

  // Names, pictures and member actions come from the room's whole member list.
  useEffect(() => listAllMembers(store, account, roomId), [store, account, roomId]);

  return (
    <FlatList
      testID="reactors"
      data={reactors}
      keyExtractor={(userId) => userId}
      contentContainerStyle={{ paddingBottom: 24 }}
      ItemSeparatorComponent={() => <Divider inset={68} />}
      ListHeaderComponent={
        <Text style={[font.header, styles.title, { color: palette.text }]} numberOfLines={1}>
          {`${reaction}  ${tp('message.reacted_by', reactors.length)}`}
        </Text>
      }
      renderItem={({ item: userId }) => {
        const person = readerOf(data, roomId, userId);
        const member = memberOf(data?.members[roomId], userId);

        return (
          <PersonRow
            account={account}
            person={person}
            testID={`reactor-${userId}`}
            onPress={member ? () => router.push(routes.member(account, roomId, userId)) : undefined}
          />
        );
      }}
    />
  );
}

const styles = StyleSheet.create({
  title: { paddingHorizontal: 16, paddingTop: 20, paddingBottom: 8 },
});
