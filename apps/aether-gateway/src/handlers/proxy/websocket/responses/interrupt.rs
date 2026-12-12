//! A control frame belongs to a single upstream attempt. The acknowledgement
//! may arrive before or after its terminal event (Codex rust-v0.177.3,
//! codex-api/src/endpoint/responses_websocket.rs). Only the normal terminal
//! settles the turn.

use serde_json::Value;

use super::request::MAX_RESPONSES_WEBSOCKET_RESPONSE_ID_BYTES;

#[derive(Default)]
pub(super) enum InterruptTarget {
    #[default]
    AwaitingCreated,
    Ready(String),
    Unavailable,
}

impl InterruptTarget {
    pub(super) fn observe(&mut self, event: &Value) {
        if event.get("type").and_then(Value::as_str) != Some("response.created") {
            return;
        }
        let Some(id) = event
            .pointer("/response/id")
            .and_then(Value::as_str)
            .filter(|id| valid_response_id(id))
        else {
            *self = Self::Unavailable;
            return;
        };
        match self {
            Self::AwaitingCreated => *self = Self::Ready(id.to_owned()),
            Self::Ready(active) if active != id => *self = Self::Unavailable,
            _ => {}
        }
    }

    pub(super) fn claim(&mut self, id: &str) -> bool {
        if !matches!(self, Self::Ready(active) if active == id) {
            return false;
        }
        *self = Self::Unavailable;
        true
    }
}

fn valid_response_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= MAX_RESPONSES_WEBSOCKET_RESPONSE_ID_BYTES
}

pub(super) fn valid_interrupt(event: &Value) -> bool {
    event.as_object().is_some_and(|obj| obj.len() == 3)
        && event.get("type").and_then(Value::as_str) == Some("response.interrupt")
        && event
            .get("response_id")
            .and_then(Value::as_str)
            .is_some_and(valid_response_id)
        && event.get("mode").and_then(Value::as_str) == Some("discard_partial_items")
}

/// Keep one bounded acknowledgement slot after settlement. A later turn
/// must not receive the old interrupt's acknowledgement, even on socket reuse.
#[derive(Default)]
pub(super) struct InterruptAck(Option<(u64, String)>);

impl InterruptAck {
    pub(super) fn expect(&mut self, generation: u64, response_id: String) {
        self.0 = Some((generation, response_id));
    }

    pub(super) fn should_forward(&mut self, generation: u64, event: &Value) -> bool {
        if !matches!(
            event.get("type").and_then(Value::as_str),
            Some("response.interrupt.accepted" | "response.interrupt.failed")
        ) {
            return true;
        }
        let Some((owner, id)) = &self.0 else {
            return false;
        };
        if *owner != generation
            || event.get("response_id").and_then(Value::as_str) != Some(id.as_str())
        {
            return false;
        }
        self.0 = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::frame::ParsedResponsesWebSocketFrame;
    use super::*;
    use serde_json::json;

    #[test]
    fn response_interrupt_requires_a_created_id_and_is_single_use() {
        let mut target = InterruptTarget::default();
        let created = json!({"type":"response.created","response":{"id":"resp_1"}});
        target.observe(&json!({"type":"response.in_progress","response":{"id":"resp_1"}}));
        assert!(!target.claim("resp_1"));
        target.observe(&created);
        assert!(!target.claim("other"));
        assert!(target.claim("resp_1"));
        target.observe(&created);
        assert!(!target.claim("resp_1"));
        let mut ambiguous = InterruptTarget::default();
        ambiguous.observe(&created);
        ambiguous.observe(&json!({"type":"response.created","response":{"id":"resp_2"}}));
        assert!(!ambiguous.claim("resp_1"));
        assert!(!ambiguous.claim("resp_2"));
    }

    #[test]
    fn response_interrupt_requires_the_codex_control_shape() {
        let command = json!({"type":"response.interrupt","mode":"discard_partial_items","response_id":"resp_1"});
        assert!(valid_interrupt(&command));
        for (field, value) in [
            ("mode", json!("other")),
            ("response_id", json!("")),
            (
                "response_id",
                json!("a".repeat(MAX_RESPONSES_WEBSOCKET_RESPONSE_ID_BYTES + 1)),
            ),
            ("stream_id", json!("other")),
            ("input", json!("new data")),
        ] {
            let mut invalid = command.clone();
            invalid[field] = value;
            assert!(!valid_interrupt(&invalid));
        }
    }

    #[test]
    fn response_interrupt_acks_are_nonterminal_and_do_not_cross_turns() {
        for kind in ["response.interrupt.accepted", "response.interrupt.failed"] {
            let mut slot = InterruptAck::default();
            let ack = json!({"type":kind,"response_id":"resp_1"});
            let text = ack.to_string();
            let frame = ParsedResponsesWebSocketFrame::parse(&text).unwrap();
            assert!(!frame.is_terminal());
            assert!(!slot.should_forward(1, &ack));
            slot.expect(1, "resp_1".into());
            assert!(!slot.should_forward(1, &json!({"type":kind,"response_id":"other"})));
            assert!(slot.should_forward(1, &json!({"type":"response.completed"})));
            assert!(slot.should_forward(1, &ack));
            assert!(!slot.should_forward(1, &ack));
            slot.expect(1, "resp_1".into());
            assert!(!slot.should_forward(2, &ack));
        }
    }
}
