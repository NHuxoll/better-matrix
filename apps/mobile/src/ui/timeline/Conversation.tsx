// A conversation's layout, for rooms and threads: the timeline (and what goes under it) with the
// composer at the bottom, kept above the keyboard. The home indicator's room is left free while
// the keyboard is down.
//
// A conversation is a full-screen stack screen, so its bottom is the window's: the space under
// the composer is the keyboard's height as it moves, or the home indicator's while that is more.
// No measuring of the screen's position in the window (as a keyboard-avoiding view does), which
// left the composer under the keyboard on an iPhone.

import type { ReactNode } from 'react';
import { StyleSheet, View } from 'react-native';
import { useKeyboardHandler } from 'react-native-keyboard-controller';
import Animated, { useAnimatedStyle, useSharedValue } from 'react-native-reanimated';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { usePalette } from '../theme';

export function Conversation({ children, composer }: { children: ReactNode; composer: ReactNode }) {
  const palette = usePalette();
  const { bottom } = useSafeAreaInsets();
  // How far the keyboard reaches above the window's bottom, frame by frame as it moves (the
  // library's shared height jumps to the end at once on iOS).
  const keyboard = useSharedValue(0);

  useKeyboardHandler(
    {
      onMove: (e) => {
        'worklet';
        keyboard.value = e.height;
      },
      onInteractive: (e) => {
        'worklet';
        keyboard.value = e.height;
      },
      onEnd: (e) => {
        'worklet';
        keyboard.value = e.height;
      },
    },
    [],
  );

  const under = useAnimatedStyle(() => ({ height: Math.max(keyboard.value, bottom) }), [bottom]);

  return (
    <View style={[styles.screen, { backgroundColor: palette.bg }]}>
      {children}
      {composer}
      <Animated.View style={under} />
    </View>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1 },
});
