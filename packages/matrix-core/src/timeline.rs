//! Room timelines from matrix-sdk-ui: the ordered list of a room's messages, built from the
//! on-disk event cache and the server, with gaps from time offline filled in place as the user
//! scrolls back. This module turns its items and diffs into model values; the engine owns the
//! subscriptions.

use std::sync::Arc;

use eyeball_im::VectorDiff;
use matrix_sdk::ruma::UserId;
use matrix_sdk::ruma::events::receipt::ReceiptThread;
use matrix_sdk::ruma::events::room::message::MessageType;
use matrix_sdk_ui::timeline::{
    EmbeddedEvent, EventTimelineItem, MsgLikeContent, MsgLikeKind, Profile, TimelineDetails, TimelineItem,
    TimelineItemContent, TimelineItemKind, VirtualTimelineItem,
};

use crate::convert;
use crate::model::{
    CallCard, EntryKind, HiddenEvent, Message, MessageContent, Person, Quote, Reaction, RoomChange, RoomEvent,
    ThreadSummary, TimelineDiff, TimelineEntry,
};

pub(crate) fn entry(item: &Arc<TimelineItem>, me: &UserId) -> TimelineEntry {
    let kind = match item.kind() {
        TimelineItemKind::Event(event) => match message(event, me) {
            Some(message) => EntryKind::Message(Box::new(message)),
            None => match room_event(event) {
                Some(change) => EntryKind::RoomEvent(Box::new(change)),
                None => EntryKind::Hidden(Box::new(hidden(event))),
            },
        },
        TimelineItemKind::Virtual(VirtualTimelineItem::DateDivider(at)) => EntryKind::DateDivider(u64::from(at.0)),
        TimelineItemKind::Virtual(VirtualTimelineItem::ReadMarker) => EntryKind::ReadMarker,
        TimelineItemKind::Virtual(VirtualTimelineItem::TimelineStart) => EntryKind::Start,
    };
    TimelineEntry { id: item.unique_id().0.clone(), kind }
}

fn name(sender: &UserId, profile: &TimelineDetails<Profile>) -> String {
    match profile {
        TimelineDetails::Ready(profile) => profile.display_name.clone().unwrap_or_else(|| sender.to_string()),
        _ => sender.to_string(),
    }
}

/// The plain text of an embedded (replied-to or latest-in-thread) event.
fn embedded_body(event: &EmbeddedEvent) -> Option<String> {
    match &event.content {
        TimelineItemContent::MsgLike(MsgLikeContent { kind: MsgLikeKind::Message(message), .. }) => {
            Some(convert::content(message.msgtype()).plain().into_owned())
        }
        _ => None,
    }
}

/// A poll's results as the app shows them.
fn poll_view(results: &matrix_sdk_ui::timeline::PollResult, me: &UserId) -> crate::model::Poll {
    use matrix_sdk::ruma::events::poll::start::PollKind;
    let voters: std::collections::HashSet<&String> = results.votes.values().flatten().collect();
    crate::model::Poll {
        question: results.question.clone(),
        answers: results
            .answers
            .iter()
            .map(|answer| {
                let votes = results.votes.get(&answer.id);
                crate::model::PollAnswer {
                    id: answer.id.clone(),
                    text: answer.text.clone(),
                    votes: votes.map_or(0, |v| u32::try_from(v.len()).unwrap_or(u32::MAX)),
                    mine: votes.is_some_and(|v| v.iter().any(|voter| voter == me.as_str())),
                }
            })
            .collect(),
        disclosed: results.kind == PollKind::Disclosed,
        max_selections: u32::try_from(results.max_selections).unwrap_or(1).max(1),
        voters: u32::try_from(voters.len()).unwrap_or(u32::MAX),
        ended: results.end_time.is_some(),
    }
}

/// The event's own content as JSON, for what the SDK doesn't parse.
fn raw_content(event: &EventTimelineItem) -> serde_json::Value {
    event
        .original_json()
        .and_then(|raw| raw.get_field::<serde_json::Value>("content").ok().flatten())
        .unwrap_or_default()
}

/// A call's card: MatrixRTC's ring (the stable type, and the unstable one Element Call sends,
/// which ruma reads as the same event), or a one-to-one invite, video when its offer sends video.
fn call_card(event: &EventTimelineItem) -> Option<CallCard> {
    let card = card_of(event.content())?;
    if !card.direct {
        return Some(card);
    }
    Some(CallCard { video: raw_content(event)["offer"]["sdp"].as_str().map(crate::calls::has_video), ..card })
}

/// A call's card from a timeline item's content, as far as the content says.
fn card_of(content: &TimelineItemContent) -> Option<CallCard> {
    match content {
        TimelineItemContent::RtcNotification { call_intent, declined_by, .. } => Some(CallCard {
            video: call_intent.as_ref().map(|intent| intent.as_str() == "video"),
            direct: false,
            declined_by: declined_by.iter().map(ToString::to_string).collect(),
        }),
        TimelineItemContent::CallInvite => Some(CallCard { direct: true, ..CallCard::default() }),
        _ => None,
    }
}

pub(crate) fn message(event: &EventTimelineItem, me: &UserId) -> Option<Message> {
    if let Some(card) = call_card(event) {
        return Some(Message { content: MessageContent::Call(card), ..base_message(event, me) });
    }
    let TimelineItemContent::MsgLike(MsgLikeContent { kind, reactions, in_reply_to, thread_summary, .. }) =
        event.content()
    else {
        return None;
    };
    let (content, edited) = match kind {
        MsgLikeKind::Message(message) => (convert::content(message.msgtype()), message.is_edited()),
        MsgLikeKind::Sticker(sticker) => (convert::sticker(sticker.content()), false),
        MsgLikeKind::Redacted => (MessageContent::Redacted, false),
        MsgLikeKind::UnableToDecrypt(_) => (MessageContent::Undecryptable, false),
        MsgLikeKind::LiveLocation(live) => {
            // The SDK aggregate omits the fix sender. Resolve attributed fixes from the room cache.
            let geo_uri = String::new();
            let window = crate::geo::live::window(live.ts(), live.timeout());
            (
                MessageContent::Location(crate::Location {
                    live_until: Some(if live.is_live() { *window.end() } else { 0 }),
                    map: crate::geo::map(&geo_uri),
                    geo_uri,
                    description: live.description().map(str::to_owned),
                }),
                false,
            )
        }
        MsgLikeKind::Poll(poll) => (MessageContent::Poll(poll_view(&poll.results(), me)), false),
        _ => return None,
    };
    let reactions = grouped_reactions(
        reactions.iter().map(|(key, senders)| {
            (key.as_str(), senders.iter().map(|(user, info)| (user.as_str(), info.timestamp)).collect())
        }),
        me.as_str(),
    );
    let reply_to = in_reply_to.as_ref().map(|reply| {
        let embedded = match &reply.event {
            TimelineDetails::Ready(event) => Some(event),
            _ => None,
        };
        Quote {
            event_id: reply.event_id.to_string(),
            sender_name: embedded.map(|e| name(&e.sender, &e.sender_profile)),
            body: embedded.and_then(|e| embedded_body(e)),
            call: embedded.and_then(|e| card_of(&e.content)),
        }
    });
    let thread = thread_summary.as_ref().map(|summary| {
        let latest = match &summary.latest_event {
            TimelineDetails::Ready(event) => Some(event),
            _ => None,
        };
        ThreadSummary {
            replies: summary.num_replies,
            latest: latest.map(|event| Person {
                id: event.sender.to_string(),
                name: name(&event.sender, &event.sender_profile),
                avatar: match &event.sender_profile {
                    TimelineDetails::Ready(profile) => profile.avatar_url.clone().and_then(convert::avatar),
                    _ => None,
                },
            }),
            latest_at: latest.map(|event| u64::from(event.timestamp.0)),
            // Worked out from the user's receipts once converted ([`diff`]).
            unread: false,
        }
    });
    let editable = event.is_own()
        && matches!(kind, MsgLikeKind::Message(message) if matches!(message.msgtype(), MessageType::Text(_)));
    let typst_source = if matches!(kind, MsgLikeKind::Message(message) if matches!(message.msgtype(), MessageType::Image(_)))
    {
        event.latest_json().and_then(crate::typst::source_from_event)
    } else {
        None
    };
    Some(Message { content, typst_source, edited, editable, reactions, reply_to, thread, ..base_message(event, me) })
}

/// What every message has: who sent it and when. Empty content, no reactions, no reply.
fn base_message(event: &EventTimelineItem, me: &UserId) -> Message {
    let mut read_receipts: Vec<_> = event
        .read_receipts()
        .iter()
        .filter(|(user, receipt)| {
            user.as_str() != me.as_str() && matches!(receipt.thread, ReceiptThread::Unthreaded | ReceiptThread::Main)
        })
        .map(|(user, receipt)| crate::model::ReadReceipt {
            user_id: user.to_string(),
            timestamp_ms: receipt.ts.map(|ts| u64::from(ts.0)),
        })
        .collect();
    read_receipts.sort_by(|a, b| b.timestamp_ms.cmp(&a.timestamp_ms).then_with(|| a.user_id.cmp(&b.user_id)));
    Message {
        event_id: event.event_id().map_or_else(|| format!("local:{:?}", event.identifier()), ToString::to_string),
        sender_id: event.sender().to_string(),
        sender_name: name(event.sender(), event.sender_profile()),
        sender_avatar: match event.sender_profile() {
            TimelineDetails::Ready(profile) => profile.avatar_url.clone().and_then(convert::avatar),
            _ => None,
        },
        content: MessageContent::Redacted,
        typst_source: None,
        edited: false,
        editable: false,
        pending: event.is_local_echo(),
        timestamp_ms: u64::from(event.timestamp().0),
        reactions: Vec::new(),
        read_receipts,
        reply_to: None,
        thread: None,
        highlighted: event.is_highlighted(),
    }
}

/// `reads` are the room's reads sent this run ([`crate::account::Reads`]).
pub(crate) async fn diff(
    diff: VectorDiff<Arc<TimelineItem>>,
    me: &UserId,
    room: &matrix_sdk::Room,
    reads: &crate::account::Reads,
) -> TimelineDiff {
    let entry = |item: &Arc<TimelineItem>| entry(item, me);
    let all = |items: &eyeball_im::Vector<Arc<TimelineItem>>| items.iter().map(entry).collect();
    let mut result = match diff {
        VectorDiff::Append { values } => TimelineDiff::Append(all(&values)),
        VectorDiff::Clear => TimelineDiff::Clear,
        VectorDiff::PushFront { value } => TimelineDiff::PushFront(entry(&value)),
        VectorDiff::PushBack { value } => TimelineDiff::PushBack(entry(&value)),
        VectorDiff::PopFront => TimelineDiff::PopFront,
        VectorDiff::PopBack => TimelineDiff::PopBack,
        VectorDiff::Insert { index, value } => TimelineDiff::Insert { index, entry: entry(&value) },
        VectorDiff::Set { index, value } => TimelineDiff::Set { index, entry: entry(&value) },
        VectorDiff::Remove { index } => TimelineDiff::Remove { index },
        VectorDiff::Truncate { length } => TimelineDiff::Truncate { length },
        VectorDiff::Reset { values } => TimelineDiff::Reset(all(&values)),
    };
    let entries: &mut [TimelineEntry] = match &mut result {
        TimelineDiff::Reset(entries) | TimelineDiff::Append(entries) => entries,
        TimelineDiff::PushFront(entry)
        | TimelineDiff::PushBack(entry)
        | TimelineDiff::Set { entry, .. }
        | TimelineDiff::Insert { entry, .. } => std::slice::from_mut(entry),
        _ => &mut [],
    };
    for entry in entries {
        if let EntryKind::Message(message) = &mut entry.kind {
            resolve_live_location(room, message).await;
            resolve_thread_unread(room, reads, message).await;
        }
    }
    result
}

/// Marks a thread root's summary unread when its latest reply is someone else's and newer than
/// the user's reads of the thread ([`thread_unread`]).
async fn resolve_thread_unread(room: &matrix_sdk::Room, reads: &crate::account::Reads, message: &mut Message) {
    if let Some(thread) = &mut message.thread
        && let (Some(latest), Some(at)) = (&thread.latest, thread.latest_at)
    {
        thread.unread = thread_unread(room, reads, &message.event_id, &latest.id, at).await;
    }
}

/// Whether the thread under `root`, whose latest reply `sender` sent at `latest_at`, has a
/// reply the user hasn't read. A thread is read up to the newest of the user's receipts that
/// cover it, public or private: the thread's own, or a room-wide (unthreaded) one. The main
/// timeline's receipt doesn't cover it, so reading the room alone leaves it unread, as does
/// having neither. The thread's read sent this run (in `reads`) counts before sync brings it
/// back.
pub(crate) async fn thread_unread(
    room: &matrix_sdk::Room,
    reads: &crate::account::Reads,
    root: &str,
    sender: &str,
    latest_at: u64,
) -> bool {
    use matrix_sdk::ruma::events::receipt::ReceiptType;
    let me = room.own_user_id();
    if sender == me.as_str() {
        return false;
    }
    let Ok(root) = matrix_sdk::ruma::EventId::parse(root) else { return false };
    let mut read = reads
        .iter()
        .filter(|(along, _)| along.as_ref() == Some(&root))
        .map(|(_, read)| read.clone())
        .collect::<Vec<_>>();
    for thread in [ReceiptThread::Thread(root), ReceiptThread::Unthreaded] {
        for kind in [ReceiptType::Read, ReceiptType::ReadPrivate] {
            if let Ok(Some((event_id, _))) = room.load_user_receipt(kind, &thread, me).await {
                read.push(event_id);
            }
        }
    }
    read_at(room, &read).await.is_none_or(|read| latest_at > read)
}

/// How far the user read, given the events their reads acknowledge: the newest of them, by when
/// it was sent, in milliseconds since the Unix epoch. What a read covers is where its event
/// stands, not when the receipt went (which can be long after); an event this device doesn't
/// hold, in memory or stored, is older than any it does.
async fn read_at(room: &matrix_sdk::Room, read: &[matrix_sdk::ruma::OwnedEventId]) -> Option<u64> {
    let cache = room.event_cache().await.ok();
    let mut newest = None;
    for event_id in read {
        let sent = match &cache {
            // As the server stamped it: the SDK caps the time it keeps for an event known only
            // from its thread root's summary at the root's.
            Some((cache, _)) => cache.find_event(event_id).await.ok().flatten().and_then(|event| {
                event.raw().get_field::<matrix_sdk::ruma::MilliSecondsSinceUnixEpoch>("origin_server_ts").ok().flatten()
            }),
            None => None,
        };
        newest = newest.max(Some(sent.map_or(0, |at| u64::from(at.0))));
    }
    newest
}

/// Resolve only live beacons, preserving ordinary messages and static places.
pub(crate) async fn resolve_live_location(room: &matrix_sdk::Room, message: &mut Message) {
    if let MessageContent::Location(place) = &mut message.content
        && place.live_until.is_some()
        && let Some(uri) = crate::geo::live::latest_fix(room, &message.event_id, &message.sender_id).await
    {
        place.map = crate::geo::map(&uri);
        place.geo_uri = uri;
    }
}

/// How many messages are among the entries.
pub(crate) fn message_count(items: &eyeball_im::Vector<Arc<TimelineItem>>) -> usize {
    items
        .iter()
        .filter(|item| matches!(item.as_event().map(EventTimelineItem::content), Some(TimelineItemContent::MsgLike(_))))
        .count()
}

/// The event's sender as a [`Person`].
fn sender(event: &EventTimelineItem) -> Person {
    let avatar = match event.sender_profile() {
        TimelineDetails::Ready(profile) => profile.avatar_url.clone().and_then(convert::avatar),
        _ => None,
    };
    Person { id: event.sender().to_string(), name: name(event.sender(), event.sender_profile()), avatar }
}

/// An event drawn only with "Show hidden events": its type, from its JSON when it has some
/// (a local echo doesn't), else from what the timeline made of it.
fn hidden(event: &EventTimelineItem) -> HiddenEvent {
    let from_json = event.original_json().and_then(|raw| raw.get_field::<String>("type").ok().flatten());
    let event_type = from_json.unwrap_or_else(|| match event.content() {
        TimelineItemContent::MembershipChange(_) | TimelineItemContent::ProfileChange(_) => "m.room.member".to_owned(),
        TimelineItemContent::OtherState(state) => state.content().event_type().to_string(),
        TimelineItemContent::FailedToParseMessageLike { event_type, .. } => event_type.to_string(),
        TimelineItemContent::FailedToParseState { event_type, .. } => event_type.to_string(),
        TimelineItemContent::CallInvite => "m.call.invite".to_owned(),
        TimelineItemContent::RtcNotification { .. } => "m.rtc.notification".to_owned(),
        TimelineItemContent::MsgLike(_) => "m.room.message".to_owned(),
    });
    HiddenEvent {
        event_id: event.event_id().map(ToString::to_string),
        sender: sender(event),
        event_type,
        timestamp_ms: u64::from(event.timestamp().0),
    }
}

/// A room event: a membership, profile or room-setting change. `None` for anything else, and
/// for changes not worth a line (a membership event that changed nothing).
fn room_event(event: &EventTimelineItem) -> Option<RoomEvent> {
    use matrix_sdk::ruma::events::StateEventContentChange as Change;
    use matrix_sdk_ui::timeline::{AnyOtherStateEventContentChange as Other, MembershipChange};

    let timestamp_ms = u64::from(event.timestamp().0);
    let change = match event.content() {
        TimelineItemContent::MembershipChange(membership) => {
            let member = Person {
                id: membership.user_id().to_string(),
                name: membership.display_name().unwrap_or_else(|| membership.user_id().to_string()),
                avatar: membership.avatar_url().and_then(convert::avatar),
            };
            match membership.change()? {
                MembershipChange::Joined | MembershipChange::InvitationAccepted | MembershipChange::KnockAccepted => {
                    // The member joined; they are who the line is about.
                    return Some(RoomEvent { sender: member, change: RoomChange::Joined, timestamp_ms });
                }
                MembershipChange::Left => {
                    return Some(RoomEvent { sender: member, change: RoomChange::Left, timestamp_ms });
                }
                MembershipChange::Invited => RoomChange::Invited(member),
                MembershipChange::InvitationRevoked => RoomChange::InviteRevoked(member),
                MembershipChange::InvitationRejected => RoomChange::InviteDeclined,
                MembershipChange::Kicked => RoomChange::Removed(member),
                MembershipChange::Banned | MembershipChange::KickedAndBanned => RoomChange::Banned(member),
                MembershipChange::Unbanned => RoomChange::Unbanned(member),
                MembershipChange::Knocked => RoomChange::Knocked,
                _ => return None,
            }
        }
        TimelineItemContent::ProfileChange(profile) => {
            match (profile.displayname_change(), profile.avatar_url_change()) {
                (Some(name), _) => RoomChange::DisplayName(name.new.clone()),
                (None, Some(_)) => RoomChange::ProfilePicture,
                (None, None) => return None,
            }
        }
        TimelineItemContent::OtherState(state) => match state.content() {
            Other::RoomCreate(_) => RoomChange::Created,
            Other::RoomName(Change::Original { content, .. }) => RoomChange::RoomName(content.name.clone()),
            Other::RoomTopic(Change::Original { content, .. }) => RoomChange::RoomTopic(content.topic.clone()),
            Other::RoomAvatar(_) => RoomChange::RoomPicture,
            Other::RoomEncryption(_) => RoomChange::Encrypted,
            Other::RoomHistoryVisibility(Change::Original { content, .. }) => {
                RoomChange::HistoryVisibility(convert::history_visibility(content.history_visibility.clone()))
            }
            Other::RoomJoinRules(_) => RoomChange::JoinRules,
            Other::RoomPowerLevels(_) => RoomChange::Permissions,
            Other::RoomPinnedEvents(_) => RoomChange::PinnedMessages,
            Other::RoomTombstone(_) => RoomChange::Upgraded,
            Other::RoomCanonicalAlias(_) => RoomChange::Addresses,
            Other::RoomGuestAccess(_) => RoomChange::GuestAccess,
            Other::RoomServerAcl(_) => RoomChange::ServerAccess,
            Other::SpaceChild(_) => RoomChange::SpaceRooms,
            Other::SpaceParent(_) => RoomChange::Spaces,
            Other::RoomThirdPartyInvite(Change::Original { content, .. }) => {
                RoomChange::InvitedByContact(content.display_name.clone())
            }
            Other::PolicyRuleRoom(_) | Other::PolicyRuleServer(_) | Other::PolicyRuleUser(_) => {
                RoomChange::ModerationRules
            }
            Other::_Custom { event_type } if crate::widgets::TYPES.contains(&event_type.as_str()) => {
                let json: serde_json::Value = event.latest_json()?.deserialize_as_unchecked().ok()?;
                crate::widgets::change(&json["content"])
            }
            _ => return None,
        },
        TimelineItemContent::MsgLike(MsgLikeContent { kind: MsgLikeKind::LiveLocation(_), .. }) => {
            RoomChange::LiveLocation
        }
        _ => return None,
    };
    Some(RoomEvent { sender: sender(event), change, timestamp_ms })
}

/// An emoji reaction's key as people see it: without the variation selectors (U+FE0E, U+FE0F)
/// that some clients add to an emoji and others leave out, so `👍` and `👍️` are one reaction.
fn reaction_group(key: &str) -> String {
    key.chars().filter(|c| !matches!(c, '\u{FE0E}' | '\u{FE0F}')).collect()
}

/// A message's reactions, one per emoji as people see it ([`reaction_group`]): those differing
/// only by a variation selector are counted together, each person once. The key kept is the
/// user's own, so pressing the reaction takes theirs back, else the one most people used. Who
/// reacted is listed earliest first (the SDK keeps arrival order, which back-pagination and
/// local echoes shuffle).
fn grouped_reactions<'a, T: Ord + Copy>(
    keys: impl Iterator<Item = (&'a str, Vec<(&'a str, T)>)>,
    me: &str,
) -> Vec<Reaction> {
    struct Group<'a, T> {
        key: &'a str,
        used: usize,
        mine: bool,
        senders: Vec<(&'a str, T)>,
    }
    let mut groups: Vec<(String, Group<'a, T>)> = Vec::new();
    for (key, senders) in keys {
        let mine = senders.iter().any(|(user, _)| *user == me);
        let used = senders.len();
        let id = reaction_group(key);
        match groups.iter_mut().find(|(known, _)| *known == id) {
            Some((_, group)) => {
                if (mine && !group.mine) || (!group.mine && used > group.used) {
                    group.key = key;
                    group.used = used;
                }
                group.mine |= mine;
                group.senders.extend(senders);
            }
            None => groups.push((id, Group { key, used, mine, senders })),
        }
    }
    groups
        .into_iter()
        .map(|(_, mut group)| {
            group.senders.sort_by_key(|(user, at)| (*at, *user));
            let mut seen = std::collections::HashSet::new();
            group.senders.retain(|(user, _)| seen.insert(*user));
            Reaction {
                key: group.key.to_owned(),
                count: u32::try_from(group.senders.len()).unwrap_or(u32::MAX),
                mine: group.mine,
                senders: group.senders.into_iter().map(|(user, _)| user.to_owned()).collect(),
            }
        })
        .collect()
}

#[cfg(test)]
mod reaction_tests {
    use super::*;

    const THUMBS: &str = "\u{1F44D}";
    const THUMBS_SELECTED: &str = "\u{1F44D}\u{FE0F}";

    fn reactions(keys: Vec<(&'static str, Vec<(&'static str, u64)>)>, me: &str) -> Vec<Reaction> {
        grouped_reactions(keys.into_iter(), me)
    }

    #[test]
    fn an_emoji_with_and_without_its_variation_selector_should_be_one_reaction() {
        let shown = reactions(
            vec![(THUMBS_SELECTED, vec![("@a:x", 1), ("@b:x", 2), ("@c:x", 3)]), (THUMBS, vec![("@d:x", 4)])],
            "@z:x",
        );
        assert_eq!(shown.len(), 1);
        assert_eq!((shown[0].count, shown[0].senders.len()), (4, 4));
    }

    #[test]
    fn a_merged_reaction_should_keep_the_users_own_key() {
        let shown =
            reactions(vec![(THUMBS_SELECTED, vec![("@a:x", 1), ("@b:x", 2)]), (THUMBS, vec![("@me:x", 3)])], "@me:x");
        assert_eq!((shown[0].key.as_str(), shown[0].mine), (THUMBS, true));
    }

    #[test]
    fn a_merged_reaction_should_keep_the_key_most_people_used() {
        let shown =
            reactions(vec![(THUMBS, vec![("@a:x", 1)]), (THUMBS_SELECTED, vec![("@b:x", 2), ("@c:x", 3)])], "@me:x");
        assert_eq!(shown[0].key, THUMBS_SELECTED);
    }

    #[test]
    fn someone_who_used_both_forms_should_count_once() {
        let shown = reactions(vec![(THUMBS, vec![("@a:x", 1)]), (THUMBS_SELECTED, vec![("@a:x", 2)])], "@me:x");
        assert_eq!(shown[0].count, 1);
    }

    #[test]
    fn different_emoji_should_stay_apart_and_list_people_earliest_first() {
        let shown =
            reactions(vec![("\u{2764}\u{FE0F}", vec![("@b:x", 5), ("@a:x", 1)]), (THUMBS, vec![("@c:x", 2)])], "@me:x");
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[0].senders, vec!["@a:x".to_owned(), "@b:x".to_owned()]);
    }
}
