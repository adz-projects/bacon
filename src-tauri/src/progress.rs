//! Live 1-line progress reports for chat turns (Ask, folder chat, compile,
//! comment threads, and Writing Partner). Maps preparation steps, engine SSE
//! tool/reasoning/failover/compaction events, and post-processing phases into
//! short human-readable status lines.

use std::collections::HashMap;

use bigtiny2_protocol::{SSEEvent, SSEEventType};
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusPhase {
    Prep,
    Thinking,
    Tool,
    Post,
    Clear,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusUpdate {
    pub status: String,
    pub phase: StatusPhase,
}

const KNOWN_BRANDS: &[(&str, &str)] = &[
    ("github", "GitHub"),
    ("gitlab", "GitLab"),
    ("pubmed", "PubMed"),
    ("arxiv", "arXiv"),
    ("bibtex", "BibTeX"),
    ("openalex", "OpenAlex"),
    ("crossref", "Crossref"),
    ("youtube", "YouTube"),
    ("sqlite", "SQLite"),
    ("pdf", "PDF"),
    ("mcp", "MCP"),
];

const SERVER_PREFIXES: &[&str] = &["mcp-server-", "mcp_server_", "mcp-", "mcp_"];
const SERVER_SUFFIXES: &[&str] = &[
    "-mcp-server",
    "_mcp_server",
    "-mcp",
    "_mcp",
    "-server",
    "_server",
];

const GENERIC_VERB_PREFIXES: &[&str] = &[
    "get", "set", "list", "read", "write", "search", "find", "query", "fetch", "run", "call",
    "create", "update", "delete",
];

fn clip_chars(s: &str, max_chars: usize) -> String {
    let trimmed = s.trim();
    if let Some((idx, _)) = trimmed.char_indices().nth(max_chars) {
        format!("{}…", trimmed[..idx].trim_end())
    } else {
        trimmed.to_string()
    }
}

fn title_case_word(word: &str) -> String {
    let lower = word.to_ascii_lowercase();
    for &(key, brand) in KNOWN_BRANDS {
        if lower == key {
            return brand.to_string();
        }
    }
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::new();
    for ch in first.to_uppercase() {
        out.push(ch);
    }
    out.push_str(&chars.as_str().to_ascii_lowercase());
    out
}

/// Format an MCP server name cleanly for status lines (e.g.
/// `"mcp-server-zotero"` -> `"Zotero"`, `"google-scholar"` -> `"Google Scholar"`).
pub fn humanize_server_name(raw: &str) -> String {
    let mut stem = raw.trim();
    if stem.is_empty() {
        return "external source".to_string();
    }
    loop {
        let lower = stem.to_ascii_lowercase();
        let mut changed = false;
        for p in SERVER_PREFIXES {
            if lower.starts_with(p) && stem.len() > p.len() {
                stem = &stem[p.len()..];
                changed = true;
                break;
            }
        }
        if !changed {
            for s in SERVER_SUFFIXES {
                if lower.ends_with(s) && stem.len() > s.len() {
                    stem = &stem[..stem.len() - s.len()];
                    changed = true;
                    break;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let stem = stem.trim_matches(|c: char| c == '-' || c == '_' || c.is_whitespace());
    if stem.is_empty() {
        return "external source".to_string();
    }
    if !stem.contains('-') && !stem.contains('_') && stem.chars().any(|c| c.is_uppercase()) {
        return stem.to_string();
    }
    let parts: Vec<String> = stem
        .split(['-', '_', ' '])
        .filter(|w| !w.is_empty())
        .map(title_case_word)
        .collect();
    if parts.is_empty() {
        "external source".to_string()
    } else {
        parts.join(" ")
    }
}

/// Extract a clean, clipped filename from a stored path (stripping Bacon's
/// `src_<id>_` prefix and kitty-web's 16-hex-digit `<hex>-` cache prefix).
pub fn clean_filename(path_str: &str) -> Option<String> {
    let seg = path_str
        .trim()
        .split(['/', '\\'])
        .rfind(|s| !s.is_empty())?;
    let mut name = seg;
    if let Some(after_src) = name.strip_prefix("src_") {
        if let Some((id_part, rest)) = after_src.split_once('_') {
            if !id_part.is_empty()
                && !rest.is_empty()
                && id_part.chars().all(|c| c.is_ascii_alphanumeric())
            {
                name = rest;
            }
        }
    }
    if let Some((hex_part, rest)) = name.split_once('-') {
        if hex_part.len() == 16
            && !rest.is_empty()
            && hex_part.chars().all(|c| c.is_ascii_hexdigit())
        {
            name = rest;
        }
    }
    let cleaned = name.trim();
    if cleaned.is_empty() {
        None
    } else {
        Some(clip_chars(cleaned, 38))
    }
}

/// Extract a host/domain from a URL for short progress labels.
pub fn extract_domain(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let no_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let host_port = no_scheme.split(['/', '?', '#']).next()?.trim();
    let host = host_port.split(':').next()?.trim();
    let clean = host.strip_prefix("www.").unwrap_or(host);
    if clean.is_empty() || !clean.contains('.') || clean.chars().any(char::is_whitespace) {
        return None;
    }
    Some(clean.to_string())
}

fn str_arg<'a>(args: Option<&'a Value>, key: &str) -> Option<&'a str> {
    args.and_then(|v| v.get(key))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn path_arg_filename(args: Option<&Value>) -> Option<String> {
    let v = args?;
    for key in ["path", "file_path", "dir", "folder", "root"] {
        if let Some(raw) = v.get(key).and_then(Value::as_str) {
            if let Some(clean) = clean_filename(raw) {
                return Some(clean);
            }
        }
    }
    if let Some(first) = v
        .get("paths")
        .and_then(Value::as_array)
        .and_then(|arr| arr.iter().find_map(Value::as_str))
    {
        return clean_filename(first);
    }
    None
}

/// Map an active tool call and its arguments into a 1-line status message.
pub fn describe_tool(
    tool_name: &str,
    tool_args: Option<&Value>,
    mcp_servers: &HashMap<String, String>,
) -> String {
    if let Some(server) = mcp_servers.get(tool_name) {
        return format!("Checking {}…", humanize_server_name(server));
    }
    match tool_name {
        "lean_web_search" => match str_arg(tool_args, "query") {
            Some(q) => format!("Searching the web for “{}”…", clip_chars(q, 42)),
            None => "Searching the web…".to_string(),
        },
        "lean_web_search_read_chunk" => "Reading search results…".to_string(),
        "lean_web_find_document" => match str_arg(tool_args, "title") {
            Some(t) => format!("Looking for “{}”…", clip_chars(t, 42)),
            None => "Looking for a document…".to_string(),
        },
        "bacon_search" => match str_arg(tool_args, "query") {
            Some(q) => format!("Searching your library for “{}”…", clip_chars(q, 38)),
            None => "Searching your library…".to_string(),
        },
        "bacon_read_note" | "bacon_read_passage" => "Reading from your library…".to_string(),
        name if name.starts_with("bacon_") => "Looking through your library…".to_string(),
        "plan" => match str_arg(tool_args, "action") {
            Some("set") => "Planning the steps…".to_string(),
            _ => "Following the plan…".to_string(),
        },
        "lean_web_scrape" => match str_arg(tool_args, "url").and_then(extract_domain) {
            Some(domain) => format!("Reading {domain}…"),
            None => "Reading web page…".to_string(),
        },
        "lean_pdf_read_text" | "lean_pdf_read_outline" => match path_arg_filename(tool_args) {
            Some(file) => format!("Reading {file}…"),
            None => "Reading PDF…".to_string(),
        },
        "lean_word_read_text" | "lean_word_read_outline" => match path_arg_filename(tool_args) {
            Some(file) => format!("Reading {file}…"),
            None => "Reading Word document…".to_string(),
        },
        "lean_excel_inspect" | "lean_excel_read_rows" => match path_arg_filename(tool_args) {
            Some(file) => format!("Reading {file}…"),
            None => "Reading spreadsheet…".to_string(),
        },
        "lean_file_read" => match path_arg_filename(tool_args) {
            Some(file) => format!("Reading {file}…"),
            None => "Reading file…".to_string(),
        },
        "lean_read_image" => match path_arg_filename(tool_args) {
            Some(file) => format!("Inspecting {file}…"),
            None => "Inspecting image…".to_string(),
        },
        "lean_doc_search" => match str_arg(tool_args, "query") {
            Some(q) => format!("Searching document for “{}”…", clip_chars(q, 38)),
            None => "Searching document…".to_string(),
        },
        "lean_file_search" => match str_arg(tool_args, "pattern") {
            Some(p) => format!("Searching files for “{}”…", clip_chars(p, 38)),
            None => "Searching files…".to_string(),
        },
        "lean_doc_read_chunk" | "lean_cache_list" => "Reading document passage…".to_string(),
        "lean_analyze_workspace" => match path_arg_filename(tool_args) {
            Some(file) => format!("Inspecting {file}…"),
            None => "Inspecting folder…".to_string(),
        },
        "request_more_steps" => "Continuing work…".to_string(),
        other => {
            if let Some(prefix) = other.split(['_', '-']).next().filter(|p| !p.is_empty()) {
                let lower = prefix.to_ascii_lowercase();
                if lower != "lean" && !GENERIC_VERB_PREFIXES.contains(&lower.as_str()) {
                    return format!("Checking {}…", humanize_server_name(prefix));
                }
            }
            "Running tool…".to_string()
        }
    }
}

fn validate_heading(raw: &str) -> Option<String> {
    let cleaned = raw.trim().trim_end_matches(['.', ':', '…']).trim();
    let count = cleaned.chars().count();
    if !(4..=64).contains(&count) {
        return None;
    }
    let words = cleaned.split_whitespace().count();
    if !(1..=10).contains(&words) {
        return None;
    }
    if !cleaned.chars().next().is_some_and(char::is_alphabetic) {
        return None;
    }
    for forbidden in [
        "<",
        ">",
        "[",
        "]",
        "`",
        "{",
        "}",
        "SELECTED",
        "chunk:",
        "user_message",
        "bacon-",
        "critique-",
        "MECHANICAL_REWRITE",
        "HUMAN_SLOT",
    ] {
        if cleaned.contains(forbidden) {
            return None;
        }
    }
    Some(format!("{cleaned}…"))
}

fn extract_heading_line(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(inner) = trimmed
        .strip_prefix("**")
        .and_then(|s| s.strip_suffix("**"))
    {
        if !inner.contains("**") {
            return validate_heading(inner);
        }
        return None;
    }
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=4).contains(&hashes) {
        let rest = &trimmed[hashes..];
        if rest.starts_with(' ') || rest.starts_with('\t') {
            let mut inner = rest.trim();
            if let Some(unbold) = inner.strip_prefix("**").and_then(|s| s.strip_suffix("**")) {
                inner = unbold;
            }
            return validate_heading(inner);
        }
    }
    None
}

/// Return the latest valid Gemini/OpenAI-style bold or markdown heading from a
/// model's streamed reasoning buffer. Incomplete trailing lines are ignored
/// unless they already close `**...**`.
#[cfg(test)]
pub fn latest_thought_heading(reasoning_buf: &str) -> Option<String> {
    let mut latest = None;
    let mut start = 0usize;
    while start < reasoning_buf.len() {
        let rel_end = reasoning_buf[start..].find('\n');
        match rel_end {
            Some(len) => {
                let line = &reasoning_buf[start..start + len];
                if let Some(h) = extract_heading_line(line) {
                    latest = Some(h);
                }
                start += len + 1;
            }
            None => {
                let tail = reasoning_buf[start..].trim();
                if tail.starts_with("**") && tail.ends_with("**") && tail.len() > 4 {
                    if let Some(h) = extract_heading_line(tail) {
                        latest = Some(h);
                    }
                }
                break;
            }
        }
    }
    latest
}

/// Stateful per-stream SSE progress tracker.
pub struct StreamProgress<'a> {
    mcp_servers: &'a HashMap<String, String>,
    thinking_label: String,
    active_tools: Vec<(Option<String>, String)>,
    reasoning_buf: String,
    reasoning_scanned: usize,
    cached_heading: Option<String>,
    last_emitted: Option<StatusUpdate>,
}

const REASONING_BUF_CAP: usize = 4_096;

impl<'a> StreamProgress<'a> {
    pub fn new(
        thinking_label: impl Into<String>,
        mcp_servers: &'a HashMap<String, String>,
    ) -> Self {
        Self {
            mcp_servers,
            thinking_label: thinking_label.into(),
            active_tools: Vec::new(),
            reasoning_buf: String::new(),
            reasoning_scanned: 0,
            cached_heading: None,
            last_emitted: None,
        }
    }

    fn scan_reasoning_incremental(&mut self) -> Option<String> {
        while self.reasoning_scanned < self.reasoning_buf.len() {
            let tail = &self.reasoning_buf[self.reasoning_scanned..];
            match tail.find('\n') {
                Some(len) => {
                    let line = &tail[..len];
                    if let Some(h) = extract_heading_line(line) {
                        self.cached_heading = Some(h);
                    }
                    self.reasoning_scanned += len + 1;
                }
                None => {
                    let trimmed = tail.trim();
                    if trimmed.starts_with("**") && trimmed.ends_with("**") && trimmed.len() > 4 {
                        if let Some(h) = extract_heading_line(trimmed) {
                            return Some(h);
                        }
                    }
                    break;
                }
            }
        }
        self.cached_heading.clone()
    }

    fn emit(&mut self, update: StatusUpdate, on_status: &mut impl FnMut(StatusUpdate)) {
        if self.last_emitted.as_ref() == Some(&update) {
            return;
        }
        self.last_emitted = Some(update.clone());
        on_status(update);
    }

    pub fn emit_initial(&mut self, on_status: &mut impl FnMut(StatusUpdate)) {
        self.emit(
            StatusUpdate {
                status: self.thinking_label.clone(),
                phase: StatusPhase::Thinking,
            },
            on_status,
        );
    }

    pub fn on_sse(&mut self, event: &SSEEvent, on_status: &mut impl FnMut(StatusUpdate)) {
        match event.event_type {
            SSEEventType::Compaction => {
                self.emit(
                    StatusUpdate {
                        status: "Summarizing earlier conversation…".to_string(),
                        phase: StatusPhase::Thinking,
                    },
                    on_status,
                );
            }
            SSEEventType::ModelFailover => {
                if let Some(model) = event
                    .model
                    .as_deref()
                    .map(str::trim)
                    .filter(|m| !m.is_empty())
                {
                    self.emit(
                        StatusUpdate {
                            status: format!("Switching to {model}…"),
                            phase: StatusPhase::Thinking,
                        },
                        on_status,
                    );
                }
            }
            SSEEventType::ToolStart => {
                let name = event.tool_name.as_deref().unwrap_or("");
                let desc = describe_tool(name, event.tool_args.as_ref(), self.mcp_servers);
                self.active_tools
                    .push((event.tool_call_id.clone(), desc.clone()));
                self.reasoning_buf.clear();
                self.reasoning_scanned = 0;
                self.cached_heading = None;
                self.emit(
                    StatusUpdate {
                        status: desc,
                        phase: StatusPhase::Tool,
                    },
                    on_status,
                );
            }
            SSEEventType::ToolFinish => {
                if matches!(
                    event.tool_name.as_deref(),
                    Some("__budget__" | "__context_budget__" | "__reasoning_budget__")
                ) {
                    return;
                }
                if let Some(ref call_id) = event.tool_call_id {
                    if let Some(idx) = self
                        .active_tools
                        .iter()
                        .position(|(id, _)| id.as_deref() == Some(call_id.as_str()))
                    {
                        self.active_tools.remove(idx);
                    }
                } else if !self.active_tools.is_empty() {
                    self.active_tools.remove(0);
                }
                if let Some((_, still)) = self.active_tools.last() {
                    let still = still.clone();
                    self.emit(
                        StatusUpdate {
                            status: still,
                            phase: StatusPhase::Tool,
                        },
                        on_status,
                    );
                } else {
                    self.emit(
                        StatusUpdate {
                            status: self.thinking_label.clone(),
                            phase: StatusPhase::Thinking,
                        },
                        on_status,
                    );
                }
            }
            SSEEventType::ReasoningDelta => {
                if let Some(content) = event.content.as_deref() {
                    self.reasoning_buf.push_str(content);
                    if self.reasoning_buf.len() > REASONING_BUF_CAP {
                        let mut cut = self.reasoning_buf.len() - REASONING_BUF_CAP;
                        while !self.reasoning_buf.is_char_boundary(cut) {
                            cut += 1;
                        }
                        self.reasoning_buf.drain(..cut);
                        self.reasoning_scanned = self.reasoning_scanned.saturating_sub(cut);
                    }
                    let heading = self.scan_reasoning_incremental();
                    if self.active_tools.is_empty() {
                        let label = heading.unwrap_or_else(|| self.thinking_label.clone());
                        self.emit(
                            StatusUpdate {
                                status: label,
                                phase: StatusPhase::Thinking,
                            },
                            on_status,
                        );
                    }
                }
            }
            SSEEventType::LlmDelta
                if event.content.as_deref().is_some_and(|c| !c.is_empty())
                    && !self.active_tools.is_empty() =>
            {
                self.active_tools.clear();
                self.emit(
                    StatusUpdate {
                        status: self.thinking_label.clone(),
                        phase: StatusPhase::Thinking,
                    },
                    on_status,
                );
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn humanizes_mcp_server_names() {
        assert_eq!(humanize_server_name("zotero"), "Zotero");
        assert_eq!(humanize_server_name("mcp-server-zotero"), "Zotero");
        assert_eq!(humanize_server_name("zotero-mcp"), "Zotero");
        assert_eq!(humanize_server_name("Zotero"), "Zotero");
        assert_eq!(humanize_server_name("google-scholar"), "Google Scholar");
        assert_eq!(humanize_server_name("github"), "GitHub");
        assert_eq!(humanize_server_name("arxiv_mcp_server"), "arXiv");
    }

    #[test]
    fn cleans_stored_source_and_cache_filenames() {
        assert_eq!(
            clean_filename("C:\\Users\\me\\Bacon\\sources\\src_01abc_syllabus.pdf").as_deref(),
            Some("syllabus.pdf")
        );
        assert_eq!(
            clean_filename("/tmp/.cache/0123456789abcdef-report.pdf").as_deref(),
            Some("report.pdf")
        );
        // Real English words that happen to be valid hex must NOT be stripped.
        assert_eq!(
            clean_filename("C:\\notes\\facade-design.pdf").as_deref(),
            Some("facade-design.pdf")
        );
        assert_eq!(
            clean_filename("C:\\notes\\decade-notes.md").as_deref(),
            Some("decade-notes.md")
        );
        assert_eq!(
            clean_filename("C:\\notes\\beefed-up-plan.md").as_deref(),
            Some("beefed-up-plan.md")
        );
        assert_eq!(
            clean_filename("C:\\notes\\draft.md").as_deref(),
            Some("draft.md")
        );
    }

    #[test]
    fn describes_mcp_web_and_document_tools() {
        let mut servers = HashMap::new();
        servers.insert("search_items".to_string(), "mcp-server-zotero".to_string());

        assert_eq!(
            describe_tool("search_items", Some(&json!({ "q": "Kant" })), &servers),
            "Checking Zotero…"
        );
        assert_eq!(
            describe_tool(
                "lean_web_search",
                Some(&json!({ "query": "citation needed 2026" })),
                &servers
            ),
            "Searching the web for “citation needed 2026”…"
        );
        assert_eq!(
            describe_tool("lean_web_search", Some(&json!({})), &servers),
            "Searching the web…"
        );
        assert_eq!(
            describe_tool(
                "lean_web_scrape",
                Some(&json!({ "url": "https://www.stanford.edu/entry/test" })),
                &servers
            ),
            "Reading stanford.edu…"
        );
        assert_eq!(
            describe_tool(
                "lean_pdf_read_text",
                Some(&json!({ "path": "D:\\Bacon\\sources\\src_123abc_paper.pdf" })),
                &servers
            ),
            "Reading paper.pdf…"
        );
        assert_eq!(
            describe_tool(
                "lean_word_read_text",
                Some(&json!({ "path": "D:\\Bacon\\sources\\outline.docx" })),
                &servers
            ),
            "Reading outline.docx…"
        );
        assert_eq!(
            describe_tool(
                "lean_excel_inspect",
                Some(&json!({ "path": "D:\\Bacon\\sources\\budget.xlsx" })),
                &servers
            ),
            "Reading budget.xlsx…"
        );
        assert_eq!(
            describe_tool("obsidian_find", None, &servers),
            "Checking Obsidian…"
        );
    }

    #[test]
    fn extracts_valid_thought_headings_and_rejects_noise() {
        // Incomplete trailing bold line is ignored until closed.
        assert_eq!(latest_thought_heading("**Checking"), None);
        assert_eq!(
            latest_thought_heading("**Checking structure**\nNow reading paragraph"),
            Some("Checking structure…".to_string())
        );
        // Latest valid closed heading wins.
        assert_eq!(
            latest_thought_heading(
                "### Planning outline\nSome thoughts.\n\n**Tightening the opening:**"
            ),
            Some("Tightening the opening…".to_string())
        );
        // Scaffolding and XML/chunk tokens inside headings are rejected.
        assert_eq!(
            latest_thought_heading("**[[SELECTED]] <note> [chunk:1]**"),
            None
        );
    }

    #[test]
    fn stream_progress_handles_concurrent_tools_and_deduplication() {
        let mut servers = HashMap::new();
        servers.insert("zotero_search".to_string(), "Zotero".to_string());
        let mut tracker = StreamProgress::new("Thinking…", &servers);
        let mut seen: Vec<(StatusPhase, String)> = Vec::new();
        let mut record = |u: StatusUpdate| seen.push((u.phase, u.status));

        tracker.emit_initial(&mut record);
        tracker.emit_initial(&mut record); // deduplicated

        tracker.on_sse(
            &SSEEvent {
                event_type: SSEEventType::ToolStart,
                tool_name: Some("zotero_search".into()),
                tool_call_id: Some("c1".into()),
                ..Default::default()
            },
            &mut record,
        );
        tracker.on_sse(
            &SSEEvent {
                event_type: SSEEventType::ToolStart,
                tool_name: Some("lean_web_search".into()),
                tool_call_id: Some("c2".into()),
                tool_args: Some(json!({ "query": "climate data" })),
                ..Default::default()
            },
            &mut record,
        );
        // While tools are running, reasoning deltas don't clobber the tool line.
        tracker.on_sse(&SSEEvent::reasoning("**Comparing sources**\n"), &mut record);
        // Second tool finishes -> falls back to first still-running tool.
        tracker.on_sse(
            &SSEEvent {
                event_type: SSEEventType::ToolFinish,
                tool_name: Some("lean_web_search".into()),
                tool_call_id: Some("c2".into()),
                ..Default::default()
            },
            &mut record,
        );
        // First tool finishes -> falls back to thinking label.
        tracker.on_sse(
            &SSEEvent {
                event_type: SSEEventType::ToolFinish,
                tool_name: Some("zotero_search".into()),
                tool_call_id: Some("c1".into()),
                ..Default::default()
            },
            &mut record,
        );
        // Now a reasoning heading updates the thinking line.
        tracker.on_sse(
            &SSEEvent::reasoning("**Synthesizing answer**\n"),
            &mut record,
        );

        assert_eq!(
            seen,
            vec![
                (StatusPhase::Thinking, "Thinking…".to_string()),
                (StatusPhase::Tool, "Checking Zotero…".to_string()),
                (
                    StatusPhase::Tool,
                    "Searching the web for “climate data”…".to_string()
                ),
                (StatusPhase::Tool, "Checking Zotero…".to_string()),
                (StatusPhase::Thinking, "Thinking…".to_string()),
                (StatusPhase::Thinking, "Synthesizing answer…".to_string()),
            ]
        );
    }
}
