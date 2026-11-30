use std::time::Duration;

use super::*;
use crate::EntryKind;

fn reaction(event_id: &str, sender: &str, ts: u64) -> serde_json::Value {
    serde_json::json!({"type":"m.reaction","room_id":"!room:example.org","event_id":event_id,"sender":sender,
        "origin_server_ts":ts,"content":{"m.relates_to":{"rel_type":"m.annotation","event_id":"$root","key":"👍"}}})
}

fn sync_response(request: &str) -> serde_json::Value {
    let mut response = crate::test_server::thread_response(request);
    if request.contains("/sync?") {
        let events = &mut response["rooms"]["join"]["!room:example.org"]["timeline"]["events"];
        // The later reaction arrives first.
        for event in [reaction("$late", "@c:example.org", 5), reaction("$early", "@b:example.org", 3)] {
            events.as_array_mut().unwrap().push(event);
        }
    }
    response
}

#[tokio::test]
async fn a_reaction_should_list_who_used_it_earliest_first() {
    let server = crate::test_server::Server::new(sync_response);
    let account = Account::for_test(&server.url()).await;
    account.client().sync_once(SyncSettings::default().timeout(Duration::ZERO)).await.unwrap();
    let open = open_timeline(account, TimelineKey::room("!room:example.org"), None, false).await.unwrap();
    let TimelineDiff::Reset(entries) = open.reset else { panic!("initial reset") };
    let message = entries
        .iter()
        .find_map(|entry| match &entry.kind {
            EntryKind::Message(message) if message.event_id == "$root" => Some(message),
            _ => None,
        })
        .unwrap();
    let reaction = &message.reactions[0];
    assert_eq!(reaction.count, 2);
    assert_eq!(reaction.senders, vec!["@b:example.org".to_owned(), "@c:example.org".to_owned()]);
}
