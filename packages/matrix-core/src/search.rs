//! Local message search, and the matchers behind search results and their highlights.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use matrix_sdk::cross_process_lock::MappedCrossProcessLockState;
use matrix_sdk::deserialized_responses::TimelineEvent;
use serde_json::Value;

use crate::{Account, Error};

mod usage;
pub use usage::SearchUsage;
pub(crate) use usage::Usage;

/// A message found in the account's stored history. Offsets count Unicode scalar values.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(serde::Serialize, serde::Deserialize, ts_rs::TS))]
pub struct MessageHit {
    /// The room containing the message.
    pub room_id: String,
    /// The message to open.
    pub event_id: String,
    /// The root to open first when this is a thread reply.
    pub thread: Option<String>,
    /// Who sent the message (the UI resolves a cached display name when available).
    pub sender: String,
    /// When it was sent, in milliseconds since the epoch.
    pub timestamp_ms: u64,
    /// A plain text excerpt around the match.
    pub body: String,
    /// Characters of `body` matched by the query, in ascending order.
    pub highlights: Vec<usize>,
}

/// Where a message search looks: only the messages of these rooms, and only those these people
/// sent. An empty list leaves that side open: the default searches every joined room.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(serde::Serialize, serde::Deserialize, ts_rs::TS))]
pub struct MessageScope {
    /// Room IDs; any of them.
    pub rooms: Vec<String>,
    /// User IDs of the senders; any of them.
    pub senders: Vec<String>,
}

impl MessageScope {
    /// One room's messages.
    pub fn room(room_id: impl Into<String>) -> Self {
        Self { rooms: vec![room_id.into()], senders: Vec::new() }
    }

    fn holds_room(&self, room_id: &str) -> bool {
        self.rooms.is_empty() || self.rooms.iter().any(|room| room == room_id)
    }

    fn holds_sender(&self, sender: &str) -> bool {
        self.senders.is_empty() || self.senders.iter().any(|person| person == sender)
    }
}

/// A fuzzy match: character positions and a rank (smaller is better).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FuzzyMatch {
    /// Matched Unicode scalar positions, never byte offsets.
    pub positions: Vec<usize>,
    /// Prefer consecutive characters, word starts and earlier matches.
    pub rank: usize,
    /// How well the term that fits worst sits in its word.
    pub fit: Fit,
}

/// How a matched term sits in the text's words, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// A whole word: `bot` in "a bot here".
    Word,
    /// The start of a word: `bot` in "bots".
    Start,
    /// Inside a word: `bot` in "robot".
    Inside,
}

/// Match each query word as a case- and accent-insensitive subsequence, preferring a contiguous
/// match. Whitespace separates independent terms; all must match. The phones run the same
/// vectors.
pub fn fuzzy_match(text: &str, query: &str) -> Option<FuzzyMatch> {
    find_terms(text, query.split_whitespace(), Spread::Scattered, None)
}

/// Match each query word as a case- and accent-insensitive run of characters, as message search
/// does: in a long message nearly any word's letters turn up in order, so scattered letters
/// find noise. Words in double quotes match together as one phrase. Each term takes its best
/// fit (a whole word, then a word's start) before its earliest place.
pub fn word_match(text: &str, query: &str) -> Option<FuzzyMatch> {
    find_terms(text, phrases(query).iter().map(String::as_str), Spread::Contiguous, None)
}

/// [`word_match`], where a hashtag in `query` (quoted or not) matches only a whole hashtag with
/// that tag: `#ops` finds `#ops`, not `#ops-team` nor the room `#ops:x.org`. Any other `#` in
/// `query` (`#42`, `C#`) matches as written.
fn tag_match(text: &str, query: &str) -> Option<FuzzyMatch> {
    let tags = hashtag_starts(text);
    find_terms(text, phrases(query).iter().map(String::as_str), Spread::Contiguous, Some(&tags))
}

/// Whether `query` holds a hashtag, so its matches need [`tag_match`].
fn asks_hashtags(query: &str) -> bool {
    let terms = phrases(query);
    let words = terms.iter().flat_map(|term| term.split_whitespace());
    words.filter_map(|word| word.strip_prefix('#')).any(crate::hashtags::is_tag)
}

/// `text`'s hashtags (as Markdown reads them: an escaped `\#` counts) by the character position
/// of their `#`, each with its tag folded as search compares text ([`fold`]).
fn hashtag_starts(text: &str) -> HashMap<usize, String> {
    let mut found: HashMap<usize, String> = crate::hashtags::in_markdown(text)
        .into_iter()
        .filter_map(|found| {
            text[found.range.clone()].find('#').map(|at| (found.range.start + at, fold_text(&found.tag)))
        })
        .collect();
    text.char_indices().enumerate().filter_map(|(i, (at, _))| found.remove(&at).map(|tag| (i, tag))).collect()
}

/// The double quotes that hold a phrase together in a message search.
pub const QUOTES: [char; 6] = ['"', '\u{201c}', '\u{201d}', '\u{201e}', '«', '»'];

/// `query`'s terms: its words, and the words in double quotes (straight, typographic or «») as one
/// term with single spaces. A quote left open runs to the end, as while typing.
fn phrases(query: &str) -> Vec<String> {
    let mut terms = Vec::new();
    for (i, part) in query.split(QUOTES).enumerate() {
        if i % 2 == 0 {
            terms.extend(part.split_whitespace().map(str::to_owned));
        } else {
            let phrase = part.split_whitespace().collect::<Vec<_>>().join(" ");
            if !phrase.is_empty() {
                terms.push(phrase);
            }
        }
    }
    terms
}

/// How a term's characters may lie in the text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spread {
    /// In order, with anything between.
    Scattered,
    /// Side by side.
    Contiguous,
}

/// `terms` in `text`; with `tags` ([`hashtag_starts`]), a hashtag in a term must land on the
/// start of a whole hashtag with that tag.
fn find_terms<'a>(
    text: &str,
    terms: impl Iterator<Item = &'a str>,
    spread: Spread,
    tags: Option<&HashMap<usize, String>>,
) -> Option<FuzzyMatch> {
    let chars: Vec<char> = text.chars().collect();
    // Keep an original position for every folded character (folding can expand one scalar).
    let mut folded: Vec<(char, usize)> = Vec::with_capacity(chars.len());
    for (i, &c) in chars.iter().enumerate() {
        fold(c, |c| folded.push((c, i)));
    }
    let mut occurrences: HashMap<char, Vec<usize>> = HashMap::new();
    for (i, &(c, _)) in folded.iter().enumerate() {
        occurrences.entry(c).or_default().push(i);
    }
    let mut positions = BTreeSet::new();
    let mut rank = 0;
    let mut fit = Fit::Word;
    let mut asked = false;
    for term in terms {
        let mut needle = Vec::new();
        // Each hashtag in the term: where its `#` sits in the needle, and its folded tag.
        let mut whole = Vec::new();
        let mut word_start = true;
        for (at, c) in term.char_indices() {
            if tags.is_some() && word_start && c == '#' {
                let word = term[at + 1..].split(char::is_whitespace).next().unwrap_or_default();
                if crate::hashtags::is_tag(word) {
                    whole.push((needle.len(), fold_text(word)));
                }
            }
            word_start = c.is_whitespace();
            fold(c, |c| needle.push(c));
        }
        // A term of accents alone asks for nothing.
        let Some(head) = needle.first() else { continue };
        asked = true;
        if needle.iter().any(|c| !occurrences.contains_key(c)) {
            return None;
        }
        let mut best: Option<(Fit, usize, Vec<usize>)> = None;
        for &start in occurrences.get(head)? {
            let found = match spread {
                Spread::Scattered => scattered(&occurrences, &needle, start),
                Spread::Contiguous => contiguous(&folded, &needle, start),
            };
            let Some(found) = found else { continue };
            if let Some(tags) = tags
                && !whole.iter().all(|(at, tag)| tags.get(&folded[found[*at]].1) == Some(tag))
            {
                continue;
            }
            // Measured on the folded text, so a dropped accent is no gap and no word's edge.
            let (first, last) = (found[0], found[found.len() - 1]);
            let gaps = (last - first + 1).saturating_sub(needle.len());
            // A term opening or closing with punctuation (`.html`) brings its own word edge.
            let boundary = !in_word(*head) || first == 0 || !in_word(folded[first - 1].0);
            let ends = !in_word(needle[needle.len() - 1]) || folded.get(last + 1).is_none_or(|&(c, _)| !in_word(c));
            let first = folded[first].1;
            let here = match (boundary, gaps == 0 && ends) {
                (false, _) => Fit::Inside,
                (true, false) => Fit::Start,
                (true, true) => Fit::Word,
            };
            let score = gaps * 100 + usize::from(!boundary) * 10 + first;
            // Names rank by score alone (the phones rank the same); message terms by fit first.
            let better = best.as_ref().is_none_or(|(fit_before, score_before, _)| match spread {
                Spread::Scattered => score < *score_before,
                Spread::Contiguous => (here, score) < (*fit_before, *score_before),
            });
            if better {
                best = Some((here, score, found));
            }
            // Nothing later can beat a consecutive word start (a whole word, for messages).
            let settled = match spread {
                Spread::Scattered => gaps == 0 && boundary,
                Spread::Contiguous => here == Fit::Word,
            };
            if settled {
                break;
            }
        }
        let (here, score, found) = best?;
        rank += score;
        fit = fit.max(here);
        positions.extend(found.into_iter().map(|i| folded[i].1));
    }
    // A message search for nothing searchable (a lone quote, an accent) finds nothing.
    if !asked && spread == Spread::Contiguous {
        return None;
    }
    Some(FuzzyMatch { positions: positions.into_iter().collect(), rank, fit })
}

/// `needle`'s characters in order from folded index `start`, each at its first place after the
/// one before; their folded indices.
fn scattered(occurrences: &HashMap<char, Vec<usize>>, needle: &[char], start: usize) -> Option<Vec<usize>> {
    let mut found = vec![start];
    for c in &needle[1..] {
        let candidates = occurrences.get(c)?;
        let next = candidates.partition_point(|&i| i <= found[found.len() - 1]);
        found.push(*candidates.get(next)?);
    }
    Some(found)
}

/// `needle` side by side from folded index `start`, if it is there; its folded indices.
fn contiguous(folded: &[(char, usize)], needle: &[char], start: usize) -> Option<Vec<usize>> {
    let run = folded.get(start..start + needle.len())?;
    run.iter().map(|&(c, _)| c).eq(needle.iter().copied()).then(|| (start..start + needle.len()).collect())
}

/// `c` as search compares it, to `emit`: lowercase, without accents (`é` is `e`), `ß` as `ss`,
/// and a final sigma as any other. The marks [`is_accent`] names go; other scripts' marks (an
/// Indic vowel sign, a virama) change the letter and stay.
fn fold(c: char, mut emit: impl FnMut(char)) {
    if c.is_ascii() {
        return emit(c.to_ascii_lowercase());
    }
    let mut push = |c: char| {
        for c in c.to_lowercase() {
            match c {
                _ if is_accent(c) => {}
                'ß' => {
                    emit('s');
                    emit('s');
                }
                'ς' => emit('σ'),
                _ => emit(c),
            }
        }
    };
    let mut accented = false;
    unicode_normalization::char::decompose_canonical(c, |part| accented |= is_accent(part));
    if accented {
        unicode_normalization::char::decompose_canonical(c, push);
    } else {
        push(c);
    }
}

/// Whether `c` joins the letters beside it into one word. Scripts written without spaces
/// (Chinese, Japanese, Thai, Lao, Khmer, Myanmar) have no word edges to find: each of their
/// characters counts as one, or every match in them would rank as inside a word.
fn in_word(c: char) -> bool {
    // Marks (a virama, a vowel sign) belong to the letters they join; an emoji's (its
    // presentation selector, a keycap) belong to no word.
    (c.is_alphanumeric() || unicode_normalization::char::is_combining_mark(c))
        && !matches!(
            c as u32,
            0x20e3 | 0xfe00..=0xfe0f | 0xe0100..=0xe01ef
                | 0x0e00..=0x0eff
                | 0x1000..=0x109f
                | 0x1780..=0x17ff
                | 0x3040..=0x30ff
                | 0x31f0..=0x31ff
                | 0x3400..=0x4dbf
                | 0x4e00..=0x9fff
                | 0xf900..=0xfaff
                | 0xff66..=0xff9f
                | 0x20000..=0x3134f
        )
}

/// Marks search reads past: Latin, Greek and Cyrillic accents, Hebrew points, and Arabic vowel
/// and hamza marks (so `احمد` finds "أحمد", as Arabic search usually wants), which most text
/// leaves out.
fn is_accent(c: char) -> bool {
    matches!(c,
        '\u{300}'..='\u{36f}'
        | '\u{591}'..='\u{5bd}'
        | '\u{5bf}'
        | '\u{5c1}'..='\u{5c2}'
        | '\u{5c4}'..='\u{5c5}'
        | '\u{5c7}'
        | '\u{610}'..='\u{61a}'
        | '\u{64b}'..='\u{65f}'
        | '\u{670}'
        | '\u{6d6}'..='\u{6dc}'
        | '\u{6df}'..='\u{6e4}'
        | '\u{6e7}'..='\u{6e8}'
        | '\u{6ea}'..='\u{6ed}')
}

/// The event types search reads: those with a [`message_body`] (whose edits share their type),
/// and redactions, which hide them.
const SEARCHED_TYPES: [&str; 4] = ["m.room.message", "m.sticker", "org.matrix.msc3381.poll.start", "m.room.redaction"];

impl Account {
    /// Search only joined rooms' locally stored, decrypted history within `scope`; never fetch
    /// or paginate. Reads the SDK's encrypted-at-rest cache, including closed rooms and
    /// thread-only events. Each word of `term` must appear as typed ([`word_match`]). Results
    /// are bounded: whole words first, then words' starts, then inside words; within each, by
    /// local interaction frequency, then recency.
    pub async fn search_messages(
        &self,
        term: &str,
        scope: &MessageScope,
        usage: &SearchUsage,
    ) -> Result<Vec<MessageHit>, Error> {
        if term.trim().is_empty() {
            return Ok(Vec::new());
        }
        let mut found = Vec::new();
        for room in self.client().joined_rooms() {
            if room.is_space() || !scope.holds_room(room.room_id().as_str()) {
                continue;
            }
            let events = self.stored_events(room.room_id()).await?;
            let query = term.to_owned();
            let room_id = room.room_id().to_string();
            let senders = scope.clone();
            // Parsing and matching a large history must not occupy a runtime worker.
            let hits = tokio::task::spawn_blocking(move || {
                let mut hits = search_events(&room_id, &events, &query);
                hits.retain(|(_, hit)| senders.holds_sender(&hit.sender));
                hits
            })
            .await
            .map_err(|e| Error::Account(e.to_string()))?;
            found.extend(hits);
            // Where in a message its words are doesn't make it a better hit: recency does.
            found.sort_by(|(a, x), (b, y)| {
                a.cmp(b)
                    .then(usage.message(&y.room_id, &y.sender).cmp(&usage.message(&x.room_id, &x.sender)))
                    .then(y.timestamp_ms.cmp(&x.timestamp_ms))
                    .then(x.room_id.cmp(&y.room_id))
                    .then(x.event_id.cmp(&y.event_id))
            });
            found.truncate(30);
        }
        Ok(found.into_iter().map(|(_, hit)| hit).collect())
    }

    /// A room's stored events of the types search reads.
    async fn stored_events(&self, room_id: &matrix_sdk::ruma::RoomId) -> Result<Vec<TimelineEvent>, Error> {
        let lock = self.client().event_cache_store().lock().await.map_err(|e| Error::Account(e.to_string()))?;
        // Reading persistent events doesn't rely on the in-memory cache's generation.
        let (MappedCrossProcessLockState::Clean(store) | MappedCrossProcessLockState::Dirty(store)) = lock;
        // Only the types search reads (the store indexes them): reactions, state and
        // undecrypted events are most of a room's history.
        let mut events = Vec::new();
        for kind in SEARCHED_TYPES {
            let found =
                store.get_room_events(room_id, Some(kind), None).await.map_err(|e| Error::Account(e.to_string()))?;
            events.extend(found);
        }
        Ok(events)
    }
}

/// Each hit with how well its terms fit their words.
fn search_events(room: &str, events: &[TimelineEvent], term: &str) -> Vec<(Fit, MessageHit)> {
    let tagged = asks_hashtags(term);
    let events: Vec<Value> = events.iter().filter_map(|e| e.raw().deserialize_as_unchecked().ok()).collect();
    let mut redacted = HashSet::new();
    let mut edits: HashMap<&str, BTreeMap<(u64, &str), &Value>> = HashMap::new();
    for e in &events {
        if e["type"] == "m.room.redaction"
            && let Some(id) = e["content"]["redacts"].as_str().or_else(|| e["redacts"].as_str())
        {
            redacted.insert(id);
        }
        let relation = &e["content"]["m.relates_to"];
        if relation["rel_type"] == "m.replace"
            && let (Some(id), Some(edit_id)) = (relation["event_id"].as_str(), e["event_id"].as_str())
        {
            edits.entry(id).or_default().insert((e["origin_server_ts"].as_u64().unwrap_or(0), edit_id), e);
        }
    }
    let mut found = Vec::new();
    for e in &events {
        let Some(id) = e["event_id"].as_str() else { continue };
        let kind = e["type"].as_str().unwrap_or_default();
        if redacted.contains(id)
            || !e["unsigned"]["redacted_because"].is_null()
            || e["content"]["m.relates_to"]["rel_type"] == "m.replace"
        {
            continue;
        }
        let content = edits
            .get(id)
            .and_then(|edits| {
                edits.iter().rev().find_map(|((_, edit_id), edit)| {
                    (!redacted.contains(edit_id)
                        && edit["sender"] == e["sender"]
                        && edit["type"] == e["type"]
                        && message_body(kind, &edit["content"]["m.new_content"]).is_some())
                    .then_some(&edit["content"]["m.new_content"])
                })
            })
            .unwrap_or(&e["content"]);
        let Some(body) = message_body(kind, content) else { continue };
        let Some((body, matched)) = shown_match(kind, content, body, term, tagged) else { continue };
        let (body, highlights) = excerpt(&body, &matched.positions);
        found.push((
            matched.fit,
            MessageHit {
                room_id: room.to_owned(),
                event_id: id.to_owned(),
                thread: (e["content"]["m.relates_to"]["rel_type"] == "m.thread")
                    .then(|| e["content"]["m.relates_to"]["event_id"].as_str().map(str::to_owned))
                    .flatten(),
                sender: e["sender"].as_str().unwrap_or_default().to_owned(),
                timestamp_ms: e["origin_server_ts"].as_u64().unwrap_or(0),
                body,
                highlights,
            },
        ));
    }
    found
}

/// `text` as search compares it ([`fold`]).
fn fold_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        fold(c, |c| out.push(c));
    }
    out
}

/// `body` matched as it shows, and the words it was matched in: Markdown's marks (`**bot**`)
/// are no part of the words, a reply's quoted fallback is not its words, and a hidden spoiler's
/// words neither find it nor show. Failing that, the body as written (without a reply's
/// fallback): a link's address, a mention's ID, Markdown as the phones show it.
fn shown_match(kind: &str, content: &Value, body: &str, term: &str, tagged: bool) -> Option<(String, FuzzyMatch)> {
    let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    // A hashtag searched for matches only where it stands whole, in each text tried.
    let found = |text: String| {
        let matched = match tagged {
            true => tag_match(&text, term),
            false => word_match(&text, term),
        };
        matched.map(|matched| (text, matched))
    };
    let body = match content["m.relates_to"]["m.in_reply_to"].is_object() {
        true => matrix_sdk::ruma::events::room::message::sanitize::remove_plain_reply_fallback(body),
        false => body,
    };
    if let Some(html) = content["formatted_body"].as_str().filter(|_| content["format"] == "org.matrix.custom.html") {
        // The body holds what the words don't show (a link's address, a mention's ID), unless
        // it spells out a hidden spoiler.
        let shown = found(words(&crate::html::plain_text(html)));
        return match crate::html::holds_spoiler(html) {
            true => shown,
            false => shown.or_else(|| found(words(body))),
        };
    }
    // Only a text message's words are Markdown (a file's name is as named), and only marks that
    // can split or join words are worth the parse.
    let text =
        kind == "m.room.message" && matches!(content["msgtype"].as_str(), Some("m.text" | "m.notice" | "m.emote"));
    let shown = (text && body.contains(['*', '_', '`', '~', '[', '\\', '&', '<', '>', '|']))
        .then(|| crate::markdown::to_html(body))
        .flatten()
        .map(|html| words(&crate::html::plain_text(&html)));
    match shown {
        Some(shown) => found(shown).or_else(|| found(words(body))),
        None => found(words(body)),
    }
}

pub(crate) fn message_body<'a>(kind: &str, content: &'a Value) -> Option<&'a str> {
    match kind {
        "m.room.message" | "m.sticker" => content["body"].as_str(),
        "org.matrix.msc3381.poll.start" => content["org.matrix.msc1767.text"]
            .as_str()
            .or_else(|| content["org.matrix.msc3381.poll.start"]["question"]["org.matrix.msc1767.text"].as_str()),
        _ => None,
    }
}

fn excerpt(body: &str, positions: &[usize]) -> (String, Vec<usize>) {
    let chars: Vec<char> = body.chars().collect();
    let start = positions.first().copied().unwrap_or(0).saturating_sub(40);
    let end = (start + 220).min(chars.len());
    let prefix = usize::from(start > 0);
    let mut text = String::new();
    if start > 0 {
        text.push('…');
    }
    text.extend(&chars[start..end]);
    if end < chars.len() {
        text.push('…');
    }
    (text, positions.iter().filter(|&&i| i >= start && i < end).map(|i| i - start + prefix).collect())
}

#[cfg(test)]
mod tests;
