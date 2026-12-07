// Rooms: every room of the account on screen, latest first, whichever space the Home tab shows,
// as the DMs tab lists direct chats. The header holds the account's picture and the search, as
// Home's does; Android's floating button opens the create menu.

import { router } from 'expo-router';
import { useMemo } from 'react';
import { FlatList, StyleSheet, View } from 'react-native';

import { t } from '../../../i18n';
import { routes } from '../../../routes';
import { shallow, useStore } from '../../../state/react';
import { joinedRooms, lastMessage } from '../../../state/sections';
import { activeRoomList } from '../../../state/selectors';
import { Button, EmptyState } from '../../../ui/components';
import { CallBar } from '../../../ui/call/CallBar';
import { CreateFab } from '../../../ui/shell/CreateFab';
import { RoomRow } from '../../../ui/shell/RoomRow';
import { TabHeader } from '../../../ui/shell/TabHeader';
import { useNow } from '../../../ui/shell/useNow';
import { useShellSearch } from '../../../ui/shell/useShellSearch';

export default function RoomsScreen() {
  // Only what the list draws: typing, members and the like don't redraw it.
  const account = useStore(activeRoomList, shallow);
  const search = useShellSearch(account?.summary.id);
  const now = useNow();
  const rooms = useMemo(() => (account ? joinedRooms(account, now) : []), [account, now]);

  if (!account) return null;
  const id = account.summary.id;

  return (
    <>
      <TabHeader title={t('sidebar.rooms')} />
      {search.bar}
      {search.results ??
        (!account.roomsLoaded ? (
          <EmptyState loading title={t('sidebar.syncing')} />
        ) : (
          <FlatList
            testID="joined-rooms"
            style={styles.fill}
            contentInsetAdjustmentBehavior="automatic"
            data={rooms}
            keyExtractor={(room) => room.room_id}
            ListHeaderComponent={<CallBar />}
            renderItem={({ item }) => (
              <RoomRow
                account={id}
                room={item}
                last={lastMessage(account, item.room_id)}
                now={now}
                detailed
              />
            )}
            ListEmptyComponent={
              <View style={styles.empty}>
                <EmptyState
                  icon="hash"
                  title={t('sidebar.empty')}
                  body={t('mobile.shell.rooms_empty')}
                />
                <Button
                  title={t('create.room')}
                  icon="hash"
                  onPress={() => router.push(routes.newRoom())}
                  testID="rooms-new-room"
                />
              </View>
            }
          />
        ))}
      <CreateFab />
    </>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  empty: { paddingHorizontal: 32, paddingTop: 48, gap: 16 },
});
