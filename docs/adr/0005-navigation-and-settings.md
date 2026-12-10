# 0005. Navigation and settings

Status: Accepted
Date: 2026-11-22

## Context

- Slack's layout is the familiar standard for team chat. Matrix spaces map to its workspaces;
  several accounts side by side are this client's reason to exist.
- Notification modes and the sidebar arrangement must match on every session, so they live on
  the server.
- People differ in the interface size they like; scaling each token by hand would drift.

## Decision

- **Rail:** Home, then the active account's spaces, then "+" to create a space (see
  [0008](0008-people-and-rooms.md)). With many spaces, the plus stays above the user's avatar
  at the bottom. When a newer desktop release is available, its update icon sits directly
  above the avatar, with the plus above it when sticky: Plus → Update → Avatar. The icon's
  tooltip names the version and restart; clicking downloads and installs, disabling the action
  while busy and keeping it available after a failure. On Linux, clicking opens a panel beside
  it with the command that updates the install, to copy (ADR 0001). With no newer release the
  icon is absent.
  Spaces scroll behind them through a blurred transition. With short lists,
  the plus follows the last space. The avatar opens the account menu.
- **Account menu:** what changes often comes first and stays quick to reach: status message,
  then status. Then the accounts, with adding one at their end; then profile and settings.
  Signing out comes last, behind a divider and in the danger colour, since it ends the session.
  Everyday destinations don't belong here: saved messages sit beside the top bar's search, as a
  bookmark button lit while the list shows. The search keeps the bar's middle: a spacer as wide
  as the button balances it. Phones keep saved messages in their account sheet (ADR 0010).
- **Scope:** what the sidebar lists, filtered in one place (`AccountData::rooms_in`).
  - Home: every direct chat, the rooms in no space, and the rooms of spaces the user added to
    Home (`SidebarLayout::home`, from the room menu's Add to Home, which a room of a space
    offers; Remove from Home takes it off). Such a room stays in its space too, and Home tags it
    with its space's name (the first in the rail's order listing it directly, else through a
    subspace; `AccountData::home_space`, `homeSpace` on phones). The list syncs with the layout,
    so every device shows it.
  - A space: its rooms, subspaces included (cycle-safe), and direct chats with its members.
  - Each account remembers its own scope and open room.
  - The device remembers which account was last used and opens it at launch (ADR 0003).
- **Overview:** the main pane with no room open.
  - Home greets the user; a space shows its size. Then rooms that want attention (mentions
    first) and recent conversations sit side by side when the pane is wide and stack in
    narrow panes. Recent conversations use the same activity as the sidebar and show a
    message preview when one is available. Home offers shortcuts to New chat and Saved messages.
  - The app opens on it; choosing a scope, the sidebar header's name, and leaving a room land
    on it. Rooms never open by themselves.
  - Home also lists the active account's invitations, including rooms outside spaces. A
    space's Overview suggests up to five unjoined rooms the account can join, most members
    first; More opens the complete list for that space ("Rooms you can join"), with Join on each
    room (see 0008).
  - When the selected space disappears from the joined list, navigation returns to Home's
    Overview. A removed room or deleted direct chat leaves its timeline for the current
    Overview. Side panels close when the displayed account or room changes.
    Each account may restore its previously opened thread when returning to that account,
    consistent with remembering its selected conversation; ordinary room changes clear it.
  - Invitations, directory joins and notifications share `open_room`: keep the current scope
    when it lists the room, otherwise choose Home or a joined space that lists it. A joined
    room opens with a corresponding sidebar entry, including invitations accepted from another
    space.
  - **Drafts page:** the Drafts row at the top of the sidebar (with how many) opens the account's
    Drafts page in the main pane in place of the Overview (`Nav::drafts`, `State::drafts_open`),
    closing the room open; opening a room, choosing a scope or showing the Overview leaves it.
    Its drafts open through `open_room`, then their thread. See ADR 0007 for the list itself.
  - Changing screen, account, scope or room lands the destination at once. Navigation actions
    use `navigate` in the input transaction; the reducer also settles an event that navigates.
    A deferred poll is too late, because Rune polls before input. Threads and side panels keep
    their motion within the current room.
- **Sections:** separate for Home and for each space.
  - The Drafts row stands above everything in every scope, under the note to self, once the
    account keeps a draft or while its page shows: drafts belong to the account, not a scope.
  - The note to self (ADR 0008) stands above everything in Home, invitations included, with a
    note icon instead of a face, once the user has made one. It is in no section, isn't dragged,
    and its tags don't move it. Spaces never list it, even one the user added it to: it belongs
    to no community.
  - Invitations is a fixed built-in section before all reorderable sections. It appears only
    when invitations are pending, collapses through the shared sidebar layout, and keeps its
    counter while collapsed. Room invites use the same `#` prefix as other rooms.
    All scopes show the account's invitations, including those outside spaces; collapse state
    is remembered separately in Home and each space, like the other built-in sections.
  - Built-in Rooms and Direct messages collapse but can't be removed; latest first. "Latest" is the
    newest of the room's latest event as the store keeps it across restarts
    (`RoomSummary::activity_ms`, from the SDK's latest events, which the engine asks for every
    joined room) and the newest message seen this session (`AccountData::activity`), so a quiet chat
    keeps its place after a restart instead of sinking until it's opened. A time more than five
    minutes ahead of the device's clock doesn't count, so a misdated event (or a server whose clock
    runs fast) can't hold a room at the top: a message heard this session counts from when it was
    heard, and a stored time counts once it has passed (until then the room sorts as unknown). The
    SDK works the latest event out from events it has in memory, so a room with nothing new since it
    was first registered, and never opened, sorts by name at the end until either happens. The
    engine hears the SDK's room updates before reading the list at start, so one worked out
    meanwhile isn't missed; rooms left are dropped from the SDK's tracking.
  - Favourites and Low priority are built in too: the rooms tagged `m.favourite` and
    `m.lowpriority` (`RoomSummary::priority`, `RoomPriority`), latest first, shown once they hold
    something. Tags are room account data every client shares, so these two are what other
    clients see of the arrangement; the user's own sections stay ours. Favourites comes first
    and Low priority last unless the user moved them (an order saved before they existed keeps
    Favourites first). A tagged room shows there even when one of the user's sections holds
    it: the tag may come from another client, and is the newer choice. Dropping a room into
    either sets its tag (`Command::SetRoomPriority`, the SDK takes the other tag away);
    dropping it anywhere else takes the tag away, so it shows where it was dropped. Dropping into
    Favourites or Low priority leaves the user's sections as they are, so a room one of them held
    goes back there when its tag goes. A room
    tagged both counts as a favourite. Tag order is not used.
  - The user's own hold the rooms dropped into them, in drop order. Rename and delete are in
    the section's right-click menu; deleting returns its rooms to the built-in ones.
  - Drag and drop uses `on_drag`; rows report rects via `on_layout_tx` with `live_only`. A press
    that moves no more than 4 points stays a press. Sections reorder but never nest.
- **Sidebar header:** the scope's name, the filter button, a new direct chat button, and "+"
  (see [0008](0008-people-and-rooms.md)).
- **Room filter** (`RoomFilter`, `sections::filtered`): the filter button's menu narrows the
  sidebar to unread chats (`wants_attention`), mentions, people (direct chats), rooms or
  favourites, one at a time, as Element's quick filters do. It applies to every scope of every
  account and lasts until the app quits; nothing is saved. Sections left empty, the drafts row,
  invitations and "New section" hide while one applies; under Unread and Mentions the open chat
  stays listed, so reading it doesn't drop it. The button takes an accent fill and dot while a filter
  applies, and a filter that leaves nothing offers to show every chat. Dragging rooms and
  sections is off while filtered, as drop places count rows the filter hides.
- **Desktop pane widths:** the sidebar's right edge and the side panel's or thread's left
  edge are six-point drag handles with the column-resize cursor. Arrow keys adjust a focused
  handle by ten points (Right/Up widens, Left/Down narrows); Home and End choose its limits.
  Escape or losing window focus cancels a drag and restores the previous width. A drag runs
  through Rune's clamped splitter machine (`rune_kit::headless::split_drag`); rune-kit's
  `SplitPane` itself doesn't fit, as it splits by ratio (widths would change with the window)
  and has no maximum.
  - `PaneWidths` keeps preferred widths for the window's session, across rooms and accounts:
    sidebar 260, side panel 320, thread 420 points. The rail stays fixed at 68.
  - The sidebar stays between 220 and 420 points; right-hand panels between 300 and 640.
    `PaneLayout` caps them further to reserve 320 points for the conversation. Opening a
    right-hand panel in a window too narrow for all three temporarily hides the sidebar;
    closing the panel or widening the window restores it. A call can still hide it explicitly.
    The sidebar's chosen width takes priority over the right-hand panel's preferred width,
    so opening a thread leaves the room list steady whenever the minimum widths fit.
    A drag or keyboard adjustment blocked by a limit preserves the remembered width.
  - Layout uses zoomed points from `Cx::layout_size`. Under extreme zoom, panel readability
    takes precedence over the conversation's reserve; no pane exceeds the available width.
    Window resizing never overwrites preferred widths, so widening restores them.
- **Sidebar layout:** a `SidebarLayout` in the account data event `chat.bettermatrix.sidebar`.
  - Per scope: collapsed sections, the user's sections and their rooms, and section order.
  - For the account: the spaces' order on the rail (`SidebarLayout::spaces`). Home stays first;
    spaces dragged on the rail land in place (`Dragged::Space`, `sections::move_space`), and
    spaces the order doesn't name follow by name. It is ours, not MSC3230's per-space
    `space_order`, so other clients keep their own order.
  - The selected rail tile has an accent line over a soft glow that breathes over 5 s while
    the window has focus (`rune::Cycle` on the glow layer only).
  - Read at account start with retries (2 s, doubling to 60 s) and on sync; both arrive as
    `Event::SidebarLayout`. Written with `Command::SetSidebarLayout`.
  - Nothing is saved before the saved layout was read once (`sidebar_loaded`); a change shows a
    notice instead.
  - `changed_at` (ms since the epoch) is always later than the layout it changes.
  - One save per account at a time; changes made meanwhile are saved when it ends.
  - A layout from sync replaces the local one only when no older and no save is pending.
- **Notification modes:** all messages, mentions only, mute; push rules set through the SDK.
  - Each account's default (Settings, Notifications) updates the server's defaults for every
    kind of room.
  - A room sets its own or follows the default (`RoomSummary::custom_notifications`).
  - Keywords: words that notify like a mention wherever they are written (content push rules,
    the SDK's keyword rules), listed under each account's default with add and remove. The
    engine reports them (`Event::Keywords`) at start, when a sync carries `m.push_rules`, and
    after each `Command::SetKeyword` (as the change left them; after a failure, as last synced).
    Each change reads the server's rules first (`GET /pushrules/global/`) and works from them, not
    this device's copy, which a sync begun before an earlier change may have left behind: adding
    creates the rule (named after the word when that is a plain, unused name, else
    `chat.bettermatrix.keyword.<random>`) or enables a disabled one; removing
    deletes every rule of the user's matching the word exactly. Additions are trimmed; removal
    takes the word as listed, since another client may keep spaces around it. New keywords
    notify with the default sound and highlight, so a match counts like a mention (the room's
    mention count, and attention in mentions-only rooms); being content rules, they also notify
    in rooms set to mentions only (in encrypted ones the server can't match them, so phones
    notify only while the app runs, and the hint says so). Words are Matrix glob patterns, as in
    other clients: `*` and `?` match too.
- **Room menu:** Mark as unread (or Mark as read when it is marked or has anything unread, muted
  or not), Add to or
  Remove from favourites, Move to or Remove from low priority; then the Notifications submenu
  (default last), then Leave room, or Delete chat for a direct chat. Both ask for confirmation.
- **Room windows (desktop):** Open in new window, in the room menu and as a header button,
  shows the room in a window of its own (Rune's `SharedWindowSpec` over the same `State`): the
  main window's view, keys and poll without the rail, top bar or sidebar, titled with the room's
  name as it changes. The main window's own room moves there with its drafts and open thread,
  and the main window goes to the overview.
  - **Window state:** what belongs to one window (`windows::WindowState`: `Nav`, the composers,
    the popover, the side panel, scroll flags, the newest button, flash, typing, focus; Rune
    tracks hover per window itself)
    swaps into `State` for a room window's turns and the main window's back after
    (`App::turn_scope_with_key`), so every view and action runs there unchanged. Engine events
    arrive in the main window's turns, so what reads another window's part asks for it:
    timelines followed are every window's (`shown_anywhere`), notifications and read receipts
    go by the window in front showing the room (`focused_on`, `looking_at`), and an answer for
    another window's composer (a draft read, a refused schedule) runs with that window's state
    in (`within`). More generally, every answer to a command a room window sent (one carrying
    its request, `Event::request`) applies with that window's state in while it is open
    (`asked_here`, `window_asked`), so its existing account and room checks run where it was
    asked (an upgraded room opens there), a dialog or preview it opens shows there (a widget's prompt that waited behind another dialog
    too, `dialog_for`), and the
    account the app opens with stays the main window's. The dialog and the preview stay shared, since their answers arrive the same
    way; each shows (and takes Escape) only in the window whose turn opened it. A dialog the
    user opens or changes in a turn (compared with how the turn found it, engine events'
    changes included) shows in that turn's window, even in place of another window's; so does
    a new preview. A form whose fields live beside the dialog (a poll, Typst, a location,
    sticker packs, Settings, sign-in) claims its window when it opens (`dialog_here`), as
    replacing it may leave the dialog's value unchanged. What answers the link dialog (a
    preview finding a joined room, a join) navigates the window it showed in. Each window keeps
    its own message lookup, so jumps asked in two windows don't cancel each other; an answer
    opens only in the window that asked, while it still shows the room. Following a link
    closes only a dialog shown in the window following it, and a room window opens a linked
    room only once its account lists it (else the main window does). Only a search result
    picked clears the top bar's search, and a room window moving to another account leaves the
    main window's searches and sign-in alone. The
    top bar's and the new chat's people searches run in the main window only; the invite
    dialog searches as the account it invites into. The GIF picker's search and previews run
    while any window shows it, the call's layout follows the room showing it, and a share
    sheet waiting for its file shows in the window that asked (the main window once that one
    closed).
  - **One window per room:** opening a room a room window shows (the sidebar, a notification, a
    link) brings that window forward instead (`Tx::focus_window`); what goes on in that room
    (a found message and its thread, a located message, a draft, a reply from a notification,
    files picked for its composer, a call to someone whose chat it is) runs there
    (`in_window_showing`, `open_room_and`). A direct chat asked for answers in the window that
    asked (the main window once that one closed). A hashtag pressed in a room window searches in the main window, as the room's
    account; with a dialog open, only the main window comes forward. A chat with a person
    picked from a link in a room window keeps the window's room until the chat exists, then
    opens there in the account picked. A space link followed there opens in the main window. A link to another room followed in a room window opens that room
    there, as it would in the main window. An account coming back to a room another window
    shows now leaves it there and shows its overview, so two composers never write one draft.
  - **Closing:** a room window whose room is gone (left, its account signed out) closes itself;
    closing one closes its timelines unless another window shows them, closes its dialog and
    preview, and keeps its drafts for the room's next visit. Quitting writes every window's drafts. Room windows aren't
    reopened at the next launch.
  - **Calls:** a room window showing the call's room shows its stage; the call's videos and
    glow follow whichever window shows it, so the call pops out with its room.
- **Marked unread:** MSC2867's flag (`m.marked_unread` room account data, the SDK's unread
  flag; `RoomSummary::marked_unread`), so every client shows it. `Command::SetUnread` only sets
  or clears the flag; opening a marked room clears it at once, and its read receipt follows as
  the timeline shows messages (so a permalink to older history reads nothing it doesn't show).
  `Command::MarkRoomRead` reads a room from the menu without opening it: a read receipt for the
  latest event the SDK shows (it skips messages it can't decrypt, which are read once the room
  is opened), with the fully-read marker, then the flag cleared; it fails (`Error::NothingToRead`) when the
  room has unread messages but no such event yet. Phones read through their timeline as before.
  The SDK also clears the flag whenever it sends an unthreaded read receipt.
- **Organising writes:** tags, unread flags and keywords go through one ordered queue per
  account (`Account::organising`), queued as commands arrive, and each write sets or removes
  what it asks for whatever this device last synced, so a quick change back lands last. The apps
  show a change at once and, if the server refuses it, take back only that change (desktop
  `RoomUndo`) with a notice.
- **Desktop notifications:**
  - `Event::Notification` only when push rules say so, never for the first sync after start.
  - Skipped when the window is focused on that room.
  - One notification per conversation (account and room), not per message, listing the newest
    five unseen there by when they were sent (`Conversations`; one that waited for its key takes
    its place, and one older than all five shown changes nothing), its actions on the newest and
    its picture its sender's (none when acting on the notification left another newest). A message's notification
    waits out its burst (`HeldToasts::BURST`, a second from the first message; a sender's picture
    may take until the first message's deadline, never later in a busy room), so the messages that come together (a laptop waking to a backlog) post once instead
    of as a queue that GNOME and others show one after another, and macOS and Windows alert
    once. The next burst takes the earlier notification away and posts anew rather than
    replacing it: Plasma keeps a replaced notification's banner timed out, and a notification's
    actions never change under it (a Plasma reply being typed into one taken away is lost, not
    sent elsewhere). A server that leaves a card on screen when the app closes it (Quickshell,
    which Omarchy's shell runs on, keeps a visible card after `CloseNotification`) gets the
    earlier notification updated in place (`replaces_id`) instead, or every burst would add a
    card beside the last (`Notifier::replace`). Rings post at once. The list starts afresh, and the notification is
    withdrawn, once the room is read (here or on another device: its count seen above zero since
    the newest message, then at zero; a count behind its message doesn't count), looked at, or
    opened or marked read here (at once, without waiting for the server's count; the first time
    in a run even with none posted, since macOS and Windows keep one from an earlier run).
    Acting on a notification drops the messages it showed from the next one; one it didn't show
    (newer, or decrypted late) still waiting out its burst posts, worded as the conversation stands when it posts
    (`State::conversation_toast`), and reading takes it back.
  - A one-to-one direct chat uses the sender's name as the title. Group conversations use
    the sender and room, or the room alone once it lists several messages, each after its sender.
    With several accounts the title also identifies the receiving account.
  - Rune's notifier on macOS and Windows, freedesktop on Linux. A click opens the room,
    switching account and scope.
  - On Linux one session-bus connection (zbus), opened by the first notification, shows them
    all and one thread hears every click and close; the rooms of the last 256 shown are kept
    by notification id. A thread and connection per notification, waiting for its click, piled
    up with the notification history. A show that fails on the way closes the connection (ending
    its listener) and the next notification opens a new one; one the server answers with an error
    (Plasma turning down a repeat of its last notification) keeps it, since the replies to what
    it showed come over it. The listener hears the service's owner at connect alone, skips
    messages it can't read and ends only with its connection. When another process comes to own
    the service (a restarted daemon, whose ids name other notifications), the connection and
    the ids it gave are let go before the next post or withdrawal. It forwards the clicked notification's activation
    token when the service sends one. The action's label is a catalog key.
  - Media is worded by its kind (`state::notifications::message_text`: "Sent an image" in a
    one-to-one chat, "Grace sent an image" in a group), never by its file's name; a caption shows
    as text, an emote after the sender's name.
  - Actions come back as a typed `ToastAction` (`clicked` maps each OS's action id and typed
    text) and run in `State::toast_action`. Messages offer Reply (into the room, or the message's
    thread when it is in one) and Reply in thread (not for a message already in a thread): text
    boxes on macOS and Windows, and on Linux an inline reply where the server lists
    `inline-reply` (KDE Plasma), else buttons that open the room or thread with its composer
    focused (GNOME, COSMIC, mako, Omarchy, and swaync, which lists `inline-reply` even with its
    reply box off, as it is by default; an edit left unfinished in that composer is set aside
    like any other, so the reply is a new message). A notification takes the user elsewhere (a
    click, a Reply button, an answer) only as the app itself would: dialogs that only show
    something (saved messages, a source, edit history, the map) and an attachment's preview
    and any other (a form,
    Settings, a step under way, a voice memo being recorded) keeps the screen, since it acts for the account and room it was
    opened over; an answer then joins the call without opening its room. A Reply button for the
    call's room shows the call's chat beside its stage. A
    reply goes through the composer's own
    `take_outgoing` and `Command::Send`, which sends into a thread that isn't open; blank text
    sends nothing. A reply that launched the app waits for its account to be signed back in, and
    one whose account isn't (failed, or signed out), or whose send fails, says "Not sent" with
    its words, in the window and in a notification of its own (one per failure) on the message it answered, in the thread it went to,
    which outlasts the window's notice and whose Reply box tries again. Windows
    hands a toast's typed text only to the process that posted it, while it runs: answering one
    left in the notification center after quitting would need a registered toast activator
    (Rune's `serve_activations`, with the installer's `CustomActivator` and `LocalServer32`
    keys), not set up yet. Reply, Reply in thread and Decline
    leave the window where it is.
  - Linux asks the server's capabilities once per connection: actions only where it lists
    `actions`, the body escaped where it lists `body-markup`; every notification carries
    `desktop-entry`, `category` (`im.received`, `call.incoming`) and `urgency` (critical for
    calls). The sender's or caller's picture is fetched (`Purpose::NotificationPicture`, the
    avatar thumbnail), the notification held for it at most 1.5 s, and sent cropped round as
    `image-data`. Rune's notifier has no per-notification image, so macOS and Windows show none.
- **Wants attention:** one rule (`wants_attention`) for sidebar, rail and account menu.
  - Unread messages or mentions, or only mentions for mentions-only and muted rooms; and any
    room marked unread, whatever its mode.
  - The engine re-reads rooms on the SDK's room-info updates, so badges follow its counts.
  - On the rail and in the mobile space picker, direct chats light Home alone. Each space's
    dot counts its group rooms, including those in subspaces.
  - In the sidebar a room that wants attention gets a tinted background (`sidebar_unread`) and
    a bold name; rows carry no counts. A section's header turns bold when any of its rooms
    wants attention and counts their mentions, so both show while it is collapsed.
- **Taskbar (desktop):** Rune's taskbar calls, on the taskbar button (Windows), the Dock icon
  (macOS) and the launcher icon (Linux, Unity's `LauncherEntry` on the desktop entry named by
  the app id: GNOME's Dash to Dock and Ubuntu Dock, Plasma's task manager, Cinnamon, Plank; the
  AppImage installs no entry, so it shows none).
  - The badge counts the messages that want attention over every account (`attention_count`:
    unread ones, or only mentions for mentions-only and muted rooms; at least one for a room
    marked unread) plus the invitations shown, so it agrees with the dots, plus the calls
    ringing. It is worked out
    after every engine event and every local read, mark or mode change; the shell tells the
    window only when the count changes, and again whenever the native window is made.
  - Every notification also flashes the window (`WindowHandle::flash`): the taskbar button on
    Windows, which stays lit until the window comes forward, one Dock bounce on macOS, urgency
    on X11 and an activation request on Wayland; a window in front doesn't flash. A ringing call
    flashes it from its first ring until none rings (answered, declined, lapsed or ended
    elsewhere: `flash(false)` then), and again on a window made meanwhile (`Taskbar::ring`).
  - The jump list, the Dock icon's menu on macOS, offers the five rooms and five direct chats
    opened most on this device, still joined, under the sidebar's section names, with the
    account's name when several are signed in. Opens are scored in `select_room`: each open adds
    1000 to its room and every other room keeps 97% of its score, so rooms used lately and often
    lead and rooms no longer opened make way (plain counts let old rooms crowd out new ones for
    good). 32 rooms and 32 direct chats are kept apart, so rooms can't push every direct chat
    out, never dropping the room just opened. They are saved under a prefs key of their own
    (`Shell::save_visits`), not with `Settings`: a room switch writes one key, not every setting.
    Signing out forgets the account's rooms there; a suspended account keeps them with its data.
    An entry is the room's matrix.to link, so a pick reaches the app as any link does
    (`on_open_url`), which brings the window forward. A link names no account, so a room two
    accounts share shows once, naming neither.
  - Windows gets no jump list. The app has an explicit AppUserModelID (`rune-notify`), and then
    Windows requires `ICustomDestinationList::SetAppID` before `BeginList`; Rune's jump list
    doesn't call it, and changing Rune is out of this app's hands. Without a jump list, Windows
    and Linux don't keep the rooms opened at all (`Shell::offers_jump_list`).
- **Close to tray:** the system tray icon (a menu-bar item on macOS) shows from the window's first
  appearance until the app quits, as Discord's does, whether the window is open, minimized or
  closed. Its menu (and, on Linux and Windows, a click) brings the window forward, restoring it
  if minimized, or quits the app. While the taskbar badge counts anything, the icon shows the
  tray dot in its bottom-right corner (`tray::mark`, red, with a clear ring so it reads apart
  from the icon; a template shape on macOS): the badge's count is passed on in
  `Shell::show_badge`, and a tray shown again starts with it. Linux hosts are told the picture
  changed (`NewIcon`); macOS and Windows set the new icon (all through `rune::Tray::set_icon`). A
  language change relabels its menu in place (`Tray::set_menu`). It shows from `State::settle_tray`, the end of each turn,
  once the window is visible: `App::on_visibility` reports only changes after the first frame.
  By default, closing the main window leaves the engine and app state running with the icon;
  a tray lost while the window shows (a panel started late, or restarting) is let go and
  tried again every 30 seconds and on closing (`platform::tray_step`). Closing counts as losing focus
  (drafts are written, GIFs hold, new messages stay unread), and the window coming back on screen
  (`App::on_visibility`) counts as regaining it: Rune reports only changes of focus, and a window
  closed while focused never reported losing it, so its return would otherwise never report focus.
  The tray's Open asks the system to bring the window forward, so it is focused nearly always; a
  compositor that shows it without focus has the app treat it as focused until focus next moves
  (rooms on screen marked read), the lesser fault than never playing GIFs or marking anything
  read again until the user leaves the window and comes back. On Linux, a StatusNotifier host must
  accept the icon and remain available while the window is closed. This supports Plasma,
  GNOME with AppIndicator, Hyprland with the Waybar or Quickshell tray, Xfce's Notification Area,
  and Cinnamon with its XApp Status Applet. A failed registration or a lost host quits if the
  window is still closed. Give a previously working tray time to return after a panel or
  Explorer restart (five missed checks, two seconds apart; a new icon gets five seconds to
  show), and verify that the app's own icon is registered.
  The tray is Rune's on every platform (`rune::Tray`: StatusNotifierItem and dbusmenu on Linux,
  `NSStatusItem` on macOS, `Shell_NotifyIcon` on Windows, re-registered after Explorer's
  restart broadcast). Its `host_shown`/`HostChanged` decide on Windows; a watcher thread
  (`tray::Watch`) turns them into a verdict and wakes the app only once the tray is lost, so an
  idle app isn't woken. On Linux Rune trusts the watcher's `IsStatusNotifierHostRegistered`,
  which stays true where nothing shows the icon, so the app also checks over D-Bus
  (`tray/linux.rs`): Plasma's watcher and host can outlive the tray widget, so it checks for the
  widget on a screen when Plasma owns the host; KDE's watcher in KDED reports a host with no
  panel tray; and the watcher must list this process's item (Rune registers its connection's
  unique name, matched by process id). The tray's Quit asks first during a call
  ([0009](0009-calls.md)). Native quit and the General preference to quit on close use Rune's
  orderly exit so the app can finish the latest settings save, stop the engine and release the
  instance.
- **Toasts:** one at a time at the window's top right (`State::notice`), gone after six seconds
  or on its close button. The six seconds wait while the pointer is over it, so it never goes
  from under the pointer: Rune's headless toast stack keeps the time (`ToastStack`, the notice
  its only toast), and its headless `Toast` makes it a live region (an alert for a problem, a
  status otherwise). rune-kit's styled `Toast` and `ToastRegion` would bring their own look; a
  countdown bar would redraw every frame while a notice shows, so there is none. Each says what it reports (`NoticeKind`): a problem (warning icon),
  something to know (info), or that something worked (check), so "Copied" doesn't read as an
  error. It belongs to the topmost full-window layer (the preview, an open dialog, or the window)
  and paints raised, so it shows over dialogs and menus and stays clickable while a dialog holds
  the pointer. On iOS the phone's notice draws in a `FullWindowOverlay`, over native sheets.
- **Settings:** a modal in sections (`SettingsSection`). Device settings go to a prefs file off
  the UI thread; account settings live on the homeserver.
  - Every desktop dialog uses the shared modal layer's Rune focus trap and Escape dismissal.
    Attachment previews and selects above a dialog have their own traps; Escape dismisses
    the topmost overlay first. Escape in the top bar's search field closes the search and
    leaves the field; any other popover closes itself on Escape (ADR 0002, Overlays).
  - A modal to look through or manage (Settings, room settings, saved messages, the sticker
    manager, a directory, an invite list, an edit history, an event's source) closes with an X
    beside its title (`closable_dialog`), never a Close or Done button at the bottom. A dialog
    that asks something (confirm, report, a form) keeps its answering buttons and no X.
  - The section content uses `instant_changes`: switching sections replaces it immediately,
    without morphing unrelated controls. Each section's content has its own stable key, so
    Rune does not reuse an unrelated control's colour tracks at the same position in the tree:
    `instant_changes` lands layout and presence but deliberately keeps colour animation.
    The modal itself keeps its entrance and exit.
  - Choices with more than a couple of options (language, each account's notifications,
    the ring, devices) are selects: the current choice in a button that opens its list
    (`select_button`, `select_option`, `select_menu`; `Popover::Select(SelectFor)`). The list
    draws above the settings modal. The colour mode and themes use cards (below); the message
    layout and emoticons use radio rows.
    On/off options use switches with their explanations visible in either state.
  - The navigation groups preferences and account pages. General holds language, name
    format, close to tray and open at login (desktop) and developer tools. Open at login is the
    system's own setting (Rune's `login_item`: macOS `SMAppService`, the Windows `Run` key, an
    XDG autostart entry on Linux), not one the app keeps: the user can change it in the system's
    settings too, so General asks the system each time it opens (`OpenAtLogin`, on a worker),
    the switch shows a change until the system answers, and a refusal puts it back with a
    notice. Its switch shows only where the system can do it (not an unbundled macOS binary,
    nor a Flatpak, whose portal can't be asked), and says when macOS or Windows waits for the
    user to allow it. Appearance holds theme, interface size and message layout
    ([0006](0006-timelines.md)).
    Messages & media holds emoticons, room changes, link previews, GIFs, GIF search and maps
    ([0007](0007-composer-and-media.md)). Settings sit in a single centered column, with switches on the right of their descriptions. Phones use the same General, Appearance, and Messages & media sections (ADR 0010).
  - **Name format** (`NameFormat`) is a select, "As set" first and the default. Four presets
    reorder a name: `Doe, Jane` (two non-empty parts, one comma) as `Jane Doe` or `Jane, Doe`,
    and `Jane Doe` (no comma, the last word the last name) as `Doe Jane` or `Doe, Jane`. A fifth,
    Leetspeak, swaps every `a b e g i l o s t` (either case) for `4 8 3 9 1 1 0 5 7` (`Jane Doe` as
    `J4n3 D03`); a custom pattern can't, as a replacement can't map one letter to another. Custom
    reveals a pattern and a replacement, kept by Apply (`NameFormatDraft`): the pattern's first
    match in a name is replaced. The replacement reads as JavaScript's `replace` does on both
    platforms (`$1` to `$99`, `$&`, `` $` ``, `$'`, `$<name>`, `$$`; any other `$` as typed), so
    the same rule writes the same name on desktop and phone. The last applied rule is kept while
    a preset shows names (`Settings::custom_names`, saved as one value), and choosing Custom
    again brings it back; edits not applied are dropped. A pattern that isn't a regular
    expression is refused with a notice while the field holds it; an empty one, or one that
    would empty a name, leaves names as set. Patterns are each platform's own: the `regex`
    crate on desktop (linear time; Unicode `\w`, `\d`, `\b`; no lookaround or backreferences; `(?P<name>…)`,
    which phones refuse), JavaScript with
    the `u` flag on phones (ASCII `\w`, `\d`, `\b`; a pattern that fails as it runs leaves
    the name as set, though one that backtracks heavily without failing can slow every name
    shown: the user's own rule, so no time limit guards it). `\p{L}`, anchors, groups and literal classes behave alike; whitespace differs at the edges
    (U+0085 is a space only on desktop, U+FEFF only on phones). A name
    that is a Matrix ID is never rewritten. The
    format applies to people's names, a direct chat whose name comes from its partner and
    names on rendered mention pills. Local search accepts both the set and the shown name for
    direct chats. Profile editors and outgoing Matrix events use the original names. The
    earlier on/off "Reverse display names" loads as the `Doe, Jane` to `Jane, Doe` preset.
  - Voice & video picks the microphone, speaker and camera by name, for calls and voice
    messages alike (`Settings::devices`, `State::choose_device`); the system's default when
    none is picked or the picked one is gone. The devices list when the section opens
    (`Command::ListCallDevices`). Saved picks reach the engine at launch.
  - Notifications starts with the ring: aloud (a soft chime on the picked speaker until
    answered, declined or lapsed) or silent (`Settings::ring_sound`), above each account's
    defaults.
  - The section list scrolls when a short window at a large interface size can't show it all.
- **Info:** the last settings section, set apart at the bottom of the list, shows the app's version
  and the third-party list: every crate the desktop app ships (normal and build dependencies on
  every platform, ours left out) and bundled files such as the Inter font, each with version and
  license.
  - `bun run third-party` writes it to `apps/desktop/assets/third-party.tsv` from
    `cargo metadata`; the binary embeds it (`third_party::all`). Bundled files without a crate
    are listed by hand in the script (`BUNDLED`).
  - `bun run lint` runs `third-party:check`, so a dependency change that isn't listed fails.
  - The list stays behind a button and is virtualized when shown: it runs to hundreds of rows.
- **Themes (desktop):** Appearance opens with the colour mode (System, Light, Dark), three cards
  each drawing a little window in the colours it would show (System half light, half dark), then
  the themes. Light and dark mode each choose their own theme (`Settings::light_theme`,
  `dark_theme`): a theme's card has a light and a dark swatch, and pressing one chooses that
  theme for that mode, which then wears a ring and its sun or moon.
  - A theme is a colour for every `Palette` role (`themes::Role`, `Colors`), named by its CSS
    custom property: shadcn's where shadcn has the role (`--background`, `--primary`,
    `--sidebar-accent`), the app's own otherwise (`--bubble-own`, `--rail`). A token set without
    the roles made from it (hover, rail, own bubble, unread tint) moves them too
    (`Colors::with_tokens`); tweakcn's `--sidebar-border` is not read, since themes set it
    carelessly (Claude's dark one is near white), and the sidebar's divider follows `--border`.
    `--sidebar-background` reads as `--sidebar`. Blocks read by their selector alone (`:root`,
    `html`, `.light` for light; `.dark`, `:root.dark` for dark; a list such as `:root, .dark` for
    each it names), so a component's `.dark .button` is passed over. `@layer` is looked through,
    `@media (prefers-color-scheme: dark)` (that query alone, spaced or minified) makes the rules
    in it dark mode's,
    and any other
    at-rule (`@media print`, `@theme`) is passed over with everything in it.
  - Presets: Default (the app's own colours), and Claude, T3 Chat and Vercel, their tweakcn
    tokens written into the source as CSS and read once through the same path as pasted CSS.
    Nothing is fetched. Claude's light and T3 Chat's dark `--destructive` are left out: they sit
    too close to their background to read, and the app's own danger does; a test holds every
    preset's danger apart from its background.
  - On Omarchy (Linux, with `$XDG_STATE_HOME/omarchy/current/theme/colors.toml`), an Omarchy
    theme follows the desktop's current theme: background, foreground, accent, selection, red,
    green and yellow, with the rest made from them by `Colors::from_main`. Its one set of colours
    serves either mode. It is read at launch before the first frame, and again off the UI thread
    whenever the window comes to the front, and once more a few seconds after (skipped where
    there is no Omarchy state folder at all), rather than
    watched: a theme switch happens from Omarchy's menu, away from the window, which can get focus
    back before the switch has written the new colours. A failed read keeps the colours last read.
  - The user's themes (`CustomTheme`) are made in the theme editor (`Modal::Theme`), over the
    dimmed Appearance page it returns to: a name, the theme it starts from (choosing another
    refills every colour), Light or Dark to show that mode's fields, the five main colours or,
    under Advanced, every role, each a swatch and a field taking hex, `rgb()`, `hsl()` or
    `oklch()`. Custom CSS takes a theme's variables as tweakcn or shadcn export them (`:root` for
    light, `.dark` for dark, loose ones for the mode showing); Apply fills the fields from it
    and says how many colours it set. Typing a main colour (background, text, accent, sidebar)
    makes every colour not set by hand again from the four (`Colors::from_main`: surfaces and
    dividers as the text over the background at a few strengths), so five fields make a readable
    theme. Which colours were set by hand is saved with the theme (and kept by a copy of it), so
    a theme reopened keeps them and remakes the rest, the roles following a hand-set colour
    following it; CSS applied leaves colours set by hand that it doesn't name (or
    that don't read), and a main colour it names makes the rest as typing it would. Sidebar text that wouldn't
    read on the sidebar (a black sidebar under dark text) turns near white or near black, and
    muted sidebar text (room names) is made on the sidebar, not the page. In the editor both,
    and the selected room's text on its fill (a translucent fill as seen over the sidebar, blended in sRGB as Rune paints it), are
    made again from the final colours after every change, typed or from CSS, unless set by hand
    themselves. Save
    waits for a name and a colour in every field, and names the mode holding one
    that doesn't read. Create
    theme starts from light mode's theme; a card's copy button starts from that theme; Import
    opens the editor with its CSS open. A new theme is chosen for both modes; Delete, in the
    editor of a theme the user made, asks first by its saved name (`Confirm::DeleteTheme`, whose
    Cancel goes back to the editor as left, both over the dimmed Appearance page) and puts the
    modes using it back on Default. A press on the backdrop beside the editor doesn't close it,
    so a stray click keeps a theme half made; its Cancel, close button and Escape do.
  - Saved with the settings: each mode's choice by id, and the user's themes as every token
    with its colour in hex, plus the tokens set by hand in each mode. A chosen theme that's gone
    paints as Default, whose swatch then wears the ring.
  - Settings' section list paints with the sidebar roles, as the room sidebar does (its
    selected section as a selected room), since it sits on the sidebar's colour.
  - `Palette::identity` hashes its colours; the sidebar's memoised room rows key on it, so any
    colour a theme changes repaints them.
  - Whether a palette is dark goes by its background, not the mode, so code colours and the
    sign-in backdrop suit a dark theme chosen for light mode. Phones keep their own palette.
  - The system's look (`SystemLook`, read from Rune's `Cx` each frame, so a change repaints at
    once): the accent the user chose in the system's settings (`Cx::accent`: macOS, Windows,
    the XDG portal's `accent-color`) colours the Default theme while Appearance's "Use the
    system accent color" is on (`Settings::system_accent`, on by default). Rune reports macOS's
    default blue where the system has none, and the theme keeps its own then. The accent turns
    the colours made from it (the selected room and its name, the unread tint, the own bubble)
    to its hue, keeping their lightness (`Colors::with_accent`); presets, the user's themes and
    Omarchy's keep their own accent, being chosen for their colours. The window's appearance
    decides which of the system's light or dark accent shows, so the colour-mode cards show it
    too. When the system asks for more contrast (`Cx::system_increased_contrast`), every theme
    draws its muted text, a bubble's time and its dividers closer to the text
    (`Colors::with_more_contrast`). Reduced transparency needs nothing of the app: Rune drops the
    rail's backdrop blur itself. Text selection keeps Rune's highlight in the text's colour:
    Rune has no tree-wide selection colour, and `Cx::selection_color` would have to be set on
    every field and selectable text.
- **Interface size:** `Cx::zoom(settings.zoom.factor())`, Rune's page zoom, on every run.
  - `Zoom` steps through 67, 75, 80, 90, 100, 110, 125, 150, 175%; 100% is the default.
  - Settings, Appearance has − / + and Reset; no shortcuts.
  - The system's text size (`Cx::system_text_scale`: Windows' Text size, GNOME's text scaling
    factor; always 1 on macOS) scales the interface size, since the type ramp is fixed sizes
    under one zoom; Appearance names it beside the size when it isn't 100%.
- **Shortcuts** (`state::shortcuts`): one table, `Shortcut`, of window-wide commands, each with
  a command ID and its keys (Ctrl+K search, Ctrl+F search in the open chat; Command on macOS).
  Rune's `Keymap` (`App::keymap`) matches them before the focused field edits, so they work
  from the composer; the view's root handles each ID (`El::on_action_id`) and runs it only on
  the chat screen with an account and no dialog or preview open, else the keys go on to the
  focused element. Hints beside what a shortcut opens take its label from the keymap. Closing
  one layer with Escape and stepping the preview stay in `on_key`, after the focused element.
- **Dev runs:** `turbo.json` passes the desktop session through (`globalPassThroughEnv`:
  display, `XDG_*`, D-Bus, locale, cursor), so the app runs as a native Wayland client rather
  than being scaled twice under XWayland.

## Consequences

- Filtering, attention and layout rules are pure desktop state, tested without a window.
- No client-side notification rules to keep in sync.
- Very large spaces make member lists heavy.
- macOS notifications need a bundled app.
- Concurrent edits resolve by `changed_at`: the later layout wins whole.
- A session variable dev runs need must join `globalPassThroughEnv`.
- `Cx::layout_size` is in zoomed points, so window shares hold at every zoom.
- Per-window fields of `State` must be listed in `WindowState`; one left out is shared across
  windows. Code reading another window's part from an engine event needs a helper in
  `state::windows`.
