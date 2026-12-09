use super::*;
use matrix_sdk::ruma::{OwnedRoomId, RoomId};
use serde_json::json;

fn event(value: Value) -> TimelineEvent {
    TimelineEvent::from_plaintext(serde_json::from_value(value).unwrap())
}

fn message(id: &str, text: &str) -> Value {
    json!({"type":"m.room.message", "event_id":id, "sender":"@ada:example.org", "origin_server_ts":100,
        "content":{"msgtype":"m.text", "body":text}})
}

#[test]
fn fuzzy_matches_should_follow_the_shared_unicode_vectors() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("matches.json")).unwrap();
    for case in cases {
        let matched = fuzzy_match(case["text"].as_str().unwrap(), case["query"].as_str().unwrap());
        if let Some(rank) = case["rank"].as_u64() {
            assert_eq!(matched.as_ref().unwrap().rank, rank as usize, "{case}");
        }
        let actual = matched.map(|m| m.positions);
        let expected: Option<Vec<usize>> = serde_json::from_value(case["positions"].clone()).unwrap();
        assert_eq!(actual, expected, "{case}");
    }
}

fn found(events: &[Value], term: &str) -> Vec<String> {
    let events: Vec<_> = events.iter().cloned().map(event).collect();
    let mut hits = search_events("!room:example.org", &events, term);
    hits.sort_by_key(|(fit, _)| *fit);
    hits.into_iter().map(|(_, hit)| hit.event_id).collect()
}

#[test]
fn a_word_match_should_prefer_a_whole_word_to_an_earlier_words_start() {
    let matched = word_match("Bots, eine Art Bot", "bot").unwrap();
    assert_eq!((matched.positions, matched.fit), (vec![15, 16, 17], Fit::Word));
}

#[test]
fn message_search_should_not_find_a_words_letters_scattered_through_a_message() {
    let messages = [message("$about", "kiwi-about.html"), message("$bot", "eine Art Bot, der hilft")];
    assert_eq!(found(&messages, "bot"), ["$bot"]);
}

#[test]
fn message_search_should_put_whole_words_before_starts_and_starts_before_inside_words() {
    let messages = [message("$inside", "ein Angebot"), message("$start", "die Bots"), message("$word", "ein Bot")];
    assert_eq!(found(&messages, "bot"), ["$word", "$start", "$inside"]);
}

#[test]
fn message_search_should_ignore_accents_both_ways() {
    let messages = [message("$accented", "ein Café über dem Fluss"), message("$plain", "cafe uber alles")];
    assert_eq!(found(&messages, "cafe").len(), 2);
    assert_eq!(found(&messages, "Über").len(), 2);
}

#[test]
fn message_search_should_match_quoted_words_only_together() {
    let messages = [message("$apart", "the bot has art"), message("$phrase", "eine Art Bot")];
    assert_eq!(found(&messages, "art bot").len(), 2);
    assert_eq!(found(&messages, "\"art bot\""), ["$phrase"]);
    assert_eq!(found(&messages, "\u{201e}art bot\u{201c}"), ["$phrase"]);
}

#[test]
fn an_accent_written_apart_should_fit_a_word_as_one_written_together() {
    let apart = word_match("re\u{301}sume\u{301} attached", "resume").unwrap();
    let together = word_match("résumé attached", "resume").unwrap();
    assert_eq!((apart.fit, together.fit), (Fit::Word, Fit::Word));
    assert_eq!(apart.positions, [0, 1, 3, 4, 5, 6]);
}

#[test]
fn a_formatted_message_should_be_found_by_the_words_it_shows() {
    let mut bold = message("$bold", "the **bot** works");
    bold["content"]["format"] = json!("org.matrix.custom.html");
    bold["content"]["formatted_body"] = json!("the <strong>bot</strong> works");
    assert_eq!(found(&[bold], "\"the bot\""), ["$bold"]);
}

#[test]
fn a_match_in_a_script_without_spaces_should_count_as_a_whole_word() {
    assert_eq!(word_match("このボットです", "ボット").unwrap().fit, Fit::Word);
}

#[test]
fn a_term_opening_with_punctuation_should_bring_its_own_word_edge() {
    assert_eq!(word_match("about.html", ".html").unwrap().fit, Fit::Word);
}

#[test]
fn a_letter_after_a_virama_should_be_inside_its_word() {
    assert_eq!(word_match("हिन्दी", "दी").unwrap().fit, Fit::Inside);
}

#[test]
fn guillemets_should_quote_a_phrase() {
    assert_eq!(phrases("«art bot» now"), ["art bot", "now"]);
}

#[test]
fn a_sharp_s_should_be_found_as_double_s() {
    assert_eq!(word_match("die Straße", "strasse").unwrap().fit, Fit::Word);
}

#[test]
fn markdown_sent_without_html_should_be_found_by_the_words_it_shows() {
    assert_eq!(found(&[message("$plain", "a B**o**t here")], "bot"), ["$plain"]);
}

#[test]
fn words_in_separate_blocks_should_stay_separate_words() {
    let mut blocks = message("$blocks", "hello\n\nbot");
    blocks["content"]["format"] = json!("org.matrix.custom.html");
    blocks["content"]["formatted_body"] = json!("hello<div>bot</div>");
    assert_eq!(found(&[blocks], "\"hello bot\""), ["$blocks"]);
}

#[test]
fn quoted_lines_sent_as_markdown_should_read_as_one_quote() {
    assert_eq!(found(&[message("$quote", "> release\n> notes")], "\"release notes\""), ["$quote"]);
}

#[test]
fn a_files_name_should_be_found_as_named() {
    let mut file = message("$file", "[draft](archive).txt");
    file["content"]["msgtype"] = json!("m.file");
    assert_eq!(found(&[file], "archive"), ["$file"]);
}

#[test]
fn a_markdown_links_address_should_still_find_the_message() {
    assert_eq!(found(&[message("$link", "[notes](https://example.org)")], "example.org"), ["$link"]);
}

#[test]
fn a_replys_quoted_fallback_should_not_find_the_reply() {
    let mut reply = message("$reply", "> <@ada:example.org> budget\n\nThanks");
    reply["content"]["m.relates_to"] = json!({"m.in_reply_to": {"event_id": "$original"}});
    assert!(found(&[reply.clone()], "budget").is_empty());
    assert_eq!(found(&[reply], "thanks"), ["$reply"]);
}

#[test]
fn a_formatted_links_address_should_still_find_the_message() {
    let mut link = message("$link", "see [docs](https://example.org/path)");
    link["content"]["format"] = json!("org.matrix.custom.html");
    link["content"]["formatted_body"] = json!("see <a href=\"https://example.org/path\">docs</a>");
    assert_eq!(found(&[link], "example.org"), ["$link"]);
}

#[test]
fn a_word_right_after_an_emoji_should_be_a_whole_word() {
    assert_eq!(word_match("\u{26a0}\u{fe0f}Warning: disk", "warning").unwrap().fit, Fit::Word);
}

#[test]
fn a_markdown_tables_cells_should_read_as_words() {
    assert_eq!(found(&[message("$table", "| Build | passed |\n| - | - |")], "\"build passed\""), ["$table"]);
}

#[test]
fn a_lone_quote_should_find_no_message() {
    assert!(found(&[message("$any", "anything at all")], "\"").is_empty());
}

#[test]
fn an_open_quote_should_match_its_words_together_while_typing() {
    assert_eq!(phrases("deploy \"art  bo"), ["deploy", "art bo"]);
}

#[test]
fn an_edit_should_replace_the_original_searchable_text() {
    let mut edit = message("$edit", "* replacement text");
    edit["content"]["m.relates_to"] = json!({"rel_type":"m.replace", "event_id":"$original"});
    edit["content"]["m.new_content"] = json!({"msgtype":"m.text", "body":"replacement text"});
    let events = [event(message("$original", "secret old text")), event(edit)];
    assert!(search_events("!room:example.org", &events, "secret").is_empty());
    assert_eq!(search_events("!room:example.org", &events, "replacement")[0].1.event_id, "$original");
}

#[test]
fn a_hidden_spoilers_words_should_neither_find_nor_show_in_a_hit() {
    let mut spoiler = message("$spoiler", "it was the butler");
    spoiler["content"]["format"] = json!("org.matrix.custom.html");
    spoiler["content"]["formatted_body"] = json!("it was <span data-mx-spoiler>the butler</span>");
    let events = [event(spoiler)];
    assert!(search_events("!room:example.org", &events, "butler").is_empty());
    assert_eq!(search_events("!room:example.org", &events, "was")[0].1.body, "it was [Spoiler]");
}

#[test]
fn a_redacted_message_should_not_be_searchable() {
    let redaction = json!({"type":"m.room.redaction", "event_id":"$redaction", "content":{"redacts":"$original"}});
    let events = [event(message("$original", "secret")), event(redaction)];
    assert!(search_events("!room:example.org", &events, "secret").is_empty());
}

#[test]
fn another_senders_edit_should_not_replace_a_message() {
    let mut edit = message("$edit", "* forged");
    edit["sender"] = json!("@eve:example.org");
    edit["content"]["m.relates_to"] = json!({"rel_type":"m.replace", "event_id":"$original"});
    edit["content"]["m.new_content"] = json!({"body":"forged"});
    assert_eq!(
        search_events("!room:example.org", &[event(message("$original", "original")), event(edit)], "original").len(),
        1
    );
}

#[test]
fn a_thread_reply_should_keep_its_root() {
    let mut reply = message("$reply", "found in thread");
    reply["content"]["m.relates_to"] = json!({"rel_type":"m.thread", "event_id":"$root"});
    assert_eq!(search_events("!room:example.org", &[event(reply)], "thread")[0].1.thread.as_deref(), Some("$root"));
}

#[test]
fn excerpts_should_keep_unicode_highlights_near_a_late_match() {
    let body = format!("{}café 🦀", "hello ".repeat(60));
    let hits = search_events("!room:example.org", &[event(message("$late", &body))], "café");
    let hit = &hits[0].1;
    let matched: String =
        hit.body.chars().enumerate().filter(|(i, _)| hit.highlights.contains(i)).map(|(_, c)| c).collect();
    assert_eq!(matched, "café");
}

#[tokio::test]
async fn search_should_read_closed_rooms_from_the_store_without_a_request() {
    let server = crate::test_server::Server::new(crate::test_server::thread_response);
    let account = Account::for_test(&server.url()).await;
    account
        .client()
        .sync_once(matrix_sdk::config::SyncSettings::default().timeout(std::time::Duration::ZERO))
        .await
        .unwrap();
    let room: OwnedRoomId = RoomId::parse("!room:example.org").unwrap();

    {
        let lock = account.client().event_cache_store().lock().await.unwrap();
        lock.as_clean().unwrap().save_event(&room, event(message("$stored", "hello device"))).await.unwrap();
    }
    drop(server);
    let hits = account.search_messages("device", &MessageScope::default(), &SearchUsage::default()).await.unwrap();
    assert_eq!(hits.iter().map(|h| h.event_id.as_str()).collect::<Vec<_>>(), ["$stored"]);
}

#[tokio::test]
async fn a_stored_redaction_should_hide_a_stored_message_from_search() {
    let server = crate::test_server::Server::new(crate::test_server::thread_response);
    let account = Account::for_test(&server.url()).await;
    account
        .client()
        .sync_once(matrix_sdk::config::SyncSettings::default().timeout(std::time::Duration::ZERO))
        .await
        .unwrap();
    let room = RoomId::parse("!room:example.org").unwrap();
    {
        let lock = account.client().event_cache_store().lock().await.unwrap();
        let store = lock.as_clean().unwrap();
        store.save_event(&room, event(message("$secret", "hello device"))).await.unwrap();
        let redaction = json!({"type":"m.room.redaction", "event_id":"$redaction", "sender":"@ada:example.org",
            "origin_server_ts":101, "content":{"redacts":"$secret"}});
        store.save_event(&room, event(redaction)).await.unwrap();
    }
    assert!(
        account.search_messages("device", &MessageScope::default(), &SearchUsage::default()).await.unwrap().is_empty()
    );
}

#[test]
fn a_polls_question_should_be_searchable() {
    let mut poll = message("$poll", "unused");
    poll["type"] = json!("org.matrix.msc3381.poll.start");
    poll["content"] = json!({"org.matrix.msc3381.poll.start":{"question":{"org.matrix.msc1767.text":"Lunch?"}}});
    assert_eq!(search_events("!room:example.org", &[event(poll)], "lunch").len(), 1);
}

#[test]
fn undecrypted_events_should_not_be_searchable() {
    let mut encrypted = message("$encrypted", "secret");
    encrypted["type"] = json!("m.room.encrypted");
    assert!(search_events("!room:example.org", &[event(encrypted)], "secret").is_empty());
}

#[tokio::test]
async fn local_search_should_bound_results_and_put_newer_equal_matches_first() {
    let server = crate::test_server::Server::new(crate::test_server::thread_response);
    let account = Account::for_test(&server.url()).await;
    account
        .client()
        .sync_once(matrix_sdk::config::SyncSettings::default().timeout(std::time::Duration::ZERO))
        .await
        .unwrap();
    let room = RoomId::parse("!room:example.org").unwrap();
    {
        let lock = account.client().event_cache_store().lock().await.unwrap();
        let store = lock.as_clean().unwrap();
        for i in 0..40 {
            let mut value = message(&format!("$stored-{i}"), "hello device");
            value["origin_server_ts"] = json!(i);
            store.save_event(&room, event(value)).await.unwrap();
        }
    }
    let hits = account.search_messages("device", &MessageScope::default(), &SearchUsage::default()).await.unwrap();
    assert_eq!((hits.len(), hits[0].event_id.as_str()), (30, "$stored-39"));
}

#[tokio::test]
async fn frequent_senders_should_be_ranked_before_newer_equal_message_matches() {
    let server = crate::test_server::Server::new(crate::test_server::thread_response);
    let account = Account::for_test(&server.url()).await;
    account
        .client()
        .sync_once(matrix_sdk::config::SyncSettings::default().timeout(std::time::Duration::ZERO))
        .await
        .unwrap();
    let room = RoomId::parse("!room:example.org").unwrap();
    {
        let lock = account.client().event_cache_store().lock().await.unwrap();
        let store = lock.as_clean().unwrap();
        let mut frequent = message("$frequent", "hello device");
        frequent["sender"] = json!("@grace:example.org");
        frequent["origin_server_ts"] = json!(1);
        store.save_event(&room, event(frequent)).await.unwrap();
        store.save_event(&room, event(message("$new", "hello device"))).await.unwrap();
    }
    let usage = SearchUsage { people: BTreeMap::from([("@grace:example.org".into(), 10)]), ..SearchUsage::default() };
    assert_eq!(
        account.search_messages("device", &MessageScope::default(), &usage).await.unwrap()[0].event_id,
        "$frequent"
    );
}

#[tokio::test]
async fn a_hit_starting_a_word_should_rank_before_a_frequent_senders_hit_inside_a_word() {
    let server = crate::test_server::Server::new(crate::test_server::thread_response);
    let account = Account::for_test(&server.url()).await;
    account
        .client()
        .sync_once(matrix_sdk::config::SyncSettings::default().timeout(std::time::Duration::ZERO))
        .await
        .unwrap();
    let room = RoomId::parse("!room:example.org").unwrap();
    {
        let lock = account.client().event_cache_store().lock().await.unwrap();
        let store = lock.as_clean().unwrap();
        let mut inside = message("$inside", "ein gutes Angebot");
        inside["sender"] = json!("@grace:example.org");
        store.save_event(&room, event(inside)).await.unwrap();
        store.save_event(&room, event(message("$word", "eine Art Bot"))).await.unwrap();
    }
    let usage = SearchUsage { people: BTreeMap::from([("@grace:example.org".into(), 10)]), ..SearchUsage::default() };
    let hits = account.search_messages("bot", &MessageScope::default(), &usage).await.unwrap();
    assert_eq!(hits.iter().map(|hit| hit.event_id.as_str()).collect::<Vec<_>>(), ["$word", "$inside"]);
}

#[tokio::test]
async fn a_scoped_search_should_find_only_the_chosen_rooms_and_senders() {
    let server = crate::test_server::Server::new(crate::test_server::thread_response);
    let account = Account::for_test(&server.url()).await;
    account
        .client()
        .sync_once(matrix_sdk::config::SyncSettings::default().timeout(std::time::Duration::ZERO))
        .await
        .unwrap();
    let room = RoomId::parse("!room:example.org").unwrap();
    {
        let lock = account.client().event_cache_store().lock().await.unwrap();
        let store = lock.as_clean().unwrap();
        let mut grace = message("$grace", "hello device");
        grace["sender"] = json!("@grace:example.org");
        store.save_event(&room, event(grace)).await.unwrap();
        store.save_event(&room, event(message("$ada", "hello device"))).await.unwrap();
    }
    let ids = |hits: Vec<MessageHit>| hits.into_iter().map(|hit| hit.event_id).collect::<Vec<_>>();
    let from_grace = MessageScope { rooms: Vec::new(), senders: vec!["@grace:example.org".into()] };
    let found = account.search_messages("device", &from_grace, &SearchUsage::default()).await.unwrap();
    assert_eq!(ids(found), ["$grace"]);
    let elsewhere = MessageScope::room("!elsewhere:example.org");
    assert!(account.search_messages("device", &elsewhere, &SearchUsage::default()).await.unwrap().is_empty());
    let here = MessageScope::room("!room:example.org");
    assert_eq!(account.search_messages("device", &here, &SearchUsage::default()).await.unwrap().len(), 2);
}

#[test]
fn an_unvocalized_arabic_word_should_find_its_vocalized_form() {
    let found = word_match("السَّلَامُ عَلَيْكُمْ", "السلام").expect("found");
    assert_eq!(found.fit, Fit::Word);
}

#[test]
fn an_unpointed_hebrew_word_should_find_its_pointed_form() {
    assert!(word_match("סְלִיחָה", "סליחה").is_some());
}

#[test]
fn a_hashtag_searched_should_find_only_messages_with_that_whole_hashtag() {
    let messages = [
        message("$ops", "deploy at noon #ops"),
        message("$team", "see #ops-team for that"),
        message("$room", "ask in #ops:example.org"),
    ];
    assert_eq!(found(&messages, "#ops"), ["$ops"]);
}

fn formatted(id: &str, body: &str, html: &str) -> Value {
    json!({"type":"m.room.message", "event_id":id, "sender":"@ada:example.org", "origin_server_ts":100,
        "content":{"msgtype":"m.text", "body":body, "format":"org.matrix.custom.html", "formatted_body":html}})
}

#[test]
fn a_hashtag_in_a_quoted_phrase_should_match_only_where_it_stands_whole() {
    let messages = [message("$both", "deploy #ops-team; ask #ops later")];
    assert!(found(&messages, "\"deploy #ops\"").is_empty());
}

#[test]
fn a_hashtag_in_typographic_quotes_should_still_need_the_whole_hashtag() {
    assert!(found(&[message("$team", "see #ops-team")], "«#ops»").is_empty());
}

#[test]
fn a_hashtag_searched_should_be_highlighted_where_it_stands_whole() {
    let messages = [message("$both", "#ops-team then #ops")];
    let events: Vec<_> = messages.iter().cloned().map(event).collect();
    let hits = search_events("!room:example.org", &events, "#ops");
    assert_eq!(hits[0].1.highlights, [15, 16, 17, 18]);
}

#[test]
fn a_hashtag_searched_should_fold_as_search_does() {
    assert_eq!(found(&[message("$street", "#Straße")], "#STRASSE"), ["$street"]);
    assert_eq!(found(&[message("$cafe", "#café")], "#cafe"), ["$cafe"]);
}

#[test]
fn a_hashtag_only_in_the_body_should_still_be_found_past_the_formatted_text() {
    assert_eq!(found(&[formatted("$f", "#ops", "<b>#ops-team</b>")], "#ops"), ["$f"]);
}

#[test]
fn an_escaped_hashtag_in_a_plain_body_should_be_found_as_it_shows() {
    assert_eq!(found(&[message("$escaped", "\\#ops")], "#ops"), ["$escaped"]);
}

#[test]
fn each_hashtag_searched_should_need_its_own_whole_hashtag() {
    assert!(found(&[message("$team", "see #ops-team")], "#ops #ops-team").is_empty());
}

#[test]
fn a_hash_that_starts_no_hashtag_should_still_be_found_beside_a_hashtag() {
    assert_eq!(found(&[message("$issue", "fix #42 for #ops")], "#ops #42"), ["$issue"]);
    assert_eq!(found(&[message("$lang", "#ops writes C#")], "#ops C#"), ["$lang"]);
}

#[test]
fn a_hashtag_quoted_right_after_a_word_should_still_need_the_whole_hashtag() {
    assert!(found(&[message("$team", "fix #ops-team")], "fix\"#ops\"").is_empty());
}

#[test]
fn a_hashtag_with_an_accent_written_apart_should_be_found_whole() {
    let messages = [message("$team", "see #cafe\u{301}-team")];
    assert_eq!(found(&messages, "#cafe-team"), ["$team"]);
    assert!(found(&messages, "#cafe").is_empty());
}
