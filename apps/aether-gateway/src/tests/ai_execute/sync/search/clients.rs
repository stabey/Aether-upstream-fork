//! Codex CLI 0.177.3 and OMP v19.4.5 web/search/providers/{openai,codex}.ts.
//! Exercise both sides of the gateway with a Lite-capable model and no
//! context_management (which would independently force standard Responses).
use super::*;
use base64::Engine as _;
use serde_json::Value;

const MODEL: &str = "gpt-6.3-astra";
const SOURCES: &str = "web_search_call.action.sources";
const CLIENT_KEY: &str = "sk-test-omp-search";

fn codex_search_events(search: &Value) -> String {
    let message = json!({
        "id":"msg_1", "type":"message", "role":"assistant", "status":"completed",
        "content":[{"type":"output_text", "text":"Search result", "annotations":[]}]
    });
    // No url_citation fallback. The only source is on the completed search
    // item. The final event omits the items already sent via output_item.done.
    let events = [
        json!({"type":"response.created", "response":{
            "id":"resp_1", "object":"response", "model":MODEL, "status":"in_progress", "output":[]
        }}),
        json!({"type":"response.output_item.done", "output_index":0, "item":search}),
        json!({"type":"response.output_item.done", "output_index":1, "item":message}),
        json!({"type":"response.completed", "response":{
            "id":"resp_1", "object":"response", "model":MODEL, "status":"completed", "output":[],
            "usage":{"input_tokens":10, "output_tokens":4, "total_tokens":14}
        }}),
    ];
    sse(&events)
}

fn sse(events: &[Value]) -> String {
    events
        .iter()
        .map(|event| {
            format!(
                "event: {}\ndata: {event}\n\n",
                event["type"].as_str().unwrap()
            )
        })
        .collect()
}

#[test]
fn omp_web_search_preserves_sources_in_responses_json() {
    run_search_sync_test("omp_json_search", || check_search(false));
}

#[test]
fn omp_web_search_preserves_sources_in_codex_stream() {
    run_search_sync_test("omp_stream_search", || check_search(true));
}

async fn check_search(stream: bool) {
    let search = json!({
        "id":"ws_1", "type":"web_search_call", "status":"completed",
        "action":{"type":"search", "query":"example", "sources":[
            {"type":"url", "url":"https://example.org/result"}
        ]}
    });
    let events = codex_search_events(&search);
    let gateway = TestGateway::start(stream, events, None).await;
    let url = &gateway.url;
    let mut body = json!({
        "model":MODEL, "store":false, "instructions":"Search the web.", "input":"example",
        "tools":[{"type":"web_search"}],
        "tool_choice":{"type":"web_search"}, "include":[SOURCES]
    });
    let mut request = reqwest::Client::new()
        .post(format!("{url}/v1/responses"))
        .bearer_auth(CLIENT_KEY);
    if stream {
        request = request.header("originator", "codex_cli_rs");
        body["stream"] = json!(true);
        body["parallel_tool_calls"] = json!(true);
        body["input"] = json!([{"type":"message","role":"user","content":[{"type":"input_text","text":"example"}]}]);
        body["tools"] = json!([{"type":"web_search","search_context_size":"high"}]);
    }
    let response = request.json(&body).send().await.unwrap();
    let status = response.status();
    let text = response.text().await.unwrap();
    assert_eq!(status, StatusCode::OK, "{text}");
    let plan = gateway
        .seen
        .lock()
        .unwrap()
        .take()
        .expect("Codex execution plan");
    assert_eq!(
        plan["url"],
        "https://chatgpt.com/backend-api/codex/responses"
    );
    assert!(plan["headers"]
        .get("x-openai-internal-codex-responses-lite")
        .is_none());
    assert!(plan["headers"].get("x-codex-exclude").is_none());
    assert!(plan["headers"]
        .get("x-codex-exclude-stream-fields")
        .is_none());
    let upstream = &plan["body"]["json_body"];
    assert_eq!(upstream["stream"], true);
    assert_eq!(upstream["tools"], body["tools"]);
    assert_eq!(upstream["tool_choice"], body["tool_choice"]);
    assert!(upstream["include"]
        .as_array()
        .unwrap()
        .contains(&json!(SOURCES)));
    if stream {
        let items: Vec<Value> = text
            .lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|event| event["type"] == "response.output_item.done")
            .map(|event| event["item"].clone())
            .collect();
        assert!(items.contains(&search), "{text}");
    } else {
        let response: Value = serde_json::from_str(&text).unwrap();
        assert!(
            response["output"].as_array().unwrap().contains(&search),
            "{response}"
        );
    }
}

struct TestGateway {
    url: String,
    seen: Arc<Mutex<Option<Value>>>,
    gateway_handle: tokio::task::JoinHandle<()>,
    runtime_handle: tokio::task::JoinHandle<()>,
}
impl Drop for TestGateway {
    fn drop(&mut self) {
        self.gateway_handle.abort();
        self.runtime_handle.abort();
    }
}

fn runtime_response(stream: bool, request_id: Value, events: String) -> axum::response::Response {
    use axum::response::IntoResponse;

    let headers = json!({"content-type":"text/event-stream"});
    if stream {
        let frames = [
            json!({"type":"headers","payload":{"kind":"headers","status_code":200,"headers":headers}}),
            json!({"type":"data","payload":{"kind":"data","text":events}}),
            json!({"type":"eof","payload":{"kind":"eof"}}),
        ];
        let body: String = frames.iter().map(|frame| format!("{frame}\n")).collect();
        ([(http::header::CONTENT_TYPE, "application/x-ndjson")], body).into_response()
    } else {
        Json(json!({
            "request_id":request_id, "status_code":200, "headers":headers,
            "body":{"body_bytes_b64":base64::engine::general_purpose::STANDARD.encode(events)},
            "telemetry":{"elapsed_ms":1}
        }))
        .into_response()
    }
}

impl TestGateway {
    async fn start(stream: bool, events: String, allowed_effort: Option<&str>) -> Self {
        let seen = Arc::new(Mutex::new(None));
        let capture = Arc::clone(&seen);
        let route = if stream {
            "/v1/execute/stream"
        } else {
            "/v1/execute/sync"
        };
        let runtime = Router::new().route(
            route,
            any(move |Json(plan): Json<Value>| {
                let id = plan["request_id"].clone();
                *capture.lock().unwrap() = Some(plan);
                let events = events.clone();
                async move { runtime_response(stream, id, events) }
            }),
        );
        let mut row = candidate_row("openai:responses");
        row.global_model_name = MODEL.into();
        row.model_provider_model_name = MODEL.into();
        row.model_provider_model_mappings = allowed_effort.map(|effort| {
            vec![StoredProviderModelMapping {
                name: MODEL.into(),
                priority: 1,
                api_formats: Some(vec!["openai:responses".into()]),
                endpoint_ids: None,
                operations: None,
                thinking_efforts: Some(vec![effort.into()]),
            }]
        });
        row.model_supports_streaming = Some(true);
        row.global_model_supports_streaming = Some(true);
        let auth = InMemoryAuthApiKeySnapshotRepository::seed(vec![(
            Some(hash_api_key(CLIENT_KEY)),
            auth_snapshot(),
        )]);
        let candidates = InMemoryMinimalCandidateSelectionReadRepository::seed(vec![row]);
        let catalog = InMemoryProviderCatalogReadRepository::seed(
            vec![provider()],
            vec![endpoint("openai:responses")],
            vec![key()],
        );
        let data = crate::data::GatewayDataState::with_auth_candidate_selection_provider_catalog_and_request_candidate_repository_for_tests(
            Arc::new(auth), Arc::new(candidates), Arc::new(catalog),
            Arc::new(InMemoryRequestCandidateRepository::default()), DEVELOPMENT_ENCRYPTION_KEY,
        );
        let (runtime_url, runtime_handle) = start_server(runtime).await;
        let state = build_state_with_execution_runtime_override(runtime_url)
            .with_data_state_for_tests(data);
        let (url, gateway_handle) = start_server(build_router_with_state(state)).await;

        Self {
            url,
            seen,
            gateway_handle,
            runtime_handle,
        }
    }
}

fn codex_reply() -> String {
    let msg = json!({"id":"msg_1", "type":"message", "role":"assistant", "status":"completed", "phase":"final_answer",
        "content":[{"type":"output_text","text":"OK","annotations":[]}]});
    let created =
        json!({"id":"resp_1","object":"response","model":MODEL,"status":"in_progress","output":[]});
    let mut completed = created.clone();
    completed["status"] = json!("completed");
    completed["output"] = json!([msg]);
    completed["usage"] = json!({"input_tokens":10,"output_tokens":1,"total_tokens":11});
    sse(&[
        json!({"type":"response.created","response":created}),
        json!({"type":"response.output_item.added","output_index":0,"item":{"id":"msg_1","type":"message","role":"assistant","content":[],"status":"in_progress"}}),
        json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"item_id":"msg_1","delta":"OK"}),
        json!({"type":"response.output_item.done","output_index":0,"item":msg}),
        json!({"type":"response.completed","response":completed}),
    ])
}

#[test]
fn codex_configuration_update_routes_on_current_effort_and_preserves_lite_prefix() {
    run_search_sync_test("codex_lite_effort", || async {
        let gateway = TestGateway::start(true, codex_reply(), Some("high")).await;
        let body = json!({
            "model":MODEL,"store":false,"stream":true,
            "reasoning":{"effort":"low"},"prompt_cache_options":{"ttl":"12h"},
            "include":["reasoning.encrypted_content","output.encrypted_content"],
            "input":[
                {"type":"additional_tools","role":"developer","tools":[
                    {"type":"function","name":"lookup","parameters":{"type":"object"}}]},
                {"type":"configuration_update","reasoning":{"effort":"low"}},
                {"type":"message","role":"user","content":[{"type":"input_text","text":"one"}]},
                {"type":"configuration_update","reasoning":{"effort":"high"}},
                {"type":"message","role":"user","content":[{"type":"input_text","text":"two"}]}
            ]
        });
        let response = reqwest::Client::new()
            .post(format!("{}/v1/responses", gateway.url))
            .bearer_auth(CLIENT_KEY)
            .header("x-openai-internal-codex-responses-lite", "true")
            .header("x-codex-exclude", "tools")
            .header(
                "x-codex-exclude-stream-fields",
                "delta.sequence_number,reasoning.added.encrypted_content",
            )
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = response.status();
        let text = response.text().await.unwrap();
        assert_eq!(status, StatusCode::OK, "{text}");
        assert!(text.contains("response.completed"));
        let plan = gateway
            .seen
            .lock()
            .unwrap()
            .take()
            .expect("high-effort route");
        assert_eq!(
            plan["headers"]["x-openai-internal-codex-responses-lite"],
            "true"
        );
        assert_eq!(plan["headers"]["x-codex-exclude"], "tools");
        assert_eq!(
            plan["headers"]["x-codex-exclude-stream-fields"],
            "delta.sequence_number,reasoning.added.encrypted_content"
        );
        let upstream = &plan["body"]["json_body"];
        assert_eq!(upstream["reasoning"]["effort"], "low");
        assert_eq!(upstream["input"], body["input"]);
        assert_eq!(upstream["include"], body["include"]);
        assert_eq!(
            upstream["prompt_cache_options"],
            body["prompt_cache_options"]
        );
    });
}
