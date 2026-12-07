// The phone's side of calls: permissions, libwebrtc's start-up, the camera the engine films with,
// and the audio route. The native half is the local module `modules/call-media`; without it
// (Expo Go, tests) calls still go through, as voice, and the stage shows faces.

import { useSyncExternalStore } from 'react';

import type { EventSubscription } from 'expo';
import { type AudioRoute, CallMedia } from '../../modules/call-media';
import type { Store } from '../state/store';

/** What the user allowed for a call. */
export interface CallPermissions {
  microphone: boolean;
  camera: boolean;
}

/** What the user allowed so far this run (Android restarts the app when one is taken back). */
const allowed: CallPermissions = { microphone: false, camera: false };

/**
 * The permissions a call needs, when no question has to be asked: all granted already, or no
 * native call media to ask for (the engine then tries on its own). `null` means ask first.
 */
export function knownPermissions(video: boolean): CallPermissions | null {
  if (!CallMedia) return { microphone: true, camera: video };

  if (allowed.microphone && (!video || allowed.camera)) return { microphone: true, camera: video };

  return null;
}

/** Asks for the microphone, and the camera when `video`; the system asks only the first time. */
export async function askCallPermissions(video: boolean): Promise<CallPermissions> {
  // Loaded here: neither module loads without its native half (tests).
  // SAFETY: this literal require resolves the installed expo-audio module; it is lazy for native-free tests.
  const { requestRecordingPermissionsAsync } = require('expo-audio') as typeof import('expo-audio');

  // SAFETY: this literal require resolves the installed expo-image-picker module.
  const { requestCameraPermissionsAsync } =
    require('expo-image-picker') as typeof import('expo-image-picker');

  allowed.microphone = (await requestRecordingPermissionsAsync()).granted;

  if (video) allowed.camera = (await requestCameraPermissionsAsync()).granted;

  return { microphone: allowed.microphone, camera: video && allowed.camera };
}

let prepared = false;

/** Gets the native side ready before the first call: libwebrtc's context, the engine's camera. */
export function prepareCallMedia(): void {
  const media = CallMedia;

  if (prepared || !media) return;
  prepared = true;
  media.prepare();

  // The engine's native half, loaded only where the native module is (not in tests).
  // SAFETY: this literal require resolves our typed native entry point, after the native module was found.
  const { registerCamera } =
    require('@better-matrix/matrix-native/native') as typeof import('@better-matrix/matrix-native/native');

  registerCamera({
    cameras: () => media.cameras(),
    start: (device) => media.startCamera(device),
    stop: () => media.stopCamera(),
  });
}

/** Whether the app can film and show video (the native module is there). */
export function canShowVideo(): boolean {
  return CallMedia !== null;
}

// ----- the audio route -----------------------------------------------------------------------

/** The routes there are and the one playing, as last read from the phone. */
export interface AudioRoutes {
  routes: AudioRoute[];
  current: string | null;
}

let audio: AudioRoutes = { routes: [], current: null };

const listeners = new Set<() => void>();

let watching: EventSubscription | null = null;

/**
 * The route a call starts on, or `null` to leave the system's: a headset when one is there, else
 * the loudspeaker for video and the earpiece for voice.
 */
export function startRoute(routes: readonly AudioRoute[], video: boolean): string | null {
  if (routes.some((route) => route.kind === 'headset')) return null;

  return video ? 'speaker' : 'phone';
}

/** Whether two readings of the routes are the same, so the stage needn't hear of it. */
export function sameRoutes(a: AudioRoutes, b: AudioRoutes): boolean {
  return (
    a.current === b.current &&
    a.routes.length === b.routes.length &&
    a.routes.every((route, index) => {
      const other = b.routes[index];

      return other?.id === route.id && other.kind === route.kind && other.name === route.name;
    })
  );
}

/** Reads the routes again and tells the stage's button when they changed. */
function refreshRoutes(): void {
  const now = { routes: CallMedia?.audioRoutes() ?? [], current: CallMedia?.audioRoute() ?? null };

  if (sameRoutes(audio, now)) return;
  audio = now;

  for (const listener of listeners) listener();
}

/**
 * Starts (or ends) the phone's call audio: on a headset when one is there, else the loudspeaker
 * for a video call and the earpiece for a voice call.
 */
export function setCallAudio(active: boolean, video: boolean): void {
  CallMedia?.setAudioActive(active);
  watching?.remove();
  watching = null;

  if (!active || !CallMedia) return;

  watching = CallMedia.addListener('onAudioRoute', refreshRoutes);
  const start = startRoute(CallMedia.audioRoutes(), video);

  if (start !== null) CallMedia.setAudioRoute(start);
  refreshRoutes();
}

/**
 * Follows the store's call with the phone's call audio (`set`), with a screen up or not: a call
 * answered on CallKit with no screen still starts on the loudspeaker when it is a video call.
 * Only a call starting or ending changes the route, not its camera.
 */
export function installCallAudio(
  store: Pick<Store, 'getState' | 'subscribe'>,
  set: (active: boolean, video: boolean) => void = setCallAudio,
): () => void {
  let inCall: boolean | null = null;

  const follow = () => {
    const current = store.getState().call.current;
    const now = current !== null;

    if (now === inCall) return;
    inCall = now;
    set(now, current?.video ?? false);
  };

  follow();

  return store.subscribe(follow);
}

/** Plays the call on the route `id`. */
export function setAudioRoute(id: string): void {
  CallMedia?.setAudioRoute(id);
  refreshRoutes();
}

/** One function for every render: React subscribes again whenever it is a new one. */
function subscribeRoutes(listener: () => void): () => void {
  listeners.add(listener);
  // Read now: the button can show before the call's audio starts (a screen opened early).
  refreshRoutes();

  return () => listeners.delete(listener);
}

const routesNow = () => audio;

/** The routes there are and the one playing, kept current while a call runs. */
export function useAudioRoutes(): AudioRoutes {
  return useSyncExternalStore(subscribeRoutes, routesNow);
}

/** Whether the phone can choose where the call plays. */
export function canRouteAudio(): boolean {
  return CallMedia !== null;
}

/** The cameras the phone has, for switching. */
export function cameraNames(): string[] {
  return CallMedia?.cameras() ?? [];
}
