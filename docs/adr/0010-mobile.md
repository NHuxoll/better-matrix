# 0010. Mobile

Status: Accepted
Date: 2026-11-16

## Context

- The app comes to Android and iOS with every feature the desktop has, in the desktop's design,
  laid out the way people expect a chat app on a phone to work (Slack's mobile app is the model:
  tabs at the bottom, a room list, a native stack into a conversation, sheets for actions).
- All Matrix logic already lives in `matrix-core` behind the `Command`/`Event` boundary
  ([0002](0002-engine-and-desktop-state.md)), which was kept free of SDK types for this.
- Rune draws its own widgets; on phones the platform's own navigation, sheets, pickers, menus,
  text input and accessibility are what users expect and what stores review against.
- Development happens on Linux: Android builds and runs here, iOS needs a Mac.

## Decision

- **React Native with Expo** (`apps/mobile`, Expo SDK 58, React Native 0.88, the New
  Architecture). Expo Router gives a native stack (react-native-screens), native tabs
  (`expo-router/native-tabs`: `UITabBar`, Material's bottom navigation), native headers and
  sheets; Expo's modules give
  pickers, the camera roll, audio, video, notifications, the keychain and secure browser
  sessions. Native folders are generated (`expo prebuild`) and not committed; native settings go
  in `app.json` and config plugins.
- **Navigation:** the platform's tab bar holds Home, Direct messages and Rooms (every room the
  account is in, latest first, as Direct messages lists direct chats). Each tab is a folder
  with its own native stack (`ui/shell/TabStack`) for its header; everything opened from a tab
  (rooms, sheets, modals) is declared on the root stack and covers the tabs.
  - _Adding an account:_ sign-in opens a full-screen page with an X at the top left to cancel
    and return; it shares the first-account sign-in form (ADR 0003).
  - _Header:_ the account on screen is its picture at the header's right (`ui/shell/TabHeader`;
    on iOS a `Stack.Toolbar.View` without the shared glass background; on Android one row with
    the title, since the native stack lays a custom title across the whole bar and a right item
    lands at its start), on every phone, opening the
    **account menu** sheet (status message and status, switch or add an account, settings, sign out); a dot on it says
    another account has something new. Home's title is the scope with a chevron, opening the
    **space picker** (the desktop's rail). There is no notification list: the system shows
    notifications, and the header has no bell.
  - _Overview:_ unlike the desktop, Home and spaces show no greeting, space summary or
    caught-up card: on a phone they took the height the rooms need. New chat is the create
    button, Saved messages is in the account menu. An Unread section, shown only while
    something is unread, and Recent sit above the room sections and use the same scope and
    recency rules as the desktop.
  - _Status message:_ the account menu opens an editor with the calendar button at the end
    of its text field. Presets and native date/time pickers set the same optional expiry the
    desktop passes to the engine. The per-account engine task handles the deadline while
    the app is running, and the editor keeps a failed save open for retry (ADR 0008).
  - _Settings:_ a single column groups preferences and account pages. General holds language,
    name format and developer tools, Appearance holds theme and message layout, and Messages & media
    holds previews, GIFs, maps and room changes.
  - _Search:_ under each tab's title, as the desktop's top bar: rooms, direct chats and spaces
    by name, then people from the user directory, listed in the tab's place while something is
    typed (`ui/shell/SearchResults`, from the pure `searchResults`), and the tab's list behind it
    otherwise. Messages stored on this device form the last section (`SearchMessages`, ADR
    0008); names (fuzzy) and message excerpts (words as typed) highlight what matched. Per-account `SearchUsage` from
    the engine ranks frequently used rooms, people and messages within each section. A result opens at its event,
    including a reply inside its thread. A pasted invitation link or a typed address (`#room:server`, `@user:server`,
    `!room`) is offered first as a link to open, and the search key opens it at once
    (`parseTyped`, [0008](0008-people-and-rooms.md)). iOS uses the header's own search bar,
    stacked under the title (`placement="stacked"`); Android has no header search bar there, so
    a Material-style field sits under the header at the top of the tab
    (`ui/shell/ShellSearch.android.tsx`).
  - _Create:_ the desktop's create menu (a chat, a room where the scope allows, a space from
    Home, a section; `state/create.ts`) lives at the bottom. Android shows Material 3's floating
    action button menu at each tab's bottom right (`ui/shell/CreateFab.android.tsx`): labelled
    buttons above the button, which turns into a close button over a scrim. iOS puts "+" in the
    tab bar, `disabled` (the bar never selects it but still reports the press) and opening the
    create sheet (`app/create.tsx`): iOS 27 sets it on its own surface (`prominent`), iOS 26.1
    in the search tab's separated place (`role="search"` with its search never activated, the
    only way to set a tab apart there), and older iOS shows it as a third tab
    (`ui/shell/create.ts`'s `createTab`).
  - Header buttons and menus elsewhere are `Stack.Toolbar` items; Android needs their icons as
    images, so the Material Symbol is drawn to one (`ui/shell/toolbarIcon`). Room lists are as
    compact as the desktop's sidebar (`#` for rooms, a small avatar for direct chats); the DMs
    and Rooms tabs, Unread and Recent add the latest message once it is known (no empty line
    while it isn't). Rooms keep `#` there too, whatever picture they have. In a conversation, a
    phone puts the read indicator on a line under the read message, at the end of its reactions'
    line when it has some (they keep to that line and scroll under it); only a tablet keeps the
    readers' column beside every message, which on a phone pulled every bubble in from the edge. Every avatar is the desktop's rounded square. Dragging rooms
    between sections becomes the room's long-press sheet, which edits the same `SidebarLayout`.
  - _Administration_ (ADR 0008): room info offers Settings when `can_change_settings`; a long
    press on a space in the space picker opens its sheet (settings, Manage rooms, Leave space).
    The settings page shows only the parts `RoomRights` allows (`state/admin.ts`'s
    `settingsParts`) and keeps each change's value on screen until the engine's fresh
    `RoomSettings` confirms it (`withPending`); permissions are their own page. A space's rooms
    move with up and down buttons, each move sending the whole order. Join requests and bans
    sit under their headings in room info's member list. An upgraded room shows a banner with
    Go to the new room in the composer's place.
- **The engine is `matrix-core`, unchanged in shape.** `packages/matrix-ffi` wraps it in one
  UniFFI object, `Bridge`; `uniffi-bindgen-react-native` (ubrn) builds it for Android
  (`cargo ndk`, arm64 and x86_64) and iOS and generates a JSI turbo module
  (`packages/matrix-native`). Calls are synchronous JSI; nothing goes through the old bridge.
- **Commands and events cross as JSON.** `matrix-core`'s `ffi` feature derives serde and ts-rs on
  every boundary type: data enums are `{ type, data }`, unit enums strings, field names as in
  Rust. The TypeScript types are generated from the Rust (`bun run bindings:types`) into
  `packages/matrix-native/src/generated/types`; a test fails when they drift. The FFI surface
  stays three calls (`start`, `send`, and the listener), so a new feature adds no FFI code; the
  one exception is a push handled without the engine (`fetch_push`, Push below).
- **External JavaScript data is decoded at its boundary.** Zod validates saved settings and
  pusher registrations, Expo configuration, notification payloads, and the push gateway's Matrix
  requests and Expo ticket responses. Downstream functions receive the decoded domain types.
  Rust bridge JSON is trusted from the shared generated types; assertions there document that
  invariant. Tests inject call permissions, media resolution, and navigation through their
  interfaces instead of replacing modules.
- **Bytes become files.** `MediaLoaded` and `GifLoaded` are written under the cache directory,
  named by what they are, and reported as `MediaFile` / `GifFile` with the path; image and
  video views open the file directly. Uploads go the other way as paths (`Upload::Path`);
  `Upload::Bytes` doesn't cross.
- **Events leave on one thread** (`bridge-events`) in the engine's order; calling JavaScript
  from it blocks until JavaScript has handled the call, so the engine's threads never wait on
  the UI. Each call is a JavaScript task of its own (React renders between tasks), so the thread
  sends what queued up meanwhile as one JSON array (`events::next_batch`, at most 256 events or
  about 1 MiB), and a lone event as its object without waiting. `Engine.emitJson` takes either;
  the store takes a batch in as one update.
- **Secrets** go to the iOS keychain and Android's keystore through `expo-secure-store`
  (available after first unlock), called back synchronously from the engine's blocking threads.
- **OAuth on phones returns to the app.** `EngineConfig::oauth_redirect` is `Loopback` on the
  desktop and `App(uri)` on phones: the browser session (`ASWebAuthenticationSession`, Custom
  Tabs) returns to the private-use scheme `org.example.bettermatrix:/oauth` (the client URI's
  host reversed, as MSC2966 requires) and the app hands the URL back with
  `Command::FinishOAuth`. The scheme changes with `CLIENT_URI` once the project has a site.
- **One store, one reducer, as on the desktop.** `apps/mobile/src/state`: `apply(state, event)`
  is the only way engine data enters the app; it is pure and tested by feeding events. User
  actions are functions in `state/actions/*` that send commands. `Store.send` fires and forgets
  (a failure becomes a notice unless `quiet`); `Store.run` awaits a request's `Finished` and
  hears the events answering it (a discovered homeserver, a URL to open, people found), which
  is the mobile form of the desktop's `Purpose`. Views read through `useStore(selector)`;
  notifications to React are batched per burst of events. Events that repeat what the store
  holds keep its objects (a re-sent room list, unchanged call levels), so memoised views don't
  redraw. A closed timeline keeps its entries while the engine keeps it warm (eight per
  account); after that, a cold timeline, only its newest page, since opening it again starts
  from the engine's newest anyway, and once no timeline of its room is open or warm the room's
  members, threads, files and pins go too (`forgetRoomDetails`): every screen showing them
  (room info, readers, invite, a member, pinned messages) is pushed over the room and asks for
  them when it mounts. Selectors run on every notification, so they stay cheap: what they derive
  from a list is kept per list (the scope helpers in `state/sections.ts`, the badge), the room
  lists select only the fields they draw (`activeRoomList`), of the timelines only each room's
  newest message as the list shows it (`newestMessages`, the same object until one changes), and
  what every row needs is read once and handed down by context (the palette from
  `PaletteProvider` at the root, a timeline's pins).
- **Media, link cards and GIFs are wanted by the views showing them** (`Store.want`, released on
  unmount). Each is fetched once a run; one that failed (the fetch, or writing its file) waits as
  the desktop's do (`state/retry.ts`, the desktop's `Retries`: 5 s, doubling, up to 5 minutes;
  the 512 failures to be tried again last are remembered), and the store fetches it again when
  the wait is over if a view still wants it, else the next view that does. Views keep no timers
  of their own, so a list of pictures from a server that is down costs one fetch per picture per
  wait.
- **The engine hears events in batches** (`Engine.subscribeBatches`): each listener hears a
  whole event batch before the next listener hears any of it. The store is the only listener in
  the app (the demo engine adds one), so nothing depends on listeners' interleaving.
- **Design:** the desktop's palette roles (`ui/theme.rs`) as sRGB in `src/theme/palette.ts`,
  its type scale and identity colours; icons are SF Symbols on iOS and Material Symbols on
  Android through one name table (`src/ui/icons.tsx`) mirroring the desktop's icon set.
- **Each platform's own conventions,** decided in the shared components so screens don't branch:
  - _Headers:_ iOS tints buttons and the back chevron with the accent; Android draws the
    Material back arrow and actions in the text colour (`headerTint`), and titles sit at the
    start. A modal leaves by Cancel (or Done, at the right) on iOS and by a close icon at the left
    on Android (`ui/HeaderButtons`).
  - _Lists:_ iOS's inset grouped sections (an upper-case caption over a rounded card), a
    disclosure chevron on rows that open something, a checkmark on the chosen row; Android's
    flat Material sections (a caption in the accent), no chevrons, radio buttons
    (`ListSection`, `ListRow`).
  - _Switches:_ UISwitch on iOS, Material 3's Compose switch on Android (`ui/Toggle`), since
    React Native's Android switch is Material 2's.
  - _Notices_ (`ui/Notices`) show over everything, sheets and modals included: iOS presents
    those in windows above the root view, so there the notice sits in react-native-screens'
    `FullWindowOverlay`; on Android they are views under the root's last child, the notice.
- **Translations:** the desktop's catalogs are reused as they are, with a mobile catalog per
  area of the app layered on top (`src/i18n/mobile/<area>.<locale>.json`); a test fails when
  German or French lacks a mobile key or a placeholder.
- **The composer is one row:** + then the text field then the mic (send once there is something
  to send). The field grows with its text to about six lines, then scrolls, as the desktop's
  does; with the keyboard down it shows one line of a longer draft, and once empty (a message
  sent) it is one line again (an iPhone kept the sent text's height). + opens every other option in the keyboard's place (photos and videos, camera, files,
  poll, location, stickers & GIFs, formatting, emoji), four to a row; formatting, once picked, puts the
  toolbar above the row until it is closed. A long press on Send schedules the message (below).
  The keyboard goes away as in other chat apps: dragged down with the timeline, or with a tap
  anywhere in the timeline (a tap on a message, a reaction or a link too; scrolling doesn't).
  Read at the newest, the timeline keeps it in sight as the keyboard comes up or the field grows,
  and a message the user sends takes the timeline down to it from wherever they were reading.
  A direct chat's avatar (header, room list, start of the chat, room info) takes its colour from
  the other person, as their messages do (`avatarId`).
- **The composer writes formatting as markers.** The native text field holds plain text;
  `Format`s insert and remove markdown-style markers (`**bold**`, `_italic_`, `~~strike~~`,
  `` `code` ``, `[text](url)`, `- `/`1. ` lists, `> ` quotes, ``` fences), and lists and quotes
  continue on a line break. Two markers the toolbar doesn't offer are Matrix's own:
  `||spoiler||` (`<span data-mx-spoiler>`, `[Spoiler]` in the body) and `$$latex$$`
  (`data-mx-maths`, its LaTeX the fallback). On send, `state/format.ts` turns the text into the
  body and the Matrix HTML the desktop's rich field sends (as Rune's `to_html` writes it), HTML
  only when formatted; `editDraft` writes a message's HTML back as markers and pills for an
  edit. Markers are read a line at a time, except a spoiler: a `||` pair over several lines is
  closed and opened again on each line it covers, after the line's prefix, blank lines
  included, never into a code block, and only when a later line closes it; the body gives the
  whole a single `[Spoiler]`. An edited message's spoilers don't come back as markers, which
  can't carry any words (a `||`, a fence or a backtick inside would end or break the spoiler and
  show the rest): each is a spoiler pill (below), its words only, as the engine's `to_pills`
  makes it for the desktop. A link or mention around a spoiler comes back as its content; a
  span marked both spoiler and formula is a spoiler.
- **Mentions and custom emoji are pills beside the text** (`state/pills.ts`, the engine's
  `html.rs` pill ids: `user:@…`, `room:!…`/`room:#…`, `everyone`, `emote:mxc://…`). A picked
  suggestion inserts its label into the draft (`@Grace Hopper`, `#design`, `@room`,
  `:party:`) and adds the pill to `ComposerState.pills` bound to where it was put
  (`DraftPill.start`), not to its label: the same words typed elsewhere stay text, and two
  people with one name keep their own IDs. Each change of the draft moves the pills after it
  (`trackPills`: the edit is what lies between the old and new text's common start and end,
  the caret settling where that is ambiguous in repeated text; a suggestion, an emoji or an
  edit's own text place theirs directly). A change the app makes at known places (the
  toolbar's markers and prefixes, a list continued, a link) carries its exact `Splice`s and
  moves the pills by them (`spliceDraft`), since a diff would see `**` put either side of a
  pill as one change across it. A pill whose label was edited, or that now sits inside a
  longer word (letters and digits; `_`, italic's marker, doesn't join), is dropped (Slack's
  behaviour: a broken mention is text). A refused
  edit comes back with its pills and the message's own. A spoiler pill (`spoiler`, made only by
  `editDraft`) is a range instead: words typed or deleted inside it stay hidden, words typed at
  either end stay outside, a cut across one end keeps the rest, and only deleting all of it
  ends it; it stands even inside a longer word. The field draws it on the muted colour. It goes
  as `<span data-mx-spoiler>` (line breaks as `<br />`) and `[Spoiler]` in the body; inside code
  or a formula, which would show its words, those end around it and it goes as its own spoiler
  (in a code block it stays in the block, which readers then draw as text, below).
  On send each placed label becomes one private-use character while the markers are parsed, so
  markers around it format it and nothing in a name reads as a marker (only characters the
  draft doesn't hold are used, so one typed or pasted stays text; editing a message's HTML back
  into a draft does the same). They come from the BMP's private use area, then planes 15 and
  16, over 137,000 in all; a draft holding so many that a pill gets none (more than a Matrix
  event carries) is not sent, edited or scheduled at all, since its spoilers' words would go out
  as plain text: the draft stays as it is and a notice says why. A pill then goes as the
  engine's HTML (`<a href="https://matrix.to/#/@…">Name</a>`, the ID one percent-encoded segment
  but for `@`, `#`, `!` and `:` as the engine's `mention_link` writes it, `permalinks.ts`
  `mentionLink`, so a `/` in it can't cut it short; `<img data-mx-emoticon …>`,
  `@room` as plain text) and its people as `Outgoing::Text.mentions` (`m.mentions`, always
  sent, empty when nobody), edits included. `m.mentions` comes from the parsed runs, not the
  draft's pills: only a pill sent as a live mention counts (a person's matrix.to link, spoiler
  or not; `@room` as words a reader sees), so one in code, a code block or a formula (sent as
  its label) mentions nobody, nor does `@room` hidden in a spoiler (`/spoiler` alike). The field draws placed pills in the accent
  (`TextInput` children, no `value`).
- **Suggestions** (`state/suggestions.ts`, pure, from the word before the caret,
  `triggerAt`): `@` people in the room from its whole member list (fetched when first asked) and
  `@room` in a group; `#` joined rooms; `:` and two letters the room's custom emoji
  (`ListImagePacks`, user pack first) then standard emoji; `/` at the start the commands. They
  list above the field, as Slack's do; the field reports the caret only while the draft holds
  one of the signs, so plain typing still redraws once a keystroke.
- **Slash commands** (`state/slash.ts`): `/me` (an emote), `/shrug`, `/tableflip`, `/unflip`,
  `/lenny` (the face before the text), `/plain` (no formatting), `/spoiler` (the text as
  written in one `<span data-mx-spoiler>`, line breaks as `<br />`, never through markers, so
  nothing in it can end the spoiler early; `[Spoiler]` the whole body), `/invite`, `/join`
  (opens the room once joined; the argument is a picked pill or read as a typed link,
  `parseTyped`, so a room ID without a server, as room version 12 writes them, or a pasted
  matrix.to link with its `via` servers works), `/leave` (asks first with the room menu's confirmation, `ui/askToLeave`, deleting a direct chat as it does; the composer empties either way, as the desktop's; back to Home once left), `/topic` (`ChangeRoom` with `RoomSetting::Topic`), `/nick`
  (`SetDisplayName`). A command acts in the draft's place; the reply and attachments wait for
  the next send. An unknown command or one missing its argument keeps the draft and says so;
  `//text` sends `/text`. Each failure says what failed (`notice.invite`, `notice.join`, …).
- **Stickers and custom emoji** come from image packs (Matrix 1.19; `ListImagePacks`, kept per room in
  `AccountData.packs`, with whether the account may add a pack there in `packsMayAdd`): the
  emoji picker, writing (not reacting), offers the custom emoji first as pills.
  - **One sheet for stickers and GIFs** (`app/stickers.tsx`), the composer's single "Stickers &
    GIFs" entry, its two tabs a native segmented control (`ui/people/Segments`). Stickers: a
    search over short codes and descriptions, the stickers the account sent lately first
    (`Settings.recentStickers`, 16 per account, saved with the settings), then each pack's
    (the user's own as "Your stickers"), and Manage; tapping sends `Outgoing::Sticker`.
  - **GIFs come from GIPHY with the user's own API key**: an open-source app can't hand out
    one key to everyone. The key lives in the secure store (`engine/giphyKey.ts`, outside the
    settings file), read at launch into state as `giphyKey`. Saving or removing it
    (`saveGiphyKey`) waits for the secure store, one write after another (the last asked for is
    the last kept), and changes `giphyKey` as each one is through, so it always shows the key
    last kept; a failure keeps what was shown and says so (saving and removing in words of their own). The form waits meanwhile; the GIF tab asks for it (why, a button to GIPHY's
    developer dashboard, the field) until there is one. A key kept is never shown again, nor put
    in a field: Messages & media → GIF search (`app/settings/giphy.tsx`) says one is saved and offers
    Replace (an empty field, Save and Cancel) and Remove, and a key GIPHY refuses opens the
    empty field at once. Trending shows
    for a blank search; a search goes once typing pauses 500 ms or on Search (beta keys allow
    100 calls an hour), only the latest answer shows (typing drops those on their way), and Load
    more asks for the next page of the search shown, which only that search's GIFs may join
    (`gifPageShown`); a new search that fails leaves nothing of the one before to page through
    (`gifSearchFailed`). Previews play straight from GIPHY's URLs exactly as given (expo-image,
    not cached at all: GIPHY forbids storing its media), in rows in GIPHY's order, so a screen
    reader goes through them in it too (`gifRows`, a row as tall as its tallest, each fitting its
    tile), with GIPHY's "Powered by GIPHY" mark (from its attribution marks,
    `assets/images/giphy-powered-by.png`) pinned below the scrolling grid, always in view, as
    GIPHY asks. A search that fails can be tried again, and a failed edit lists the packs again
    (part of it may have gone through). A tap sends
    `Outgoing::Gif` (the engine sends its giphy.com link as text, which this app plays and others
    show as a link) as a sticker would and closes.
  - **Managing packs** (`app/packs.tsx` from the sheet's Manage or room info's Stickers & emoji;
    `app/pack.tsx`; `app/pack-image.tsx` as a sheet; `app/new-pack.tsx`): the user's own pack,
    the room's (with New pack where the account may add one: `PackEdit::Create`, for which the
    engine picks a state key never used before and names it in `ImagePackEdited`; the new pack
    opens), and other rooms' packs used everywhere. Short codes typed follow the spec's grammar
    (1 to 100 ASCII letters, digits, `-` and `_`, `validShortcode`); pictures already named
    otherwise still show. An
    editable pack takes a new name, pictures from the library (`pickPictures`, uploaded as
    stickers) and, per picture, a short code, a description, sticker and/or emoji, being the
    pack's picture, and removal (confirmed); a room's pack has "Use in all my rooms" and, where
    the account may, Delete (confirmed). Others' packs are read-only. Each change is one
    `EditImagePack`; once it finishes every pack list the account holds is listed again (the
    user's own pack shows in each), and a failure is a notice with the engine's reason.
  - **Received stickers** (`Attachment.sticker`) draw on their own, no frame, fitted into
    160 points from their dimensions, from the file as sent so they keep moving; a long press
    on a sticker or a picture offers "Add to my stickers" (`AddImages` to the user's pack from
    the message's media, a sticker's name as its description). A picture sent encrypted
    (`isEncryptedMedia`: its handle names a `file`) asks first: the engine uploads a copy
    unencrypted, which the homeserver, and anyone with its link, can see. Custom emoji in messages are drawn
    inline from their `mxc://` URI, as a media handle written the engine's way
    (`mxcMedia`: `MediaSource::Plain` as JSON), the one handle the app writes itself. Any `<img>`
    from `mxc://` is one (label: `alt`, else `title`), marked `data-mx-emoticon` or not, as the
    engine's `to_pills` reads it: the SDK's sanitiser drops that attribute. Other images show
    their `alt`.
- **Locations.** The foreground location permission supplies a device fix. Without one the
  picker shows a labelled GeoJS IP estimate. A one-time location follows the composer's reply
  or thread. Live sharing belongs to the room and runs for the length picked under "Share live
  location" (an hour, a day, or until stopped: `LiveDuration`, each choice starting at once). A
  user-initiated expo-location task continues delivering fixes while the phone is locked
  or another app is open. Android shows a foreground service notification and iOS shows its
  background location indicator. The engine ends each share on stop or expiry; the watch has no
  length of its own, and the last share to finish unregisters it. A headless restart discards an
  orphaned watch.
  A location card opens the conversation's map (`app/location-map.tsx`, full screen under a
  native header with Open in Google Maps and an X): one MapLibre map with everyone's recent
  place as an avatar pin, the desktop's rules (`mapPins`: each sender's newest place in the room
  or thread, a live share while it runs or a place under a day old, and the card's own in its
  sender's stead unless it is an ended live share they have a newer place than), and a card floating at
  the bottom listing them (until when a live share runs, else when it was shared; Stop sharing
  on the user's own). The card's place is centred at street level; a row or pin centres its
  person, and the button at the top right comes back to them. Pins follow the timeline, and the
  camera follows the focused person's live place until the user moves the map.
  Turning off maps keeps the places and coordinates available without loading tiles.
- **Scheduled messages** (MSC4140): a long press on Send (text, or a command that makes a
  message: `/me`, `/plain`, `/spoiler`, the faces; not an edit, not with attachments, which
  upload at once; anything else says why and keeps the draft, `scheduleProblem`, checked again
  when the time is picked) opens the schedule sheet (`app/schedule.tsx`: in 30
  minutes, in an hour, tomorrow at 9:00, next Monday at 9:00 with when each is, or a custom
  date and time through `@expo/ui`'s date-time picker, at most 30 days ahead), which sends
  `Schedule` with the delay worked out in local time (`state/schedule.ts`). The composer shows
  "N scheduled messages" above itself for its room, kept current while the conversation is
  open (`ui/composer/useScheduledRefresh`, timed by `state/schedule.ts`: `ListScheduled` when
  it opens, when the app returns to the foreground, and when the soonest message's send time
  passes, once a due time, then every 30 s while the server still lists it, so a sent one
  leaves the bar; a timer is capped at what JavaScript's can hold); the bar opens the list (`app/scheduled.tsx`) to send each now or cancel it
  (`UpdateScheduled`). A refused schedule gives the composer back: text, pills and the message
  it answered. Should the composer hold something else by then (new text, a reply, files, an
  edit), the draft waits in `ComposerState.refused` and comes back once that timeline's
  composer is empty again (`withRefusedBack`, applied on every composer change), as refused
  edits wait in `kept`; like those it lives for the run only. Sends are planned as
  data (`state/outgoing.ts`): text with the reply first, then each attachment as
  `Upload::Path`. A picked picture waits in the composer as a thumbnail, any other file as a
  chip; what is a picture is decided by the picker's media type, then the file name's extension
  (`attachmentKind`), so a picture handed over without a type still shows as one, and one that
  then fails to decode turns back into the chip; voice memos are AAC `.m4a` from expo-audio, sent with a 100-point waveform
  from the recorder's metering (read 20 times a second, `waveformFromLevels`, on the desktop's
  scale).
- **Voice memos** look and behave as the desktop's voice card (ADR 0007), with the same pure
  arithmetic in `state/voiceCard.ts`. Recording, a blurred glow (`boxShadow`) surrounds the
  composer's field; its brighter halo's opacity is a Reanimated shared value the metering sets,
  so nothing re-renders for it, and it holds half lit under reduced motion (`VoiceGlow`). In
  the timeline, `AudioCard` makes its player only once the clip is wanted (play, a seek), so
  memos scrolled past make none; it shows play beside the waveform bars, a dot to drag (the
  bars' own responder; only letting go seeks, so the list taking the gesture leaves the clip
  where it was), the time, and once loaded the speed button (`settings.playbackSpeed`: 1×, 1.5×, 2×,
  pitch kept by expo-audio). One clip plays at a time (`audioFocus.ts`). A clip that plays to its
  end pauses and rewinds (Android's player would otherwise play again at the next seek); one
  moved to its very end waits there. expo-audio reports a paused clip's place only while it
  plays, so the card keeps where a seek left it.
- **Calls** keep the desktop's shape: the same commands and events, folded by the reducer;
  `ui/call` (header buttons, ring cards over every screen, the call bar on the tab screens) and
  the stage as a full-screen modal (`app/call.tsx`) that opens by itself when a call starts or is
  answered and closes when it ends. Pure parts (what the stage says per phase, tiles, controls,
  notices) live in `ui/call/stage.ts`; actions in `state/actions/calls.ts` ask for
  the microphone (and camera) first and send at once when they're already allowed. Rings buzz
  and loop the desktop's chime (`assets/sounds/ring.wav`, rendered from its `chime`) unless
  rings are silent.
- **The call screen and conversation notifications** come from a native module of the app's own
  (`modules/system-notifications`), where expo-notifications can't reach:
  - _Rings:_ while the app isn't in front, a ring rings on the system's call screen
    (`showCall`): CallKit on iOS (one call per ring, its UUID derived from `account|room`, so a
    ring reported by a push and again by the engine is one call; ended at its lapse, or by
    `endCall` when the ring leaves the store), Android's call-style notification on a ringtone
    channel with Decline, Answer (voice) and, for a video call, Answer with video, as the ring
    cards. Over the lock screen the full-screen intent opens the ring's own screen
    (`RingActivity`: the caller and the same buttons, nothing of the app), whose answers ask to
    unlock before the app opens. In front, the app's own ring cards ring as before, and their
    chime plays only then; a ring moves with the app (to the call screen when it goes to the
    background, back to the card on Android when it comes to front or the ring reaches the store
    in front, even one a push put on the call screen; a push read while the app came to front
    posts nothing), and `RingEnded` takes the
    call screen down even for a ring that never reached the store (out of front the call screen rings; with ring sounds off Android's
    rings silently, on a channel of its own without sound, since `setSilent` would keep its
    full-screen call screen from showing on a locked phone; CallKit as the phone's settings say). A ring answered on the call screen
    stays there until its own call ends (`CallEnded` for its room), so CallKit holds the call;
    a CallKit reset hangs up the calls it answered.
    CallKit keeps a tombstone of a ring declined on its screen or lapsed, so the engine hearing
    it later doesn't ring again; the app ending a ring (`endCall`, its ring left the store) is
    final and clears it, so a redial rings. A push's ring rings at most two minutes, as the
    engine's (`RING_CAP`), and one the running engine saw end while the push was read stays
    down. With nothing running, a push's ring stops at its own lifetime (Element Call's is 30 s)
    rather than when the caller gives up: nothing syncs without the engine, and a MatrixRTC
    call's end is a membership change no push rule sends.
  - _Actions_ come back as `NotificationAction`s (answer, decline, hangUp, reply, open): through
    the module's `onAction` while JavaScript listens, else queued for `takePendingActions` (an
    Answer that launched the app), never both. An answer or decline waits up to 30 s for its ring
    to reach the store (`whenRinging`: a cold start's first sync); an answer whose ring never
    comes, or that the engine doesn't take (the microphone refused, the ring gone), takes the
    call screen down; a hang-up before the engine took the answer declines the ring instead
    (once it reaches the store), and the call screen keeps its memory of it meanwhile. A
    hang-up after it is `HangUpIn` the ring's room: the engine, not the lagging store, decides
    whether that is still the call under way, so a late End never ends a newer call. A reply
    waits the same for its account to be restored; on iOS, a reply holds background time until
    it is queued: taken natively when the response arrives (`ReplyTime`, a delegate of
    expo-notifications' notification center from launch, since expo-notifications completes the
    response at once) and ended by JavaScript, on expiry or after 25 s, whichever is first. Android's activity is the launcher, which any app may
    start: it takes only answer and open, and only from intents carrying the install's secret
    (`Actions.token`). A conversation's messages post in the order they came
    (`inTurns`, one queue for pushes and the running engine: a push takes its turn when it
    arrives, and whether the message was shown already is asked in the turn), whatever each
    sender's picture or read waits; a call rings as soon as it is read. A push that couldn't
    read its message ("New message") is provisional: it doesn't count as shown, and the full
    notification, once the sync or a later push reads it, replaces it without alerting again
    (`MessageNotification.quiet`, silent on Android). What is up for a message is asked of the
    system (`alreadyUp`): the push that posted it may have run in a JavaScript context gone since,
    or in the iOS extension, which marks the generic text it delivers `provisional` (its own
    fallback, and the library's `Shown.provisional` for an event it couldn't decrypt). On Android
    a message already in its conversation notification is left as it is (`showsMessage`, asked
    before a generic one too), and each message takes its place at the time it was sent
    (`Notification::sent_ms`), however late it was read, the newest keeping the tap and the
    replies. On iOS a
    replacement shown in front is listed without a banner. A
    message
    up in full already (the extension's, while the app was suspended) isn't shown again. A first room
    list doesn't clear conversations it finds read: it comes from the local cache, written
    before a message notified while the app was closed. Android's copy of a
    posted notification lags `notify`, so the module keeps each conversation as last posted for
    a few seconds (dropped when swiped away). One notification response expo-notifications hands
    over twice (its saved copy and its event) acts once. A reply waits up to 10 s for a room the
    first sync hasn't brought (joined elsewhere a moment ago); one that didn't go says so with
    its words in a notification of its own, awaited before the task ends (on Android not inside the conversation, which reading the room takes down; one that went joins the conversation). A tap drops the module's cached copy of a conversation as a swipe does. A conversation's notification is the room's: reading one thread of it leaves it up until the room is read. A room
    read in the app takes its conversation's notification down (`conversationsRead`), with any generic one a push posted for it (`genericIn`; a "Not sent" reply stays), so the
    next message doesn't bring the read ones back. A push for a poll reads as its question. Each message's reply boxes are their own pending intents, so a newer
    message can't retarget a reply being typed. On Android, Decline and the
    replies go through a broadcast receiver to the headless JS task
    `BetterMatrixNotificationAction` (`engine/notificationActionTask.ts`), which uses the running
    engine or, with none, `act_on_push` (holding the crypto store's cross-process lock under a
    name of its own per client, so neither the engine's sync nor a second reply writes it
    meanwhile, and under a transaction ID per reply typed, so Android redelivering the task
    after the app died sends it once; with the engine running such a reply is `ActOnPush`, the
    same send under the same ID, once the engine's sync knows the room, since the send queue
    makes its own IDs, given up after `SEND_WAIT` (15 s, a server's 429 asking longer) so the
    task, 60 s, still says "Not sent"; either way the reply carries the body and HTML the
    composer makes of it, `outgoingText`, so a spoiler's words never reach the plain body, and
    its conversation shows that body); Answer and taps open the activity (Android 12 forbids
    notification trampolines). CallKit's mute and hold aren't wired and spring back.
  - _iOS with no screen up_: under the scene life cycle (Expo SDK 58) React Native starts only
    when a screen connects, and iOS launches the app for a VoIP push, CallKit's Answer or End,
    or a notification's reply without one (expo/expo#52878). `ScreenlessStart` starts it without
    a screen then (`initializeReactHost`, handed over by the app delegate, which owns the React
    Native factory a module's pod can't reach: `plugins/withScreenlessStart.js`, release builds
    only), and `notificationActionTask.ts` boots the engine, which carries out the queued action
    or the reply's notification response; a screen connecting later finds that engine running
    (`runningStore`). A cold launch's link then reaches `Linking`'s events, not
    `getInitialURL`. In front, the app's chime stays quiet while CallKit still rings for the
    same calls, and a VoIP push arriving in front is ended at once (the app's card rings).
  - _Android messages_ show as conversations (`MessagingStyle`, `showMessage`): one notification
    per room, messages stacking, the sender as a `Person` with their picture, the room's name in
    a group, RemoteInput boxes for Reply and Reply in thread; the conversation is posted again
    at once, so the system's spinner stops, and the reply joins it once the engine took it
    (queued), or "Not sent: …" when it failed (`showReply`). Without the module (Expo Go) messages
    fall back to expo-notifications with the same categories, and calls to the ring cards.
  - _iOS messages_ stay with expo-notifications (categories `message` and `message-in-thread`,
    whose text-input actions don't open the app) and the extension, which sets the category,
    puts `thread_root` in the push's data, and shows a communication notification
    (`INSendMessageIntent` with the sender's `INPerson` and picture; the app has the
    communication notifications entitlement). Its text then leaves out "Grace:" (`sender_body`):
    the system names the sender.
  - _Rings while the app isn't running:_ a push that is a ring (`PushContent::Call`) rings the
    same call screen. Android's push task shows it from the headless fetch. iOS's extension hands
    it to the app with `CXProvider.reportNewIncomingVoIPPushPayload`; the app, registered with
    PushKit for VoIP at launch (no VoIP token is sent anywhere: no direct VoIP pushes, so the
    gateway and Expo stay as they are), reports it to CallKit before PushKit's completion, as iOS
    requires, and ends at once a payload that names no live ring. The extension's own
    notification still shows (it can't drop a push), without its sound and passive (no banner
    beside the call screen; a call notification donates no message to Siri).
- **Call layouts are the desktop's, ported as pure TypeScript** (ADR 0009):
  - _Planner:_ `state/callLayout.ts` is `state::call_layout` line for line (Auto, Grid, Focus;
    tile identity by participant key and surface kind; equal 16:9 cells paging before 160×90 pt,
    25 a page; the one-to-one self-view inset; the participant strip beside the focused surface
    when the stage is at least 640 pt wide and 1.5 times as wide as tall, else below, 18–40%),
    with its tests ported one for one.
  - _The call's view:_ `state/callView.ts` is the rest of `state::call` — `CallView` (layout,
    page, self-view, Full video / Fill tile per camera, strip, chat), kept in
    `State.call.view` beside the engine's `CallInfo`. The reducer starts a new call from the
    default view and reconciles the same call's view on every `CallUpdated` (a departed
    participant or ended pinned share returns to Auto); the actions (`setCallLayout`,
    `pinCallTile`, `toggleCallSelf`, `toggleCallFit`, `pageCall`, `setCallStrip`,
    `showCallChat`) are pure view changes. Speaker focus is the desktop's state machine
    (`hearCall`: loudest unmuted remote for 1.5 s, the 400 ms speaking hold), followed from the
    store's levels by one follower per store (`ui/call/useCallAudio.ts`), so going between the
    stage and the chat keeps the speaker, and a stage redraws only when the rings or the focus
    change.
  - _Watching:_ only planned tiles mount, and a `CallVideoView` watches its video while mounted
    (below), so the plan alone decides what is watched: hidden pages, a hidden self-view and
    a strip's other pages convert no frames, and hiding self-view never stops the camera.
    Going between the stage and the chat remounts the views, so a video may be unwatched and
    watched again across the transition.
  - _Stage_ (`app/call.tsx`, `ui/call/CallTiles.tsx`): the native header carries the room's
    name, the way back and the call layout menu (`Stack.Toolbar.Menu`: Auto, Grid and Focus
    for a video call with the current one checked, then Hide / Show self-view). Tapping a video
    tile pins it in Focus; cameras big enough carry the desktop's Full video / Fill tile button;
    swiping or the paging row turns pages; the strip's divider drags (or adjusts by screen
    reader) within 18–40%. The controls are the phone's (microphone, camera, switch camera,
    loudspeaker) plus Show chat and hang up.
  - _Source aspects are unknown on phones:_ the engine shapes each frame to its view in Rust
    and reports no source size to JavaScript, so every surface plans at 16:9 and cameras
    default to Fill tile (the desktop measures `Pixels` and shows portrait cameras whole).
    The planner already takes aspects (`Aspects`, by `VideoId`); reporting them needs an event
    from `matrix-ffi`'s video sink.
- **Chat during a call is the call's room with a compact stage on top** (the phone's form of
  the desktop's chat below a compact stage; one surface at a time on a phone). Show chat on the
  stage sets `view.chat` and `router.dismissTo`s the call's room: back to it when it's under
  the stage, else in place of the stage. While `view.chat` is set, that room's screen renders
  `ui/call/CompactCall.tsx` above its timeline: one surface at a time for a video call (the
  desktop's compact plan: the main surface first, then every other participant and screen,
  by swipe or arrows), a row of faces for a voice call, and small controls (microphone,
  camera, back to the call, hang up). Tapping it, the back control, the header's Return to
  call or the call bar open the full stage and clear `view.chat` (`useOpenStage`), so the
  stage and the chat never show at once. The compact stage needs no route of its own, the
  room's composer and keyboard handling stay as they are, and the choice lasts for the call
  like the desktop's display preferences.
- **Call media is native and never crosses JavaScript.** A local Expo module
  (`apps/mobile/modules/call-media`, Kotlin and Swift) does what the engine can't on phones:
  - _Android start-up:_ libwebrtc needs the Java VM and the application context before its
    audio device module exists. The module's `CallMediaNative` loads `libmatrix_ffi.so` with
    `System.loadLibrary` (the turbo module only links it, which doesn't run `JNI_OnLoad`), so
    `JNI_OnLoad` (`matrix-ffi/src/android.rs`) hands libwebrtc the VM, and
    `CallMediaNative.initialize(context)` runs `initialize_android_context` at module creation.
    libwebrtc's Java half (`livekit.org.webrtc.*`, `libwebrtc.jar` from the prebuilt download)
    ships in the app: `bun run ubrn:android` copies it to `packages/matrix-native/android/libs`
    and the module compiles against it. Its native methods are found by name, so
    `matrix-ffi/build.rs` keeps and exports libwebrtc's `Java_livekit_org_webrtc_*` symbols
    (`webrtc-sys` asks for that in its own build script, but a dependency's link arguments
    never reach the final library).
  - _Video views:_ `CallVideoView` (a `TextureView` on Android, a layer on iOS) registers with
    the bridge for one `VideoId` (`matrix-ffi/src/video.rs`): the bridge keeps the engine's
    handle and sends `WatchVideo` with a sink that draws every frame into each view showing that
    video, cropped (cameras) or letterboxed (screens) to the view's shape in Rust; the last view
    to go sends `UnwatchVideo`. Android draws into the `Surface` through `ANativeWindow`; iOS
    gets a C callback (`bm_video_*`, `native.rs`). Views are keyed by call and video, since
    each call numbers its videos afresh.
  - _Camera:_ the app registers its camera with the engine once (`registerNativeCamera`, a
    UniFFI foreign trait the JavaScript side forwards to the module): the engine starts, stops
    and switches it as it would `nokhwa` (a platform camera, ADR 0009), and the camera's frames
    go to the engine natively (Android: libwebrtc's own Camera2 capturer, I420 over JNI; iOS:
    AVFoundation NV12 over `bm_camera_frame_nv12`), rotated upright in Rust. On iOS upright is
    the camera's rotation coordinator's angle for level video, which differs between cameras
    and follows the phone as it turns; the capture connection is asked for that turn and the
    rest is passed on. Cameras are named
    `front`, `back`, … and the stage's switch button picks the next.
  - _Audio route:_ communication mode while a call runs (`AudioManager` on Android, the
    `voiceChat` session on iOS). A call starts on a connected headset, else the earpiece for
    voice and the loudspeaker for video. The module lists the routes (earpiece, loudspeaker,
    each headset; on Android every device the platform offers for calls, a hearing aid too, and
    before 12 the earpiece, or a wired headset in its place, and the loudspeaker; on iOS headphones without a microphone take the earpiece's
    place, as iOS won't play there while they are in, and stay listed under the loudspeaker) and reports changes; the stage's audio
    button switches between two and asks in the platform's chooser once a headset makes more
    (`ui/call/audioRoutes`), as the phone's own call screen does. The store's call sets it (`installCallAudio`, from `boot`),
    not a view, so a call answered on CallKit with no screen up gets it too.
    Without the module (Expo Go, tests) calls still work as voice: the stage shows faces and hides
    the camera and speaker controls.
- **Screen sharing** is desktop-only: libwebrtc has no desktop capturer on phones, so
  `start_screen` reports it unavailable there.
- **TLS uses ring on phones.** `Engine::start` installs rustls' `ring` provider on Android and
  iOS (aws-lc on desktops): aws-lc's jitter-entropy self-test crashes on Android, where its
  weak sized-free hook resolves to non-code. Both reqwest versions in the tree take the
  process default provider.
- **Android trusts Mozilla's roots.** reqwest's platform verifier needs a Kotlin component (an
  AAR from the verifier's own Maven repository) and JNI set-up; until the app ships those, every
  HTTP client on Android (`src/tls.rs` in matrix-core: the account clients, discovery, links)
  trusts `webpki-root-certs` instead. User-installed CAs and the system's revocation checks are
  not honoured there yet. Desktops and iOS keep the platform verifier.
- **The OAuth return** is caught before the router: `src/app/+native-intent.ts` keeps the
  redirect URI from being routed, and because Android's Custom Tabs can report "dismissed"
  before the redirect arrives, the sign-in waits 1.5 s for it before treating the browser as
  cancelled.
- **Permalinks** ([0008](0008-people-and-rooms.md)) reach the app three ways: the `matrix`
  scheme on both platforms (`app.json`'s `scheme`), `https://matrix.to` on Android through an
  intent filter (`android.intentFilters`; unverified, as matrix.to is not ours: Android 12 and
  later open it in the app only once the user allows the app's supported links in its settings,
  or picks it in the chooser), and links in messages. iOS can't claim matrix.to: universal links
  need the domain's `apple-app-site-association` to name the app, so there matrix.to links open
  Safari (which offers the app through matrix.to's own page) and only `matrix:` links open the app.
  `+native-intent.ts` keeps a permalink from the router (`initial` → `/`, else `null`) and
  leaves it in the link inbox (`ui/links/inbox.ts`); `LinkOpener` opens it once an account's
  room list arrived and the router is mounted, so a link that started the app, or came while
  signed out, waits. Opening is synchronous and pure (`state/linkRoute.ts`, with the TypeScript
  parser `state/permalinks.ts` that runs the engine's vectors): a joined room by ID pushes the
  room at the linked message (`routes.room(…, eventId)`, switching the account on screen), and
  anything else pushes the link screen (`app/link.tsx`, a fitted sheet), which previews and joins
  through `state/actions/links.ts`. Message links (`openLink`), mention pills of rooms the account
  hasn't joined, and `matrix:` anchors (now kept by `state/html.ts`) go the same way, for the
  timeline's account; a matrix.to anchor to a message stays a link rather than a pill, so it
  opens at the message.
- **Timelines open while their screen is mounted,** counted per timeline
  (`retainTimeline`/`releaseTimeline`), not on focus: sheets over a room (message actions, the
  emoji picker) blur it, and reacting, redacting and voting need its timeline open. Focus still
  decides what is on screen (`state/focus.ts`): read markers and quiet notifications.
- **A tapped notification** opens its room, or the invitation's sheet when it is about a
  pending invitation (`tapRoute`), once the account's lists know the room as joined or invited:
  the cached list from before the first sync may lack what came while the app was closed, so a
  tap waits for sync, up to 15 s, then opens the room.
- **Typst source** (ADR 0007) opens from the actions of a received Typst image. The sheet
  (`app/typst-source.tsx`) reads the snippet from its room or thread timeline and offers
  selectable text and Copy code.
- **Developer tools and widgets** follow the desktop (ADR 0006, ADR 0008) in the platform's
  shapes: "Show hidden events" is a switch in Preferences (`Settings::showHiddenEvents`), and
  the timeline plan gives each hidden event a line that opens its source; "View source" in a
  message's sheet opens `app/event-source.tsx` (selectable JSON, Copy JSON). A room's details
  lead to `app/widgets.tsx` through the **Integrations** row. Widgets are listed meetings first (a muted "Join"), a tap runs one
  in the app (a meeting joins), a long press offers Open, Open in browser and Remove; the
  header's + is a native menu with Start a meeting (where the room offers one,
  `RoomSummary::can_start_meeting`, ADR 0012) and Add widget. Manage integrations is a separate row.
  Widgets run
  in an in-app web view (`react-native-webview`, `app/widget.tsx`). Teams and Zoom join links open
  in the system browser (ADR
  0012): `WidgetRun` (`state/actions/widgets.ts`) starts the run with `store.run`, answers the
  page, the permissions (a sheet with a switch each; an empty question withdraws it) and the
  terms (shown in the screen, with links), and cancels the run when the screen closes. The
  bridge's scripts and filters are pure functions (`state/widgets.ts`):
  - A random token per screen (`expo-crypto`) in the main-frame script, messages from the page's
    origin only, `window.postMessage` taken over so the page never hears its own requests. The
    script installs once per document, ignores frames inside the page, and reports each
    document's start and load (`WidgetLoading`, `WidgetLoaded`), so History API changes, which
    the web view reports as loads, aren't. On Android the patched web view registers it at
    document start (`addDocumentStartJavaScript`, where supported); a document on the page's
    origin that reported nothing by its load's end gets it injected then.
  - Engine messages go in only while the main frame's address is on the page's origin, and the
    script itself checks `window.location.origin` before the message exists in the page. A
    repeated `WidgetPage` for the run reloads the page; an `OpenUrl` (an HTTP widget, no
    bridge) opens the browser and closes the screen.
  - A bridged page stays on its origin (others open in the browser; one that commits anyway
    counts as a new document); a meeting may go anywhere on the web (join links redirect).
    Every scheme reaches that policy (`originWhitelist: ['*']`), and a navigation whose frame
    Android doesn't report counts as the top's.
  - The widget screen needs a one-time launch code the app registers before opening it
    (`state/launches.ts`), so a link alone opens nothing.
  - Permissions: the sheet (and the browser flow's alert) answers only the question it was
    shown for, by its number; a withdrawn question closes it unanswered.
  - Media: meetings play inline without a gesture; their camera and microphone go to the
    approved host only (iOS `prompt`: WebKit asks per site; Android `grantIfSameHostElseDeny`
    with the host in `mediaCaptureHost`, which the patched web view checks natively, ADR 0012),
    and a redirect to another host asks first (Android). Other widgets are refused natively
    (`deny`). No widget gets the location (`geolocationEnabled: false`, and every page's main
    frame has geolocation fail, its prototype included). Load errors end the run and log only
    their code.
  - "Open in browser" answers a permission the engine asks first (an alert naming who learns
    it).
    The room header's video button is the one meeting control: it runs the first of the video call
    (where calls work), joining a pinned meeting and starting one (where offered); a long press
    offers the others (`videoOptions`); during a call, beside the Join pill, it keeps only the
    meeting options. `/meet` and the room menu start a meeting where offered; room details count
    the widgets (`roomWidgetCount`). Scenes: `widgets`, `meeting`, `meeting-start`,
    `meeting-command`, `widget-permissions`, `integrations`.
- **Room changes and the room log** follow the desktop (ADR 0006). Changes only the room log
  lists (`logOnly` in `state/roomLog.ts`, mirroring `RoomChange::log_only`) take no row unless
  the device setting `showRoomChanges` is on (Messages & media, Room changes); left out, they pass
  like an undrawn hidden event, so message groups and runs of joins or leaves continue across
  them. `planTimeline` drops a date divider when nothing drawn (a message, a room event line, a
  hidden event, the start or a thread's reply count) follows it before the next divider; the
  "New" marker doesn't count. FlashList says its start was reached only on reaching it, not while
  the reader stays there, and a page that leaves nothing to draw gives it no start at all; so
  the timeline also asks for the page before by itself while nothing draws or the topmost row on
  screen (found by its key, or at its last reported place when the SDK replaced it, as a date
  divider; the loading and failure rows aside) is one of the plan's first three (`wantsOlder`),
  until a page moves the start off screen or history begins. Room info
  opens the room log (`app/room-log.tsx`, pushed): every
  room event of the room's main timeline, newest first, without what ignored people did
  (`roomLogOf`), each with the sender's picture, the timeline's sentence and its date and time.
  It retains the room's timeline while it shows, and "Load earlier" pages it back with
  `loadOlder` until it reaches the start.
- **Message HTML** is parsed by a small tokenizer of our own (`state/html.ts`) into a safe node
  tree: only the desktop's allowed tags become formatting, links keep `http(s)`, `mailto` and
  `ftp`, reply fallbacks and scripts are dropped, nesting is capped. Nothing renders raw HTML.
  Matrix's inline objects become inlines of their own, as `html.rs` reads them: mention pills
  (the user's own in the mention colour), spoilers hidden behind a block of the muted colour
  until tapped (while hidden its words are not in the drawn text at all, since a screen reader
  reads a paragraph's text whatever its colours: it draws a blank cover as wide, each character
  a figure space, its spaces and line breaks kept so it wraps alike (`spoilerCover`), and its
  paragraph reads each hidden spoiler as "Spoiler, tap to show" (`hiddenReading`); a spoiler is
  only its plain words, custom emoji as their descriptions, hidden or shown: nothing inside shows its colour or picture or takes a tap; a link or mention
  around a spoiler is neither, its content drawn as it is, so its label or look can't give the
  spoiler away; the engine reads them the same; a span marked both spoiler and formula is a
  spoiler; a code block holding a spoiler is drawn as its lines of text without its code, the
  spoiler hidden in it, as the engine reads it; a tapped spoiler stays shown while its screen
  is mounted, kept by the screen, not the view, by its message, its place in the message and
  its words (`state/spoilers.ts`), so a row the list recycles for another message, or an edit
  putting other words where it stood, shows it hidden; a message whose HTML holds a spoiler
  gets no link card and plays no GIF, since both are taken from the plain body, which may name
  what the spoiler hides, `state/messages.ts`), formulas as Unicode (`state/math.ts`, a
  line-for-line port of `math.rs` run against its `math.json` vectors, bounded as it is: past
  2000 bytes, 32 nested groups or commands, or 8000 bytes of output, a formula shows as its
  LaTeX; a `<div>` formula gets its own line) and custom emoji as pictures in the line.
- **Message kinds:** emotes read "* Name action" (`prepare` puts the name before the first
  paragraph); places are `LocationCard`s; a message the push rules say mentions the user
  (`Message.highlighted`) has a warm tint and bar (`palette.warning`), as Slack marks mentions.
  The "(edited)" label opens the edit history (`app/edit-history.tsx`, `ListEdits`, kept in
  `AccountData.edits`, newest first, the original marked).
- **Jumping to a message:** a quote's tap scrolls to the quoted message, and when it isn't
  loaded pages back as a link's target does (`Timeline`'s `jump`); still not found, the engine
  says where it lives (`LocateMessage`, `openElsewhere`) and it opens there when that is another
  timeline (a reply in a thread, a room message quoted in one); when it is this timeline, the
  search looks for the message the engine located (a quoted edit's original, `MessageLocated`'s
  `event_id`), scrolling there at once when loaded, else paging on past its budget until it
  finds it or history starts (`seekStep`, `quoteHere` in `state/seek.ts`), stopping quietly once a later jump began or its screen left; the app
  says it isn't found when history starts without it or the engine can't find it; the message
  flashes highlighted. How far a search pages is its `Reach`: `near` (a few pages), `local` (a
  search hit in local history: to the start, then it ends quietly) or `located` (the engine
  placed it in this timeline: to the start, then "missing"). A timeline the engine's answer
  opened (`messageRoute`, from a quote or a permalink) carries `located` in its route's `reach`
  parameter, so the confirmation survives navigation: its target search pages to the start of
  history under a jump the screen begins as it opens at the target, stopping quietly once a
  later jump began or the screen left. A permalink to a message in a joined room asks the engine
  where it is (`LocateMessage`) and opens its thread when it is a reply in one, else the room at
  it (`openJoined`, the room when the engine can't tell). Either answer navigates only while
  its jump is the latest one begun and the screen that asked is still on show (`ui/links/jumps.ts`;
  the link sheet stays up while it waits and goes as the message opens): an answer that comes
  after the user went elsewhere or began another jump opens nothing, and says nothing. A jump
  begins at the tap: a quote's (`beginJump`) before it pages back, so a link tapped meanwhile
  is the newer one, and its paging stops quietly once a later jump began or its screen left; a
  link or room pill tapped in a message carries its timeline's screen guard
  (`TimelineContext.shown`); a link opened from a tab's search carries the guard of the screen
  hosting the search (`openSearchLink`), not the results list's, which goes as the pick empties
  the search. Read marking waits for the opening only (`state/seek.ts`): a
  timeline opened at a link's message is positioned once it got there, gave up looking, or the
  reader tapped a quote; a quote's own search never holds it back.
- **QR codes** (ADR 0004): one scanner (`ui/qr/QrScanner.tsx`, `expo-camera`) serves
  verification, signing in with a QR code and linking a device. Matrix's codes are binary and
  the camera's barcode result is lossy text, so a sighted QR code (or a 2.5 s timer) only
  triggers a small picture, which `Command::ReadQrCode` reads in Rust. `QrCode` draws a
  `QrImage` from Views, black on white with a quiet zone. Sign-in and linking share one panel
  (`QrLoginPanel`) driven by `QrLoginStep`s through `Store.run`. Demo scenes show a placeholder
  instead of the camera that reads a demo code when tapped, and the demo engine holds QR sign-in,
  linking and registration until they are answered or cancelled.
- **Demo scenes** (`src/demo`) are the mobile `--scene`: the desktop's fixtures as engine
  events through `apply`, on a demo engine that finishes every command and answers lists,
  searches, sends and calls from the fixtures (media from the app's own assets). Dev builds
  switch to one with the link `bettermatrix://demo/<scene>`, which `+native-intent.ts` keeps from
  the router; release builds never read it. A test boots every scene. The call scenes mirror the
  desktop's: `call-voice`, `call-video`, `call-gallery`, `call-many`, `call-direct`,
  `call-shares`, `call-focus`, `call-chat`, `call-voice-chat`, `call-bar`, `ringing`; the
  layout menu is native and can't be opened by a scene. `preview-gallery` and `preview-audio`
  open a batch Grace posts into #design (two images, a video the demo has no file for, an
  audio clip). #releases holds every message kind the composer sends (`message-kinds`); the
  composer scenes are `mention`, `mention-pill`, `commands`, `emoji-suggestions`,
  `emoji-custom`, `stickers`, `gifs`, `gifs-key`, `packs`, `pack`, `pack-image`, `new-pack`,
  `sticker`, `sticker-actions`, `settings-giphy`, `settings-giphy-saved`, `location`, `location-map`, `schedule`, `scheduled-bar`,
  `scheduled` and `edit-history`. The demo engine answers packs (and keeps edits to them for the
  run, `demo/stickers.ts`), GIF searches (the demo pack's pictures standing in for GIFs), place
  search, edit history, `LocateMessage` and scheduled messages, and serves the demo pack's images from `assets/demo`.
- **The attachment preview** (`app/preview.tsx`) shows one attachment full screen on black: an
  image to pinch, pan and double-tap to zoom, a video in expo-video's player with the
  platform's controls, or an audio clip in a player of ours (`ui/preview/AudioPreview.tsx`:
  large play, a scrubber, time played and length, the timeline's speed setting; one clip at a
  time through `audioFocus.ts`; its file comes through the card's `fetchOriginal`, so a failed
  download says why, with Try again). Images and videos open it from the timeline; an audio card
  plays in place from its play button, and a tap elsewhere on it opens it in the preview.
  - _Gallery of a batch:_ Matrix carries one attachment per message, so a batch is a run
    (`state/gallery.ts`, the desktop's rule): from the opened message, backwards and forwards
    while the neighbour is an attachment from the same sender, the later of each pair within
    5 minutes of the earlier and not a reply. Read markers and entries the timeline doesn't
    draw don't break it; a date divider, a room event, any other message or a thread's root
    (its replies start their own run under it) does. Of the run the
    previewable items stay (images with a picture, videos and audio with a file). Two or more
    get a strip of thumbnails along the bottom (`ui/preview/GalleryStrip.tsx`, the timeline's
    preview sizes, so they are usually cached; the current one ringed in the accent and
    scrolled into view); a sideways swipe steps through them, round past either end
    (`ui/preview/swipe.ts`; not while an image is zoomed in, and not over a video's controls),
    and tapping a thumbnail shows it. The route keeps its one event ID; the item on screen is
    the screen's own state, and the batch is the one around it (`galleryAround`), so an item
    redacted meanwhile, the opened one included, leaves the rest; the top bar's sender, time and
    actions follow it. Each item's content is keyed by its message, so moving on releases the
    video or clip before it.
- **File actions:** message sheets offer Copy image only for images with media, plus Open,
  Share and Download; they never offer Copy message for an attachment filename or empty text.
  Copy Text and Translate take the message's plain text with each spoiler as `[Spoiler]`
  (`messageText`, `blocksText(…, 'hidden')`), the same literal in every language as the body a
  sender writes for one, so what a spoiler hides never leaves the message (nor reaches the
  translation service) before, or after, it is tapped. Other plain text taken from a message
  (a room list's preview line, a reply's excerpt above the composer) is its plain body unless
  its HTML holds a spoiler, whose words a sender may leave in the body: then the HTML's text
  with each spoiler `[Spoiler]` (`spoilerSafeText`).
  Attachment surfaces forward long presses to the message sheet, including image/video
  previews and audio controls. The full-screen preview opens a file-only fitted sheet from
  More or a long press on an image or audio clip (`attachment-actions`), preserving the
  preview when dismissed.
  `attachmentActions` supplies both sheets’ file actions; `AttachmentActions` owns their busy
  state and suppresses repeated actions until completion. Copy image fetches the original and
  passes its base64 bytes to `expo-clipboard`. Open uses `File.preview`: Quick Look on iOS,
  `ACTION_VIEW` on Android. Failure keeps the sheet available for retry and shows a notice.
- **Files leave through the system:** sharing or saving an attachment fetches the original,
  copies it into the cache under its own name and opens the share sheet (Android can also pick a
  folder to download to).
- **Push goes through Expo's push service and our own gateway** (`docs/push.md` is the release
  checklist):
  - _Why Expo:_ the FCM and APNs credentials live in EAS (`eas credentials`), not in the repo or
    on a server of ours, and both platforms get one kind of token (`getExpoPushTokenAsync` with
    the EAS project ID from the app config). Homeservers only speak the Matrix push gateway API,
    so `packages/push-gateway` (a dependency-free handler for Bun or a Cloudflare Worker)
    translates `POST /_matrix/push/v1/notify` into Expo's send API and answers `rejected` for
    tokens Expo reports as `DeviceNotRegistered`. It keeps and logs nothing.
  - _No content leaves the homeserver:_ pushers ask for `format: "event_id_only"`, so the
    gateway, Expo, Google and Apple see an account, a room and event ID, the unread count and
    the timing, never a message. The phone fetches and decrypts the event itself.
  - _One token, several accounts:_ each account's pusher (app ID `chat.bettermatrix.mobile`,
    registered with `append`, so accounts on one server keep each other's) carries
    `default_payload.account`; the gateway sends it with the room, event and count as the push's
    data, so the device knows whose push it is. iOS pushers add a fallback `alert` (in the
    user's language), which the gateway sends as a mutable alert; Android's are data only.
  - _Engine:_ `Command::RegisterPusher` / `RemovePusher` (matrix-sdk's pusher API) and
    `Command::FetchNotification`, answered by `Event::PushContent` (`Message`, `Invite`,
    `Call` for a ring, `Hidden` for what can't be read, `Nothing` for what doesn't notify),
    fetched with matrix-sdk-ui's `NotificationClient` (sliding sync, else `/context`,
    decrypting with the account's store; `MultipleProcesses`, since the engine's own sync runs
    beside it). A ring is read as the sync reads it (`calls::ring_of`: a MatrixRTC `ring`, or a
    one-to-one invite for this user); one already over, or the user's own, is `Nothing`. A
    message carries its `NotificationKind`, the thread it is in and the sender's picture.
  - _Without the engine_ (`matrix_core::push::fetch_without_engine`): one account's store
    opened from the data directory and the secret store, the event fetched, the store closed,
    within 22 s. Its clients hold the SDK's cross-process locks as `push`, the engine's as
    `main`: OAuth refreshes go through the cross-process refresh lock and are saved inside it
    (session callbacks on every client, which read the tokens back when the other process
    refreshed), and those callbacks are the only place tokens are saved. A store directory is
    found under the data directory wherever the account list says it was, so the data directory
    may move.
  - _The crypto store's lock:_ the engine holds it through each sync
    (`Account::sync_once_locked`), which reloads what a push process wrote and keeps the two
    from writing the store at once. Only the phones share (`EngineConfig::stores`:
    `StoreSharing::WithPush`); the desktop, where nothing else opens a store, is `Alone` and
    takes no cross-process locks. A held lock's lease is written to the store every 50 ms, so a
    phone syncing pays 20 writes a second per account. Syncing without it while the app is in
    front was tried and dropped: cancelling `Client::sync_once` when the app leaves the front can
    lose a response the SDK already counted as processed, the iOS marker is not an atomic
    handshake, and the engine's own push fetch (`MultipleProcesses`) writes the store beside the
    sync. Lowering this cost needs the lock held only while a response is processed. With
    sliding sync (ADR 0002) the lock covers the room-less long-poll sync, which carries every
    to-device message and key; the room list's sliding sync runs outside it, as the SDK
    designs `RoomListService` (and Element X runs it beside its push process). Decrypting room
    events there can still write a Megolm session's sender data, as an open timeline's
    decryption always could: a push process improving the same session at that moment could
    lose its improvement.
  - _Android:_ the push is an FCM data message (through Expo); expo-notifications runs the push
    task (`engine/pushTask.ts`, defined by the entry `index.ts` before the router, headless when
    the app isn't running). With the engine running it asks the engine; headless it calls
    `fetch_push` (UniFFI, a thread of its own, the app's secret store). In front it does
    nothing: the running engine notifies. Each event shows once per JavaScript context
    (`Seen`), whichever of sync and push comes first.
  - _Android without Google (UnifiedPush):_ when a distributor app is installed (ntfy,
    NextPush, Sunup…), push goes through it instead of Expo and FCM, and needs neither a gateway
    URL nor an EAS project. A local module (`modules/unified-push`, the UnifiedPush connector 3)
    registers with the distributor in use or the user's default one (Android asks when there are
    several); its endpoint becomes the push token, so pushers, `pushers.json`, retries and removal
    work as for Expo's token (`engine/unifiedPush.ts`). The pusher's gateway is the distributor
    server's own Matrix gateway when a GET on `/_matrix/push/v1/notify` at the endpoint's host
    answers `{"unifiedpush":{"gateway":"matrix"}}`, else UnifiedPush's public one
    (`matrix.gateway.unifiedpush.org`), as the UnifiedPush spec describes (`unifiedPushRules.ts`).
    Each push is the homeserver's notify body (`event_id_only`), handed to
    `UNIFIED_PUSH_TASK` (a `HeadlessJsTaskService`, started while the distributor has raised the
    app to the foreground) and read into the push task's data (`pushDataOf`), so it is handled
    exactly as an FCM push (`handlePush`). Registering again answers the same endpoint, so only a
    different one asks for a new pusher. A distributor installed while the app runs is found the
    next time the app comes to front. Pushes aren't Web Push encrypted: they carry only IDs.
  - _iOS:_ a Notification Service Extension (`BetterMatrixPush`, Swift, added with its
    entitlements by `plugins/withPush.js`) links the engine's static library and calls
    `bm_push_fetch` (C, `matrix-ffi/src/push.rs`) with the payload, the data directory and its
    keychain functions; Rust parses the push, opens the store, fetches, and words the
    notification from `push-strings.json` (the app's catalog texts). The engine's data lives in
    the App Group container (launch moves it there once) and the secrets in a keychain access
    group both targets share (the app's default group, so nothing moves). While the app is in
    front (`app-active`, a timestamp it writes every 30 s) the extension leaves pushes alone and
    the app keeps them from showing; in the background the app leaves notifications of accounts
    with a pusher to the extension, since the two processes can't agree on what showed.
  - _Notification wording:_ the app and iOS extension use the sender's name as the title
    for a one-to-one direct chat. Group notifications show the room and sender. Media is worded
    by its kind with the desktop's keys (`notify.kind.*` alone, `notify.kind_by.*` in a group:
    "Sent an image", "Grace sent an image"), never by its file's name; a caption shows as text
    (a spoiler in it hidden, as in text),
    an emote after the sender's name (`messageBody`, and `matrix_ffi::push::message_body` from
    `push-strings.json` in the extension).
  - _Pictures:_ a push handled without the engine copies the sender's (or caller's) picture,
    fetched at 192 px within 4 s, to `notification-pictures/` under the data directory
    (`push::picture`, named by a hash of the media, fetched once; the folder keeps the newest
    256, the rest fetched again when needed), and answers `FetchedPush`
    with its path; with the engine running the app fetches it through `FetchMedia` and waits
    at most 2 s. A notification never waits longer for its picture.
  - _Replies from notifications:_ a message's notification offers Reply (into the
    conversation, or the message's thread when it is in one) and Reply in thread (a thread on
    the message; not offered for a message already in a thread): the categories `message` and
    `message-in-thread`. The running engine sends them as the composer would (`replyCommand`:
    Markdown, no mentions) with `Command::Send`, which now also sends into a thread whose
    timeline isn't open (`Account::send_related` relates it by hand). Without the engine
    (Android's headless action task) `push::act_without_engine` opens the account's store and
    sends (`PushAction::Reply`), or declines a ringing call (`PushAction::Decline`: a one-to-one
    invite is rejected; a MatrixRTC ring only stops ringing, as `DeclineCall` does), within 22 s.
  - _App:_ pushers follow the accounts, the push token and the settings (_Notifications on this
    device_, and per account when there are several) in `engine/push.ts`, deciding in
    `engine/pushRules.ts`; what this device registered is kept in `pushers.json`, and signing
    out removes the account's pusher first. A push token that can't be had (offline at launch)
    is asked for again from 30 s, doubling to 10 minutes, while an account needs it
    (`tokenFetcher`). A step that fails is tried again a minute later (`carryOut`): a failed
    registration, or a failed removal, which stays in `pushers.json` and keeps a new token from
    replacing it until it goes; meanwhile Android drops pushes for accounts push is off for
    (`pushAllowed`). The gateway answers 502 when Expo asks to slow down
    (`MessageRateExceeded`), so the homeserver sends again. Without a gateway URL
    (`EXPO_PUBLIC_PUSH_GATEWAY`) or an EAS project, push is off and nothing else changes, unless
    Android has a UnifiedPush distributor. The
    app icon's badge counts the conversations wanting attention while the app runs.

- **Background sync on Android** notifies without push: a foreground service of type
  `remoteMessaging` (`modules/background-sync`; no daily limit, allowed to start after a boot)
  keeps the app's process and the engine's sync alive under a quiet ongoing notification, whose
  tap opens the app. It runs the JavaScript task `BACKGROUND_SYNC_TASK` for as long as it runs:
  the task boots the engine when nothing did (after a reboot, an update, or Android ending the
  process; `runningStore() ?? boot()`, as a screen connecting later finds), and an active headless
  task keeps React Native's timers running in the background. The service starts the task only
  once `hasActiveReactInstance` (React Native hands out a task ID before, and then never runs it),
  looking every 500 ms for a minute. It holds no wake lock: the sync's long poll wakes the phone
  when the server answers. The choice is `on`, `off` or auto (on while no distributor is
  installed), kept in the secure store, applied when the accounts change and each time the app
  comes to front; a receiver starts the service again after a boot or an update when it ran.
  Settings → Notifications ("Without Google") shows UnifiedPush's state, switches background
  sync, and asks to leave battery optimisation once it runs.
- **Self-update on Android** (glossary: Self-update): release APKs are built and signed by the
  release workflow (ADR 0001) and attached as `better-matrix-android-arm64.apk`. At launch, at
  most every six hours, and from Settings → Info, the app reads the latest (non-pre-)release of
  `extra.updateRepo` (`m43i/better-matrix`; the user can point Info at another repository) and
  offers a newer tag than its own version. Install downloads the APK into the cache, checks it
  against the SHA-256 GitHub reports for the asset, and opens the system's installer through a
  FileProvider (`modules/self-update`, `REQUEST_INSTALL_PACKAGES`); the user allows "Install
  unknown apps" once. Android itself accepts only an APK signed with the installed app's key and
  a versionCode not lower, which `app.config.js` derives from the version
  (`major·10⁶ + minor·10⁴ + patch·100 + rebuild`). A release without an APK is announced with
  a link to its page; a skipped version isn't offered again.
- **Release builds are minified** (R8, `android.enableMinifyInReleaseBuilds`): classes found by
  name from native code are kept by consumer rules: all of libwebrtc's Java half
  (`livekit.org.**`, `jni_zero` included, whose generated `JniZeroJni` the prebuilt jar leaves
  out and nothing here calls) in `call-media`, and matrix-native's bridge in its
  `proguard-rules.pro`.

## Consequences

- One engine for every app: a fix in `matrix-core` reaches desktop and mobile at once, and a new
  `Command` or `Event` reaches TypeScript by regenerating the types.
- JSON costs a serialisation per event; timelines arrive as diffs, so the volume stays small.
  Media never crosses as bytes.
- The Rust build for phones is slow (the SDK and libwebrtc per target) and the debug library is
  large; `ubrn build android --release` for anything shipped.
- iOS is configured but can only be built and checked on a Mac. It needs iOS 17 or later
  (`ios.deploymentTarget`, the push extension and the `call-media` pod), so the iOS 17 capture
  APIs are used without fallbacks.
- Calls on phones, still open: the Kotlin and Swift of `call-media` were written without a
  Gradle or Xcode build here, so the first device build may need fixes. iOS also needs the
  engine's static library to export the `bm_*` symbols to the module's pod (the header is
  `MatrixCallMedia.h`) and `-ObjC` for libwebrtc's categories, and CallKit / Android's
  `ConnectionService` and a foreground service so calls survive the app going to the
  background. The call screen (CallKit, PushKit's hand-off from the extension, and the audio
  session CallKit activates, passed to libwebrtc's `RTCAudioSession` found at run time) was
  written without Xcode: whether call audio starts after answering from the lock screen must be
  checked on a device (`docs/push.md`). `reportNewIncomingVoIPPushPayload` needs Apple's
  Notification Service Extension Filtering entitlement, granted on request: the push plugin's
  `ringFromExtension` adds it, and until then a ring reaching a closed iPhone shows as a
  notification. Android's conversation
  notifications have no long-lived shortcuts yet, so Android 11+ doesn't list them under
  Conversations. Frames are converted
  to RGBA and drawn by the CPU (fine for a handful of tiles; GPU textures would be cheaper).
  Screen sharing from phones isn't offered.
- Push, still open: the extension and its linking were written without Xcode, and the extension
  links the whole engine (calls included), so its memory under iOS's ~24 MB limit must be
  checked on a device (`docs/push.md` lists what to verify). The engine holds the crypto
  store's lock through each long-poll sync, so a push that arrives meanwhile waits for it (the
  SDK's notification client waits up to a minute) and the store's lease is written 20 times a
  second while it syncs; the extension stays out while the app is in front, so the two meet
  only when the app syncs in the background. The extension can't drop a
  push (that needs Apple's notification-filtering entitlement), so a pusher whose removal
  failed may still show a generic notification on iOS until it is removed. iOS may kill a suspended app that holds SQLite locks in the shared container
  (`0xdead10cc`). An extension can't drop a push, so one that turns out to be nothing still
  shows the generic text. Pushes don't update the badge.
- Composer extras, still open: a room mention is made by room ID (`RoomSummary` carries no
  canonical alias, so `#` suggestions link `!id` without `via`); custom emoji in received HTML
  need their media handle written by the app (`mxcMedia`), which ties it to the engine's
  `MediaRef` encoding until the engine hands handles for them; reactions don't offer custom
  emoji; formulas are only sent inline (`$$…$$`), never as blocks.
- Android without Google, still open: UnifiedPush and background sync were checked on one phone
  (Pixel 7a, Android 17: registration with ntfy, the endpoint, the settings' state) but not yet
  end to end with a homeserver's pushes. Background sync costs battery, and a phone maker's own
  battery rules may still stop it. The self-update needs the release's signing key set up
  (ADR 0001); builds signed with another key (EAS, a developer's own) can't update to it.
- Watch: a new boundary type needs the `ffi` derives (the build fails without them); a new event
  needs a case in the reducer (the type check fails without it).
