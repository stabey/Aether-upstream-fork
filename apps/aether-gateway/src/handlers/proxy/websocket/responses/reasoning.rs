//! A WebSocket continuation carries only the input delta. Remember the last
//! configuration update on each side of the gateway, keyed by the proven
//! response ID. Top-level effort remains the request's own baseline.

use crate::ai_serving::{
    openai_can_inherit_reasoning_effort, openai_normalize_reasoning_effort,
    openai_reasoning_effort_update,
};
use aether_data_contracts::repository::usage::{
    WS_PROVIDER_EFFORT_METADATA_KEY, WS_REQUESTED_EFFORT_METADATA_KEY,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ai_serving::InheritedReasoningEffort;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ContinuationReasoning {
    requested: Option<String>,
    provider: Option<String>,
}

impl ContinuationReasoning {
    pub(super) fn is_empty(&self) -> bool {
        self.requested.is_none() && self.provider.is_none()
    }

    /// A completed compaction establishes a new baseline for descendants.
    /// Only the pending response is changed. Its parent and this attempt's
    /// reporting are unaffected, and failed attempts never publish an ID.
    pub(super) fn observe_output(&mut self, event: &Value) {
        if self.is_empty() {
            return;
        }
        let compacted =
            |item: &Value| item.get("type").and_then(Value::as_str) == Some("compaction");
        let reset = match event.get("type").and_then(Value::as_str) {
            Some("response.output_item.done") => event.get("item").is_some_and(compacted),
            Some("response.completed" | "response.done") => event
                .pointer("/response/output")
                .and_then(Value::as_array)
                .is_some_and(|items| items.iter().any(compacted)),
            _ => false,
        };
        if reset {
            *self = Self::default();
        }
    }

    /// Called only after ownership and model validation. These are private
    /// per-turn extensions, never additions to a client or upstream event.
    pub(super) fn seed(&self, parts: &mut http::request::Parts, client_event: &Value) {
        if self.is_empty() {
            return;
        }
        if let Some(raw) = &self.requested {
            if openai_can_inherit_reasoning_effort(client_event) {
                parts
                    .extensions
                    .insert(InheritedReasoningEffort(raw.clone()));
            }
        }
        parts.extensions.insert(self.clone());
    }

    pub(super) fn for_turn(
        parts: &http::request::Parts,
        client_event: &Value,
        provider_event: &Value,
        report: &mut Value,
    ) -> Self {
        let parent = parts.extensions.get::<Self>();
        let mut resolve = |body: &Value, previous: Option<&str>, key: &str, model_key: &str| {
            // The report template may come from an older turn. Never trust
            // a stale override after switching branches or resetting context.
            if let Some(object) = report.as_object_mut() {
                object.remove(key);
            }
            let update = openai_reasoning_effort_update(body);
            let inherited = previous.filter(|_| openai_can_inherit_reasoning_effort(body));
            let raw = update.or(inherited)?;
            let model = body.get("model").and_then(Value::as_str);
            if inherited.is_some() || model.is_none() {
                let model = model
                    .or_else(|| report.get(model_key).and_then(Value::as_str))
                    .unwrap_or_default();
                report[key] =
                    Value::String(openai_normalize_reasoning_effort(raw, model).to_owned());
            }
            Some(raw.to_owned())
        };
        Self {
            requested: resolve(
                client_event,
                parent.and_then(|p| p.requested.as_deref()),
                WS_REQUESTED_EFFORT_METADATA_KEY,
                "model",
            ),
            provider: resolve(
                provider_event,
                parent.and_then(|p| p.provider.as_deref()),
                WS_PROVIDER_EFFORT_METADATA_KEY,
                "mapped_model",
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::state::ContinuationResponseIds;
    use super::*;
    use serde_json::json;

    const MODEL: &str = "gpt-6.3-astra";

    fn parts() -> http::request::Parts {
        http::Request::new(()).into_parts().0
    }

    fn update(effort: &str) -> Value {
        json!({
            "type":"response.create", "model":MODEL, "reasoning":{"effort":"low"},
            "input":[{"type":"configuration_update","reasoning":{"effort":effort}}]
        })
    }

    #[test]
    fn configuration_update_follows_the_proven_parent_and_preserves_delta_bodies() {
        let mut ids = ContinuationResponseIds::default();
        let mut report = json!({"model": MODEL, "mapped_model": MODEL, "websocket_mode":true});
        let first = ContinuationReasoning::for_turn(
            &parts(),
            &update("ultra"),
            &update("xhigh"),
            &mut report,
        );
        ids.remember_connection_local("resp_1", first);
        let mut second = update("disabled");
        second.as_object_mut().unwrap().remove("model");
        second["previous_response_id"] = json!("resp_1");
        let mut planning = parts();
        ids.reasoning("resp_1")
            .unwrap()
            .seed(&mut planning, &second);
        assert!(planning
            .extensions
            .get::<InheritedReasoningEffort>()
            .is_none());
        let next =
            ContinuationReasoning::for_turn(&planning, &second, &update("disabled"), &mut report);
        assert_eq!(report["websocket_requested_reasoning_effort"], "persistent");
        ids.remember_connection_local("resp_2", next);

        for (parent, raw, requested, provider) in [
            ("resp_2", "disabled", "persistent", "persistent"),
            ("resp_1", "ultra", "ultra", "xhigh"),
        ] {
            let delta = json!({
                "type":"response.create", "previous_response_id":parent, "reasoning":{"effort":"low"},
                "input":[{"type":"configuration_update","text":{"verbosity":"high"}},{"type":"compaction_trigger"}]
            });
            report["original_request_body"] = delta.clone();
            let mut planning = parts();
            let previous = ids.reasoning(parent).unwrap();
            previous.seed(&mut planning, &delta);
            assert_eq!(
                planning
                    .extensions
                    .get::<InheritedReasoningEffort>()
                    .unwrap()
                    .0,
                raw
            );
            let inherited = ContinuationReasoning::for_turn(&planning, &delta, &delta, &mut report);
            assert_eq!(&inherited, previous);
            assert_eq!(report["websocket_requested_reasoning_effort"], requested);
            assert_eq!(report["websocket_provider_reasoning_effort"], provider);
            assert_eq!(report["original_request_body"], delta);
        }
        ids.clear();
        assert!(ids.reasoning("resp_1").is_none());
        assert!(ids.reasoning("resp_2").is_none());
    }

    #[test]
    fn configuration_update_is_retired_only_after_compaction_finishes() {
        let mut report = json!({"model":MODEL, "mapped_model":MODEL});
        let parent = ContinuationReasoning::for_turn(
            &parts(),
            &update("high"),
            &update("high"),
            &mut report,
        );
        for event in [
            json!({"type":"response.output_item.done","item":{"type":"compaction"}}),
            json!({"type":"response.completed","response":{"output":[{"type":"compaction"}]}}),
        ] {
            let mut next = parent.clone();
            next.observe_output(
                &json!({"type":"response.output_item.added","item":{"type":"compaction"}}),
            );
            assert_eq!(next, parent);
            next.observe_output(&event);
            assert!(next.is_empty());
            assert_eq!(parent.requested.as_deref(), Some("high"));
        }
    }

    #[test]
    fn configuration_update_stops_at_compaction_or_a_new_update() {
        let mut report = json!({"model":MODEL, "mapped_model":MODEL});
        let previous = ContinuationReasoning::for_turn(
            &parts(),
            &update("high"),
            &update("high"),
            &mut report,
        );
        let mut planning = parts();
        let mut compact = update("max");
        compact["input"]
            .as_array_mut()
            .unwrap()
            .push(json!({"type":"compaction"}));
        previous.seed(&mut planning, &compact);
        assert!(planning
            .extensions
            .get::<InheritedReasoningEffort>()
            .is_none());
        assert!(
            ContinuationReasoning::for_turn(&planning, &compact, &compact, &mut report).is_empty()
        );
        let mut resumed = compact;
        resumed["input"]
            .as_array_mut()
            .unwrap()
            .push(update("low")["input"][0].clone());
        let next = ContinuationReasoning::for_turn(&planning, &resumed, &resumed, &mut report);
        assert_eq!(next.requested.as_deref(), Some("low"));
        assert_eq!(next.provider.as_deref(), Some("low"));
        assert!(report.get("websocket_requested_reasoning_effort").is_none());
        assert!(report.get("websocket_provider_reasoning_effort").is_none());

        // OMP may change the top-level value directly. A plain baseline
        // never becomes a sticky configuration_update on a subsequent turn.
        let direct = json!({"model":MODEL,"reasoning":{"effort":"high"},"input":[]});
        assert!(
            ContinuationReasoning::for_turn(&parts(), &direct, &direct, &mut report).is_empty()
        );
    }
}
