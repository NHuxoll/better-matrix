// The phone's side of calls (ADR 0010): libwebrtc's start-up on Android, the system camera that
// films for the engine, the audio route (earpiece, loudspeaker or a headset), and the native
// view that shows a call's video. Frames go between the engine and the platform natively, never through
// JavaScript. Missing (Expo Go, tests, web), `CallMedia` is null and `CallVideoView` too, and
// the stage shows faces instead of video.

import { type EventSubscription, requireNativeView, requireOptionalNativeModule } from 'expo';
import type { ComponentType } from 'react';
import type { ViewProps } from 'react-native';

/** Where a call can play. */
export interface AudioRoute {
  /** `phone` (the earpiece) and `speaker` are fixed; a headset's is the system's. */
  id: string;
  kind: 'phone' | 'speaker' | 'headset';
  /** A headset's own name ("AirPods Pro"); none for the phone's own. */
  name: string | null;
}

export interface CallMediaModule {
  /** Gets libwebrtc ready to use the microphone and speaker (Android's application context). */
  prepare(): boolean;
  /** The cameras, by name ("front", "back", …), the front one first. */
  cameras(): string[];
  /** Starts filming with the named camera (else the front one); throws when it can't. */
  startCamera(device: string | null): void;
  stopCamera(): void;
  /** Puts the phone in (or out of) call audio: echo cancellation, the call's volume. */
  setAudioActive(active: boolean): void;
  /** The routes there are now: the earpiece (phones), the loudspeaker, each headset. */
  audioRoutes(): AudioRoute[];
  /** The route playing now, by its ID. */
  audioRoute(): string | null;
  setAudioRoute(id: string): void;
  /** A headset came or went, or the route changed. */
  addListener(event: 'onAudioRoute', listener: () => void): EventSubscription;
}

export const CallMedia = requireOptionalNativeModule<CallMediaModule>('CallMedia');

export interface CallVideoProps extends ViewProps {
  /** The engine's `VideoId` of the video to show. */
  video: number;
  /** Show the whole frame with bars (a shared screen) rather than filling the view. */
  contain?: boolean;
  /** Mirror it, as the user's own camera is shown. */
  mirror?: boolean;
}

/** Shows one video of the call under way, drawn natively from the engine's frames. */
export const CallVideoView: ComponentType<CallVideoProps> | null = CallMedia
  ? requireNativeView<CallVideoProps>('CallMedia')
  : null;
