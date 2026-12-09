// The call's stage, full screen (the desktop's `ui::call::stage`): the native header with the
// call's title (declared with the route in `_layout.tsx`, so it is there from the first frame),
// the way back and the call layout menu (Auto, Grid, Focus, self-view), the line saying where the
// call stands, the call plan (faces for a voice call; for video a gallery, a one-to-one view or a
// focused surface with the participant strip), and the controls. On a phone a video call fills
// the stage edge to edge (`state/phoneCallPlan`) with the controls floating over it, shown and
// hidden by a tap on the video. Chat shows the room's conversation under a compact stage
// (`ui/call/CompactCall`). Closing it leaves the call running behind the call bar; the stage
// closes itself when the call ends.

import type { CallInfo } from '@better-matrix/matrix-native/types';
import { Stack, useRouter } from 'expo-router';
import { useEffect, useMemo, useState } from 'react';
import { AccessibilityInfo, StyleSheet, Text, useWindowDimensions, View } from 'react-native';
import { SafeAreaView, useSafeAreaInsets } from 'react-native-safe-area-context';

import { type Key, t } from '../i18n';
import { routes } from '../routes';
import { setCallLayout, showCallChat, toggleCallSelf } from '../state/actions/calls';
import type { CallLayout } from '../state/callLayout';
import type { CallView } from '../state/callView';
import { isPhoneStage, type Reserve } from '../state/phoneCallPlan';
import { useAppStore, useStore } from '../state/react';
import { font } from '../theme/palette';
import { CallControls } from '../ui/call/CallControls';
import { CallTiles, Paging, useCallPlan } from '../ui/call/CallTiles';
import { showsVideo, stageStatus } from '../ui/call/stage';
import { useCallAudio } from '../ui/call/useCallAudio';
import { useToolbarIcon } from '../ui/shell/toolbarIcon';
import { usePalette } from '../ui/theme';

export default function CallScreen() {
  const router = useRouter();
  const palette = usePalette();
  const call = useStore((s) => s.call.current);
  // The call ended (or was never there): the stage goes.
  useEffect(() => {
    if (!call && router.canGoBack()) router.back();
  }, [call, router]);

  if (!call) return <View style={{ flex: 1, backgroundColor: palette.bg }} />;

  return <Stage info={call} />;
}

function Stage({ info }: { info: CallInfo }) {
  const window = useWindowDimensions();
  const video = showsVideo(info);
  const view = useStore((s) => s.call.view);

  return (
    <>
      <Header view={view} video={video} />
      {video && isPhoneStage([window.width, window.height]) ? (
        <PhoneVideoStage info={info} view={view} />
      ) : (
        <FramedStage info={info} view={view} />
      )}
    </>
  );
}

/** Back to the call's room with its chat under a compact stage. */
function useShowChat(info: CallInfo): () => void {
  const store = useAppStore();
  const router = useRouter();

  return () => {
    showCallChat(store, true);
    router.dismissTo(routes.room(info.account, info.room_id));
  };
}

/** A voice call's faces, or video on a tablet: the plan inside the stage, the controls below. */
function FramedStage({ info, view }: { info: CallInfo; view: CallView }) {
  const palette = usePalette();
  const heard = useCallAudio();
  const { planned, size, onLayout, preview } = useCallPlan(info, view, heard.speaker, false);
  const status = stageStatus(info);

  return (
    <SafeAreaView
      edges={['left', 'right', 'bottom']}
      style={[styles.screen, { backgroundColor: palette.bg }]}
      testID="call-stage"
    >
      <Glow />
      {status ? (
        <Text
          testID="call-status"
          style={[font.body, styles.status, { color: palette.textMuted }]}
          numberOfLines={1}
        >
          {status}
        </Text>
      ) : null}
      <View style={styles.stage}>
        <CallTiles
          info={info}
          view={view}
          planned={planned}
          size={size}
          heard={heard}
          compact={false}
          onLayout={onLayout}
          preview={preview}
        />
      </View>
      <Paging planned={planned} />
      <CallControls info={info} onChat={useShowChat(info)} />
    </SafeAreaView>
  );
}

/** Whether a screen reader runs: then the controls never hide. */
function useScreenReader(): boolean {
  const [on, setOn] = useState(false);
  useEffect(() => {
    let live = true;
    void AccessibilityInfo.isScreenReaderEnabled().then((enabled) => {
      if (live) setOn(enabled);
    });
    const subscription = AccessibilityInfo.addEventListener('screenReaderChanged', setOn);

    return () => {
      live = false;
      subscription.remove();
    };
  }, []);

  return on;
}

/**
 * A phone's video call (FaceTime, WhatsApp, Meet): the video fills the stage edge to edge, down
 * under the home indicator; the controls float at the bottom, and a tap on the video hides or
 * shows them (a long press pins a tile). The self-view keeps clear of the controls.
 */
function PhoneVideoStage({ info, view }: { info: CallInfo; view: CallView }) {
  const palette = usePalette();
  const insets = useSafeAreaInsets();
  const heard = useCallAudio();
  const reader = useScreenReader();
  const [chrome, setChrome] = useState(true);
  const [controlsHeight, setControlsHeight] = useState(0);
  const shown = chrome || reader;

  const reserve = useMemo<Reserve>(
    () => ({ top: 0, bottom: shown ? controlsHeight : insets.bottom, paging: shown }),
    [shown, controlsHeight, insets.bottom],
  );

  const { planned, size, onLayout, preview } = useCallPlan(
    info,
    view,
    heard.speaker,
    false,
    reserve,
  );

  const status = stageStatus(info);
  const chat = useShowChat(info);
  // With no tile to tap (everyone else left, self-view hidden), the controls stay.
  const controls = shown || planned.tiles.length === 0;

  return (
    <View style={[styles.screen, { backgroundColor: palette.bg }]} testID="call-stage">
      <Glow />
      <CallTiles
        info={info}
        view={view}
        planned={planned}
        size={size}
        heard={heard}
        compact={false}
        onLayout={onLayout}
        preview={preview}
        onTilePress={() => setChrome((on) => !on)}
        phone
      />
      {status ? (
        <View pointerEvents="none" style={styles.floatingStatus}>
          <Text
            testID="call-status"
            style={[
              font.body,
              styles.pill,
              { color: palette.text, backgroundColor: palette.surface },
            ]}
            numberOfLines={1}
          >
            {status}
          </Text>
        </View>
      ) : null}
      {controls ? (
        <View
          testID="call-floating-controls"
          style={[
            styles.floatingControls,
            { paddingBottom: insets.bottom, paddingLeft: insets.left, paddingRight: insets.right },
          ]}
        >
          <Paging planned={planned} floating />
          {/* The controls alone are measured: the planner keeps room for the paging row. */}
          <View
            onLayout={(event) => {
              const height = Math.round(event.nativeEvent.layout.height) + insets.bottom;
              setControlsHeight((old) => (old === height ? old : height));
            }}
          >
            <CallControls info={info} onChat={chat} />
          </View>
        </View>
      ) : null}
    </View>
  );
}

const LAYOUTS: ReadonlyArray<{ layout: CallLayout; label: Key; testID: string }> = [
  { layout: { type: 'Auto' }, label: 'call.layout_auto', testID: 'call-layout-auto' },
  { layout: { type: 'Grid' }, label: 'call.layout_grid', testID: 'call-layout-grid' },
  { layout: { type: 'Focus', pin: null }, label: 'call.layout_focus', testID: 'call-layout-focus' },
];

/**
 * The header's buttons: back to where the user was (the call keeps running), and the call layout
 * menu: Auto, Grid and Focus (following the speaker) for a video call, the current one checked;
 * hide or show self-view.
 */
function Header({ view, video }: { view: CallView; video: boolean }) {
  const store = useAppStore();
  const router = useRouter();
  const palette = usePalette();
  const down = useToolbarIcon('chevronDown', palette.text);
  const layout = useToolbarIcon('layout', palette.text);
  const self = useToolbarIcon(view.showSelf ? 'eyeOff' : 'eye', palette.text);

  return (
    <>
      <Stack.Toolbar placement="left">
        <Stack.Toolbar.Button
          icon={down}
          accessibilityLabel={t('mobile.calls.minimize')}
          onPress={() => router.back()}
        />
      </Stack.Toolbar>
      <Stack.Toolbar placement="right">
        <Stack.Toolbar.Menu
          icon={layout}
          accessibilityLabel={t('call.layout')}
          title={t('call.layout')}
        >
          <Stack.Toolbar.Menu inline hidden={!video} title={t('call.layout')}>
            {LAYOUTS.map((choice) => (
              <Stack.Toolbar.MenuAction
                key={choice.testID}
                isOn={choice.layout.type === view.layout.type}
                subtitle={choice.layout.type === 'Focus' ? t('call.follow_speaker') : undefined}
                onPress={() => setCallLayout(store, choice.layout)}
              >
                {t(choice.label)}
              </Stack.Toolbar.MenuAction>
            ))}
          </Stack.Toolbar.Menu>
          <Stack.Toolbar.MenuAction icon={self} onPress={() => toggleCallSelf(store)}>
            {view.showSelf ? t('call.hide_self') : t('call.show_self')}
          </Stack.Toolbar.MenuAction>
        </Stack.Toolbar.Menu>
      </Stack.Toolbar>
    </>
  );
}

/** A soft wash of the accent behind the stage that swells with everyone's voices. */
function Glow() {
  const palette = usePalette();

  // Steps of 16, taken in the selector, keep the stage from redrawing on every level report.
  const steps = useStore((s) =>
    Math.round(Object.values(s.call.levels).reduce((max, level) => Math.max(max, level), 0) / 16),
  );

  const step = steps / 16;

  return (
    <View
      pointerEvents="none"
      style={[
        StyleSheet.absoluteFill,
        { backgroundColor: palette.accent, opacity: 0.04 + step * 0.14 },
      ]}
    />
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1 },
  status: { textAlign: 'center', paddingHorizontal: 16, paddingTop: 4 },
  stage: { flex: 1, paddingHorizontal: 12, paddingTop: 12 },
  floatingStatus: { position: 'absolute', top: 12, left: 16, right: 16, alignItems: 'center' },
  pill: { paddingHorizontal: 14, paddingVertical: 6, borderRadius: 16, overflow: 'hidden' },
  floatingControls: { position: 'absolute', left: 0, right: 0, bottom: 0 },
});
