//! The decision model: a small classifier that answers typed questions (here,
//! yes/no) over a piece of text in one forward pass. Bacon asks it which folder
//! a new note belongs in.
//!
//! Adapted from Kitty's `kitty-web` decider, which talks to the same endpoint
//! directly rather than through the engine. The wire format is the shared
//! `bigtiny2_protocol::systemone` module, so the two cannot drift. Everything
//! here **fails soft**: not configured, unreachable, slow, or an answer in a
//! shape we do not recognise all mean "no opinion", and the caller falls back
//! to the provider model.
//!
//! The endpoint is configured by the user and usually lives on their own
//! machine or LAN, so it is not run through any outbound-URL filter.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use bigtiny2_protocol::systemone as wire;
use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::config::DecisionModelSettings;

/// One exchange gets this long. Filing runs in the background, so this is
/// generous, but a hung server must not hold the queue.
const BUDGET: Duration = Duration::from_secs(20);
/// Questions per request: a request is one forward pass over the note plus
/// every question, so very long lists are split.
const BATCH: usize = 24;

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(BUDGET)
            .connect_timeout(Duration::from_secs(4))
            .user_agent("bacon-app")
            .build()
            .unwrap_or_default()
    })
}

#[derive(Debug, Clone)]
pub struct Decider {
    url: String,
    api_key: Option<String>,
    model: Option<String>,
}

/// What a connection test found.
#[derive(Debug, Clone, Serialize)]
pub struct ProbeResult {
    pub ok: bool,
    pub rtt_ms: Option<u64>,
    pub error: Option<String>,
}

impl Decider {
    /// From saved settings and the stored key. `None` unless the model is
    /// switched on, has an endpoint and speaks a dialect we know.
    pub fn from_settings(s: &DecisionModelSettings, api_key: Option<String>) -> Option<Self> {
        if !s.configured() {
            return None;
        }
        Self::new(&s.dialect, &s.url, api_key, s.model.clone())
    }

    /// For a connection test of values not yet saved.
    pub fn new(
        dialect: &str,
        url: &str,
        api_key: Option<String>,
        model: Option<String>,
    ) -> Option<Self> {
        if dialect != wire::DIALECT && dialect != wire::DIALECT_URL {
            return None;
        }
        if url.trim().is_empty() {
            return None;
        }
        let non_empty =
            |s: Option<String>| s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        Some(Self {
            // A hosted endpoint's URL is used exactly as given; only the
            // self-hosted dialect is a server root the route is appended to.
            url: wire::endpoint(url, dialect != wire::DIALECT_URL),
            api_key: non_empty(api_key),
            model: non_empty(model),
        })
    }

    /// Ask raw questions about `state`. `None` on any failure.
    async fn ask(&self, state: &str, questions: Map<String, Value>) -> Option<Map<String, Value>> {
        let body = wire::request_body(state, questions, self.model.as_deref());
        let mut req = client().post(&self.url).json(&body);
        if let Some(k) = &self.api_key {
            req = req.bearer_auth(k);
        }
        let resp = req.send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let v = resp.json::<Value>().await.ok()?;
        wire::answers(&v).cloned()
    }

    /// P(yes) for each `(question key, instructions)` about `state`, in order.
    /// An item the model did not answer is `None`. `None` overall when the
    /// model could not be asked at all (so the caller falls back).
    pub async fn yes_scores(
        &self,
        state: &str,
        items: &[(String, String)],
    ) -> Option<Vec<Option<f32>>> {
        if items.is_empty() {
            return Some(Vec::new());
        }
        let mut out: Vec<Option<f32>> = Vec::with_capacity(items.len());
        for batch in items.chunks(BATCH) {
            let mut questions = Map::new();
            for (key, instructions) in batch {
                questions.insert(key.clone(), wire::yes_no(instructions));
            }
            let answers = self.ask(state, questions).await?;
            out.extend(
                batch
                    .iter()
                    .map(|(key, _)| answers.get(key).and_then(wire::parse_yes)),
            );
        }
        Some(out)
    }

    /// A harmless question, to see whether the endpoint answers and how fast.
    pub async fn probe(&self) -> ProbeResult {
        let started = Instant::now();
        let mut q = Map::new();
        q.insert(
            "probe".into(),
            wire::yes_no("Is this text about baking bread?"),
        );
        let answered = self
            .ask("Knead the dough, let it rise, then bake at 220 degrees.", q)
            .await
            .and_then(|a| a.get("probe").and_then(wire::parse_yes));
        let rtt = started.elapsed().as_millis() as u64;
        match answered {
            Some(_) => ProbeResult {
                ok: true,
                rtt_ms: Some(rtt),
                error: None,
            },
            None => ProbeResult {
                ok: false,
                rtt_ms: Some(rtt),
                error: Some(
                    "No usable answer. Check the address (and key and model for a hosted endpoint)."
                        .to_string(),
                ),
            },
        }
    }
}

/// The answer to "does this belong?" for each candidate as `(id, p)`, with
/// unanswered ones dropped, best first. Pure.
pub fn rank(ids: &[String], scores: &[Option<f32>]) -> Vec<(String, f32)> {
    let mut ranked: Vec<(String, f32)> = ids
        .iter()
        .zip(scores)
        .filter_map(|(id, p)| p.map(|p| (id.clone(), p)))
        .collect();
    // Highest first; equal scores keep their order (stable), so the result
    // never depends on hashing.
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    ranked
}

/// For tests and for building a question map by hand.
#[allow(dead_code)]
pub fn question_json(instructions: &str) -> Value {
    json!({ "type": "noul", "instructions": instructions })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn settings(url: &str) -> DecisionModelSettings {
        DecisionModelSettings {
            enabled: true,
            dialect: "systemone".into(),
            url: url.into(),
            model: None,
        }
    }

    /// A one-shot HTTP server that answers every request with `body`, and
    /// hands back what it was sent.
    async fn serve(body: String) -> (String, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 65536];
            let mut seen = Vec::new();
            loop {
                let n = sock.read(&mut buf).await.unwrap();
                seen.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&seen).to_string();
                if let Some(split) = text.find("\r\n\r\n") {
                    let len = text[..split]
                        .lines()
                        .find_map(|l| {
                            l.to_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if seen.len() >= split + 4 + len {
                        break;
                    }
                }
            }
            let reply = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(reply.as_bytes()).await.unwrap();
            String::from_utf8_lossy(&seen).to_string()
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn only_a_switched_on_known_endpoint_makes_a_decider() {
        assert!(Decider::from_settings(&settings("http://box:8080"), None).is_some());
        let mut off = settings("http://box:8080");
        off.enabled = false;
        assert!(Decider::from_settings(&off, None).is_none());
        assert!(Decider::from_settings(&settings("  "), None).is_none());
        let mut odd = settings("http://box:8080");
        odd.dialect = "other".into();
        assert!(Decider::from_settings(&odd, None).is_none());
        // The self-hosted route is appended; a hosted URL is used as given.
        let d = Decider::from_settings(&settings("http://box:8080/"), None).unwrap();
        assert_eq!(d.url, "http://box:8080/v1/systemone");
        let mut hosted = settings("https://gw.example/run");
        hosted.dialect = "systemone-url".into();
        let d = Decider::from_settings(&hosted, Some(" key ".into())).unwrap();
        assert_eq!(d.url, "https://gw.example/run");
        assert_eq!(d.api_key.as_deref(), Some("key"));
    }

    #[test]
    fn ranking_orders_by_probability_and_drops_unanswered() {
        let ids: Vec<String> = ["a", "b", "c", "d"].iter().map(|s| s.to_string()).collect();
        let ranked = rank(&ids, &[Some(0.2), Some(0.9), None, Some(0.9)]);
        assert_eq!(
            ranked,
            vec![("b".into(), 0.9), ("d".into(), 0.9), ("a".into(), 0.2)]
        );
        assert!(rank(&ids, &[None, None, None, None]).is_empty());
    }

    #[tokio::test]
    async fn yes_scores_send_the_state_and_read_each_answer() {
        let (url, seen) =
            serve(r#"{"answers": {"f0": 0.12, "f1": {"noul": 0.91}}}"#.to_string()).await;
        let d = Decider::from_settings(&settings(&url), None).unwrap();
        let items = vec![
            ("f0".to_string(), "Does it belong in Cooking?".to_string()),
            ("f1".to_string(), "Does it belong in Research?".to_string()),
            ("f2".to_string(), "Unanswered".to_string()),
        ];
        let scores = d.yes_scores("Title: Paper notes", &items).await.unwrap();
        assert_eq!(scores, vec![Some(0.12), Some(0.91), None]);
        let request = seen.await.unwrap();
        assert!(request.starts_with("POST /v1/systemone"), "{request}");
        assert!(request.contains("Title: Paper notes"));
        assert!(request.contains("Does it belong in Research?"));
        assert!(request.contains("\"noul\""));
    }

    #[tokio::test]
    async fn an_unreachable_or_garbled_endpoint_has_no_opinion() {
        let d = Decider::from_settings(&settings("http://127.0.0.1:1"), None).unwrap();
        let items = vec![("q".to_string(), "Anything?".to_string())];
        assert_eq!(d.yes_scores("s", &items).await, None);
        assert!(!d.probe().await.ok);

        let (url, _) = serve("not json".to_string()).await;
        let d = Decider::from_settings(&settings(&url), None).unwrap();
        assert_eq!(d.yes_scores("s", &items).await, None);
    }

    #[tokio::test]
    async fn a_probe_reports_success_with_a_round_trip_time() {
        let (url, _) = serve(r#"{"result": {"answers": {"probe": 0.97}}}"#.to_string()).await;
        let d = Decider::from_settings(&settings(&url), None).unwrap();
        let p = d.probe().await;
        assert!(p.ok, "{p:?}");
        assert!(p.rtt_ms.is_some());
    }
}
