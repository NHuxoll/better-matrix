// The phone's own notification surfaces (ADR 0010), where expo-notifications can't reach:
//
// - Calls ring with the system's call screen: CallKit on iOS, a call-style notification on
//   Android (full screen over the lock screen) with Answer, Video and Decline. While the app
//   isn't running, a push that turns out to be a call rings the same way (iOS: the Notification
//   Service Extension hands it to the app through PushKit; Android: the push task shows it).
// - Android messages show as conversations (MessagingStyle) with the sender's picture and
//   Reply / Reply in thread boxes. iOS messages stay with expo-notifications and the extension,
//   which shows the picture as a communication notification.
//
// What the user does on them comes back as `NotificationAction`s: through the `onAction` event
// while the app's JavaScript runs, from `takePendingActions` for those taken before it listened
// (an Answer that launched the app), and, on Android, through the headless task
// `NOTIFICATION_ACTION_TASK` when no screen is up (a Reply or Decline from the lock screen).
// Missing (Expo Go, tests, web), `SystemNotifications` is null and the app falls back to
// expo-notifications and its own ring cards.

import { type EventSubscription, requireOptionalNativeModule } from 'expo';

/** The headless JS task Android runs a notification's action in (`AppRegistry`). */
export const NOTIFICATION_ACTION_TASK = 'BetterMatrixNotificationAction';

/** A call ringing for the user, as the system's call screen shows it. */
export interface RingingCall {
  /** Stable per ring: `account|roomId`. */
  id: string;
  account: string;
  roomId: string;
  /** Who calls. */
  callerId: string;
  callerName: string;
  /** Their picture as a plain file path, when there is one. */
  picture: string | null;
  /** Started with video. */
  video: boolean;
  /** When it stops ringing, in milliseconds since the epoch; the screen goes by itself then. */
  untilMs: number;
  /** A one-to-one invite's call ID (declining rejects it); null for a MatrixRTC ring. */
  callId: string | null;
  /** Rings without sound (the user turned ring sounds off). Android only: CallKit always rings. */
  silent: boolean;
}

/** The words a notification's buttons use, in the app's language. */
export interface ActionLabels {
  reply: string;
  replyInThread: string;
  placeholder: string;
  send: string;
  answer: string;
  answerVideo: string;
  decline: string;
  incomingCall: string;
  incomingVideoCall: string;
  /** The user in a conversation's notification, once they replied from it. */
  you: string;
  /** Android's channel names. */
  callsChannel: string;
  /** Rings with ring sounds off. */
  silentCallsChannel: string;
  messagesChannel: string;
}

/** An Android message notification, shown as part of its conversation. */
export interface MessageNotification {
  /** Replaces an earlier one for the same event: `account|eventId`. */
  identifier: string;
  /** The conversation the notification joins: `account|roomId`. */
  conversation: string;
  account: string;
  roomId: string;
  eventId: string;
  /** The thread the message is in; a Reply joins it, and Reply in thread isn't offered. */
  threadRoot: string | null;
  /** The room's name in a group; null in a one-to-one chat. */
  group: string | null;
  senderId: string;
  senderName: string;
  /** Already worded ("Sent an image", the text, …). */
  body: string;
  /** The sender's picture as a plain file path. */
  picture: string | null;
  /** Milliseconds since the epoch. */
  timestampMs: number;
  /** Already alerted for (a provisional notification it replaces): it doesn't buzz again. */
  quiet?: boolean;
}

/** What the user did on a notification. */
export type NotificationAction =
  | { type: 'answer'; account: string; roomId: string; video: boolean }
  | { type: 'decline'; account: string; roomId: string; callId: string | null }
  /** CallKit's end button on a call already answered (iOS). */
  | { type: 'hangUp'; account: string; roomId: string }
  | {
      type: 'reply';
      account: string;
      roomId: string;
      /** The thread to answer in; null for the conversation itself. */
      threadRoot: string | null;
      text: string;
      /** The notification answered, which shows the reply. */
      identifier: string;
      /** Android: one per reply typed, so a reply handed over twice is sent once. */
      transactionId?: string | null;
    }
  /** A tap on a message notification. */
  | { type: 'open'; account: string; roomId: string; eventId: string };

export interface SystemNotificationsModule {
  /** Sets the words buttons and channels use; again whenever the language changes. */
  setLabels(labels: ActionLabels): void;
  /** Rings with the system's call screen until `call.untilMs` or `endCall`. */
  showCall(call: RingingCall): void;
  /** Takes a ring's call screen down: answered elsewhere, declined, lapsed, or the call ended. */
  endCall(id: string): void;
  /** Android: shows a message notification in its conversation. iOS: does nothing. */
  showMessage(message: MessageNotification): void;
  /**
   * Android: adds the user's reply to its conversation's notification once it went (or the
   * words saying it didn't); false when that notification is gone. iOS: does nothing, false.
   */
  showReply(conversation: string, text: string): boolean;
  /** Android: takes a conversation's notifications down (the room was read). */
  clearConversation(conversation: string): void;
  /**
   * Android: whether a conversation's notification shows the message `identifier` (the system
   * keeps it when the JavaScript that posted it is gone). iOS: false.
   */
  showsMessage(conversation: string, identifier: string): boolean;
  /**
   * iOS: asks for time to finish work started in the background (a reply from a notification
   * that launched the app), until `endBackgroundTask`; 0 elsewhere.
   */
  beginBackgroundTask(): number;
  endBackgroundTask(task: number): void;
  /**
   * iOS: whether this JavaScript was started for a call or a reply with no screen up, so it boots
   * the engine itself; false elsewhere.
   */
  startedWithoutScreen(): boolean;
  /**
   * iOS: how many calls ring on CallKit's screen, which rings for them itself (it keeps a ring it
   * shows when the app comes to front); 0 elsewhere.
   */
  ringingOnCallScreen(): number;
  /** Actions taken before JavaScript listened, oldest first; each is handed out once. */
  takePendingActions(): NotificationAction[];
  /** Android 14+: whether a ringing call may cover the lock screen (the user can turn it off). */
  canRingFullScreen(): boolean;
  addListener(event: 'onAction', listener: (action: NotificationAction) => void): EventSubscription;
}

export const SystemNotifications =
  requireOptionalNativeModule<SystemNotificationsModule>('SystemNotifications');
