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

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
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
    /// Addresses to try, best guess first. Usually one; a hosted endpoint given
    /// as a bare server path also gets the System One route appended as a
    /// second guess, since that is the mistake people make.
    urls: Vec<String>,
    /// The index in `urls` that last answered, so later calls go straight to it.
    working: Arc<AtomicUsize>,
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
        // A hosted endpoint's URL is used exactly as given; only the
        // self-hosted dialect is a server root the route is appended to.
        let hosted = dialect == wire::DIALECT_URL;
        let mut urls = vec![wire::endpoint(url, !hosted)];
        if hosted {
            let with_route = wire::endpoint(url, true);
            if !urls.contains(&with_route) {
                urls.push(with_route);
            }
        }
        Some(Self {
            urls,
            working: Arc::new(AtomicUsize::new(0)),
            api_key: non_empty(api_key),
            model: non_empty(model),
        })
    }

    /// Ask raw questions about `state`. `None` on any failure.
    async fn ask(&self, state: &str, questions: Map<String, Value>) -> Option<Map<String, Value>> {
        self.ask_why(state, questions).await.ok()
    }

    /// Like `ask`, but says what went wrong. An address that answers "not
    /// found" or "moved" is not the route, so the next guess is tried; a server
    /// that cannot be reached at all ends it.
    async fn ask_why(
        &self,
        state: &str,
        questions: Map<String, Value>,
    ) -> Result<Map<String, Value>, String> {
        let body = wire::request_body(state, questions, self.model.as_deref());
        let first = self
            .working
            .load(Ordering::Relaxed)
            .min(self.urls.len() - 1);
        let order = std::iter::once(first).chain((0..self.urls.len()).filter(|i| *i != first));
        let mut last = String::new();
        for i in order {
            let url = &self.urls[i];
            let mut req = client().post(url).json(&body);
            if let Some(k) = &self.api_key {
                req = req.bearer_auth(k);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| format!("could not reach {url}: {e}"))?;
            let status = resp.status();
            if !status.is_success() {
                let text = resp.text().await.unwrap_or_default();
                last = format!("{url} answered {status}{}", error_note(&text));
                continue;
            }
            let v = resp
                .json::<Value>()
                .await
                .map_err(|e| format!("{url} did not answer with JSON: {e}"))?;
            return match wire::answers(&v) {
                Some(answers) => {
                    self.working.store(i, Ordering::Relaxed);
                    Ok(answers.clone())
                }
                None => Err(format!("{url} answered, but not with answers")),
            };
        }
        Err(last)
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
            .ask_why("Knead the dough, let it rise, then bake at 220 degrees.", q)
            .await;
        let rtt = started.elapsed().as_millis() as u64;
        let failure = match answered {
            Ok(a) if a.get("probe").and_then(wire::parse_yes).is_some() => None,
            Ok(_) => Some("The server answered, but not the question asked.".to_string()),
            Err(why) => Some(why),
        };
        ProbeResult {
            ok: failure.is_none(),
            rtt_ms: Some(rtt),
            error: failure.map(|why| {
                format!("{why}. Check the address (and key and model for a hosted endpoint).")
            }),
        }
    }
}

/// The server's own reason from an error body like
/// `{"error": {"message": "..."}}`, as ` (reason)`; empty when there is none.
fn error_note(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            let e = v.get("error")?;
            e.get("message").or(Some(e))?.as_str().map(str::to_string)
        })
        .map(|m| format!(" ({m})"))
        .unwrap_or_default()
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

    /// A server with several routes: `(path, status, body)`. Answers every
    /// request until the test ends; returns its address.
    async fn serve_routes(routes: Vec<(&'static str, u16, &'static str)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let (mut sock, _) = listener.accept().await.unwrap();
                let routes = routes.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 65536];
                    let mut seen = Vec::new();
                    loop {
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        seen.extend_from_slice(&buf[..n]);
                        let text = String::from_utf8_lossy(&seen).to_string();
                        if let Some(split) = text.find("\r\n\r\n") {
                            let len = text[..split]
                                .lines()
                                .find_map(|l| {
                                    l.to_lowercase()
                                        .strip_prefix("content-length:")
                                        .and_then(|v| v.trim().parse::<usize>().ok())
                                })
                                .unwrap_or(0);
                            if seen.len() >= split + 4 + len {
                                break;
                            }
                        }
                    }
                    let text = String::from_utf8_lossy(&seen).to_string();
                    let path = text.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let (status, body) = routes
                        .iter()
                        .find(|(p, _, _)| *p == path)
                        .map(|(_, s, b)| (*s, *b))
                        .unwrap_or((404, r#"{"error":{"message":"File Not Found"}}"#));
                    let reply = format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(reply.as_bytes()).await;
                });
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn a_hosted_address_that_is_really_a_server_path_still_works() {
        let root = serve_routes(vec![(
            "/d1/v1/systemone",
            200,
            r#"{"answers":{"probe":{"type":"noul","noul":0.98}}}"#,
        )])
        .await;
        let mut s = settings(&format!("{root}/d1/"));
        s.dialect = "systemone-url".into();
        let d = Decider::from_settings(&s, None).unwrap();
        assert!(d.probe().await.ok);
        // The route that worked is remembered.
        assert_eq!(d.working.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn a_failed_probe_says_what_the_server_said() {
        let root = serve_routes(vec![]).await;
        let d = Decider::from_settings(&settings(&format!("{root}/nope")), None).unwrap();
        let probe = d.probe().await;
        assert!(!probe.ok);
        let why = probe.error.unwrap();
        assert!(
            why.contains("404") && why.contains("File Not Found"),
            "{why}"
        );
        assert!(why.contains("/nope/v1/systemone"), "{why}");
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
        assert_eq!(d.urls, ["http://box:8080/v1/systemone"]);
        let mut hosted = settings("https://gw.example/run");
        hosted.dialect = "systemone-url".into();
        let d = Decider::from_settings(&hosted, Some(" key ".into())).unwrap();
        // ...but a hosted address that is not the route also gets the route as a
        // second guess.
        assert_eq!(
            d.urls,
            [
                "https://gw.example/run",
                "https://gw.example/run/v1/systemone"
            ]
        );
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

    /// Against a real server: `BACON_D1_URL=http://host:port/d1/ cargo test --lib
    /// -- --ignored live_decider`. Checks the probe and a realistic folder
    /// question batch, where the right folder should score highest.
    #[tokio::test]
    #[ignore = "needs a decision-model server (BACON_D1_URL)"]
    async fn live_decider() {
        let url = std::env::var("BACON_D1_URL").expect("set BACON_D1_URL");
        let d = Decider::new("systemone", &url, None, None).unwrap();
        let probe = d.probe().await;
        println!("probe: {probe:?}");
        assert!(probe.ok, "{probe:?}");

        let items: Vec<(String, String)> = vec![
            ("f0".into(), "Does this note belong in the folder \"Cooking\"?".into()),
            ("f1".into(), "Does this note belong in the folder \"Tax / 2025\"?".into()),
            ("f2".into(), "Does this note belong in the folder \"Research / Papers\"? That folder already holds notes titled: Attention Is All You Need.".into()),
        ];
        let state = "Title: Sourdough starter

Feed the starter daily with flour and water, then bake the loaf at 230 degrees.";
        let scores = d.yes_scores(state, &items).await;
        println!("scores: {scores:?}");
        let scores = scores.expect("the server answered");
        assert_eq!(scores.len(), 3);
        assert!(scores.iter().all(|s| s.is_some()), "{scores:?}");
        assert!(scores[0] > scores[1] && scores[0] > scores[2], "{scores:?}");
    }
}
