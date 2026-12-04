//! The source carried by a Typst image on the wire.

use matrix_sdk::ruma::{events::AnySyncTimelineEvent, serde::Raw};
use serde::Deserialize;
use serde_json::{Map, Value, value::RawValue};

pub(crate) const SOURCE: &str = "chat.bettermatrix.typst_source";

/// Check the JSON size as sent, including escapes. Leave room in the 64 KiB Matrix
/// event limit for encryption, the image metadata and the event envelope.
pub fn source_fits(source: &str) -> bool {
    const LIMIT: usize = 32 * 1024;
    source.len() <= LIMIT && serde_json::to_string(source).is_ok_and(|json| json.len() <= LIMIT)
}

/// Skip the image metadata and deserialize only the fields needed to find the source.
pub(crate) fn source_from_event(raw: &Raw<AnySyncTimelineEvent>) -> Option<String> {
    #[derive(Deserialize)]
    struct Content<'a> {
        #[serde(borrow)]
        msgtype: Option<std::borrow::Cow<'a, str>>,
        #[serde(rename = "chat.bettermatrix.typst_source", borrow)]
        source: Option<&'a RawValue>,
        #[serde(rename = "m.new_content", borrow)]
        replacement: Option<&'a RawValue>,
    }

    let content = raw.get_field::<Content<'_>>("content").ok().flatten()?;
    let content = match content.replacement {
        Some(replacement) => serde_json::from_str(replacement.get()).ok()?,
        None => content,
    };
    if content.msgtype.as_deref() != Some("m.image") {
        return None;
    }
    let source: String = serde_json::from_str(content.source?.get()).ok()?;
    (!source.trim().is_empty()).then_some(source)
}

pub(crate) fn extra_content(message: &crate::Outgoing) -> Result<Option<Map<String, Value>>, crate::Error> {
    let crate::Outgoing::Typst { source, upload } = message else { return Ok(None) };
    if source.trim().is_empty() || !source_fits(source) || upload.mime() != mime_guess::mime::IMAGE_PNG {
        return Err(crate::Error::MessageUnavailable);
    }
    Ok(Some(Map::from_iter([(SOURCE.to_owned(), source.clone().into())])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_typst_source_limit_should_count_json_escaping() {
        assert!(source_fits(&"#".repeat(20_000)));
        assert!(!source_fits(&"\\".repeat(20_000)));
    }

    #[test]
    fn an_edited_typst_image_should_expose_only_the_replacement_source() {
        let source = "= Grüße\n\n$ x^2 $";
        let raw = Raw::from_json(
            serde_json::value::to_raw_value(&json!({
                "content": {
                    "msgtype": "m.image",
                    "chat.bettermatrix.typst_source": "Old source",
                    "m.new_content": {
                        "msgtype": "m.image",
                        "chat.bettermatrix.typst_source": source
                    }
                }
            }))
            .expect("edit JSON"),
        );
        assert_eq!(source_from_event(&raw).as_deref(), Some(source));
    }
}
