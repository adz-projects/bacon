//! Bacon's read-only approval gate (spec v1 policy: deny anything that is
//! not a read inside Bacon's own data directory).
//!
//! The engine pauses a turn on any tool call that needs approval and reports
//! it on the app event stream; Bacon must answer or the turn stalls. The
//! gate answers every pause automatically: read-only tools whose paths are
//! verifiably inside Bacon's data dir are allowed, everything else is
//! denied with a reason the UI can show.
//!
//! Web tools (`kitty-web`) are the one exception to "reads inside Bacon's
//! data": they are allowed only in comment threads and partner mode
//! (`ToolScope::LibraryAndWeb`), never in Ask, folder chat, filing or vision.
//! The same scope is pinned on every session as the engine's `tool_allow`
//! (`tool_allow`), so a session outside it is never even offered them.
//!
//! The user's own MCP servers follow the same rule: a server switched on for
//! "comments and the writing partner" in Settings → MCP servers adds its tools
//! to that scope only (`extra` below), and they pass the gate there and
//! nowhere else. Its tools may not reuse a kitty-tools/kitty-web name
//! (`is_reserved`), so they can never slip past the read-only rules.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

/// kitty-tools' read surface. Anything not listed is denied, including the
/// shell tools (even `lean_shell_ro`) and every write/cache-delete tool.
const READ_TOOLS: &[&str] = &[
    "lean_word_read_text",
    "lean_word_read_outline",
    "lean_doc_read_chunk",
    "lean_doc_search",
    "lean_excel_inspect",
    "lean_excel_read_rows",
    "lean_pdf_read_text",
    "lean_pdf_read_outline",
    "lean_file_read",
    "lean_read_image",
    "lean_analyze_workspace",
    "lean_cache_list",
    "lean_cache_view",
    "lean_scratchpad_get",
    "lean_scratchpad_list",
];

/// Read tools that need no path argument: they operate on the plugin home,
/// which Bacon scopes to its own data dir via `KITTY_PLUGIN_HOME`.
///
/// The `lean_doc_*` continuation tools address a document already in that
/// cache by `document_id` — and only a read that passed this gate can have
/// put it there.
const PATHLESS_READ_TOOLS: &[&str] = &[
    "lean_doc_read_chunk",
    "lean_doc_search",
    "lean_cache_list",
    "lean_cache_view",
    "lean_scratchpad_get",
    "lean_scratchpad_list",
];

/// kitty-web's tools: web search, its result paging, and page scraping.
pub const WEB_TOOLS: &[&str] = &[
    "lean_web_search",
    "lean_web_search_read_chunk",
    "lean_web_scrape",
];

/// The engine's synthetic step-budget extension tool: lets long partner and
/// comment turns request another batch of steps instead of stopping at the
/// 20-step checkpoint.
pub const BUDGET_TOOL: &str = "request_more_steps";

/// Names a user's server may not contribute: everything kitty-tools and
/// kitty-web offer (`lean_*`), the engine's delegation tool, and the engine's
/// step-budget tool. A server advertising one of these is not given it — the
/// read-only rules for the library tools must not be bypassed by a same-named
/// tool elsewhere.
pub fn is_reserved(tool_name: &str) -> bool {
    tool_name.starts_with("lean_") || tool_name == "call_specialist" || tool_name == BUDGET_TOOL
}

/// Which tools a session may use. Every model turn names its scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolScope {
    /// The read-only library tools only: Ask, folder chat, filing, vision.
    Library,
    /// The library tools plus the web: comment threads and partner mode.
    LibraryAndWeb,
}

/// The engine `tool_allow` list for a scope (session metadata). An explicit
/// list, never "unrestricted": anything not named here is neither offered
/// nor dispatched, specialists included. `extra` are the tools of the user's
/// servers switched on for comments and the partner; they join the
/// `LibraryAndWeb` scope only.
pub fn tool_allow(scope: ToolScope, extra: &[String]) -> Vec<String> {
    let mut tools: Vec<String> = READ_TOOLS.iter().map(|t| t.to_string()).collect();
    if scope == ToolScope::LibraryAndWeb {
        tools.extend(WEB_TOOLS.iter().map(|t| t.to_string()));
        tools.push(BUDGET_TOOL.to_string());
        for name in extra {
            if !is_reserved(name) && !tools.contains(name) {
                tools.push(name.clone());
            }
        }
    }
    tools
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    Allow,
    Deny(String),
}

/// A proposed saved "Always allow" read rule attached to a HITL approval card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApprovalRuleProposal {
    pub root_path: String,
    pub label: String,
    pub explanation: String,
}

/// A friendly, user-facing prompt shown in Bacon's HITL approval card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApprovalPrompt {
    pub action_id: String,
    pub session_id: String,
    pub tool_name: String,
    pub title: String,
    pub summary: String,
    pub detail: String,
    pub origin: String,
    pub paths: Vec<String>,
    pub reason: Option<String>,
    pub escalated: bool,
    pub always_allow: Vec<ApprovalRuleProposal>,
    pub allow_label: String,
}

/// Result of evaluating an engine `hitl_pause` event.
#[derive(Debug, Clone, PartialEq)]
pub enum PauseOutcome {
    AutoAllow,
    AutoDeny(String),
    AskUser(Box<ApprovalPrompt>),
}

/// Context needed to evaluate one paused tool call.
pub struct PauseContext<'a> {
    pub action_id: &'a str,
    pub session_id: &'a str,
    pub scope: ToolScope,
    pub tool_name: &'a str,
    pub tool_args: &'a Value,
    pub data_dir: &'a Path,
    pub granted: &'a [PathBuf],
    pub saved_rules: &'a [PathBuf],
    pub extra: &'a [String],
    pub server_by_tool: &'a HashMap<String, String>,
    pub origin: &'a str,
    pub escalated: bool,
    pub engine_reason: Option<&'a str>,
}

/// Evaluate a paused tool call for Bacon's HITL flow.
///
/// - Private Bacon files (`bacon.db*`, `config.json*`) are always hard-denied.
/// - Escalated pauses (API v3) are never auto-approved and never offer
///   "Always allow".
/// - Reads inside Bacon's data dir, session grants, or saved approval rules
///   auto-allow.
/// - Reads of valid absolute paths outside those roots ask the user with a
///   friendly card and expansive "Always allow" folder rule proposals.
/// - Non-read tools, out-of-scope tools, and unverified/relative paths are
///   hard-denied.
pub fn evaluate_pause(ctx: &PauseContext<'_>) -> PauseOutcome {
    let paths = path_args(ctx.tool_args);
    if READ_TOOLS.contains(&ctx.tool_name) && paths.iter().any(|p| is_private_file(p)) {
        return PauseOutcome::AutoDeny(
            "Bacon keeps its own database and settings off limits to AI tools.".to_string(),
        );
    }

    if ctx.escalated {
        let prompt = build_prompt(
            ctx,
            paths,
            Vec::new(),
            ctx.engine_reason.map(str::trim).filter(|s| !s.is_empty()),
        );
        return PauseOutcome::AskUser(Box::new(prompt));
    }

    let mut all_grants: Vec<PathBuf> =
        Vec::with_capacity(ctx.granted.len() + ctx.saved_rules.len());
    all_grants.extend_from_slice(ctx.granted);
    all_grants.extend_from_slice(ctx.saved_rules);

    match decide_in(
        ctx.scope,
        ctx.tool_name,
        ctx.tool_args,
        ctx.data_dir,
        &all_grants,
        ctx.extra,
    ) {
        Decision::Allow => PauseOutcome::AutoAllow,
        Decision::Deny(reason) => {
            let can_ask_read = READ_TOOLS.contains(&ctx.tool_name)
                && !paths.is_empty()
                && paths
                    .iter()
                    .all(|p| is_absolute_no_escape(p) && !is_private_file(p));
            if !can_ask_read {
                return PauseOutcome::AutoDeny(reason);
            }
            let proposals = proposals_for_call(ctx.tool_name, &paths);
            let prompt = build_prompt(ctx, paths, proposals, None);
            PauseOutcome::AskUser(Box::new(prompt))
        }
    }
}

fn build_prompt(
    ctx: &PauseContext<'_>,
    paths: Vec<String>,
    always_allow: Vec<ApprovalRuleProposal>,
    reason: Option<&str>,
) -> ApprovalPrompt {
    let (title, summary, mut detail) =
        describe_tool_request(ctx.tool_name, ctx.tool_args, &paths, ctx.server_by_tool);
    if ctx.escalated {
        detail = match reason {
            Some(r) => format!("{r} This request needs your answer every time and can’t be saved as Always allow."),
            None => "The engine flagged this request for a closer look. It needs your answer every time and can’t be saved as Always allow.".to_string(),
        };
    }
    ApprovalPrompt {
        action_id: ctx.action_id.to_string(),
        session_id: ctx.session_id.to_string(),
        tool_name: ctx.tool_name.to_string(),
        title,
        summary,
        detail,
        origin: ctx.origin.to_string(),
        paths,
        reason: reason.map(str::to_string),
        escalated: ctx.escalated,
        always_allow,
        allow_label: "Allow once".to_string(),
    }
}

fn describe_tool_request(
    tool_name: &str,
    tool_args: &Value,
    paths: &[String],
    server_by_tool: &HashMap<String, String>,
) -> (String, String, String) {
    let target = paths
        .first()
        .and_then(|p| crate::progress::clean_filename(p))
        .unwrap_or_else(|| "a file".to_string());
    let plural = paths.len() > 1;
    let subject = if plural {
        format!("{target} and {} more", paths.len() - 1)
    } else {
        format!("“{target}”")
    };
    let ro = "Read-only — Bacon won’t change or delete anything.";

    if let Some(server) = server_by_tool.get(tool_name) {
        let name = crate::progress::humanize_server_name(server);
        return (
            format!("Use {name}"),
            format!("The assistant wants to run an action through {name}."),
            "This comes from an external MCP server you enabled.".to_string(),
        );
    }

    match tool_name {
        "lean_pdf_read_text" => (
            "Read a PDF".to_string(),
            format!("The assistant wants to read the text of {subject}."),
            ro.to_string(),
        ),
        "lean_pdf_read_outline" => (
            "Check a PDF’s outline".to_string(),
            format!("The assistant wants to peek at the table of contents of {subject}."),
            ro.to_string(),
        ),
        "lean_word_read_text" => (
            "Read a Word document".to_string(),
            format!("The assistant wants to read {subject}."),
            ro.to_string(),
        ),
        "lean_word_read_outline" => (
            "Check a Word document’s outline".to_string(),
            format!("The assistant wants to look at the headings in {subject}."),
            ro.to_string(),
        ),
        "lean_excel_inspect" => (
            "Inspect a spreadsheet".to_string(),
            format!("The assistant wants to see the sheets and columns in {subject}."),
            ro.to_string(),
        ),
        "lean_excel_read_rows" => (
            "Read a spreadsheet".to_string(),
            format!("The assistant wants to read rows from {subject}."),
            ro.to_string(),
        ),
        "lean_read_image" => (
            "Look at an image".to_string(),
            format!("The assistant wants to view {subject}."),
            ro.to_string(),
        ),
        "lean_analyze_workspace" => (
            "Look inside a folder".to_string(),
            format!("The assistant wants to browse the files in {subject}."),
            ro.to_string(),
        ),
        "lean_file_read" => (
            "Read a file".to_string(),
            format!("The assistant wants to read {subject}."),
            ro.to_string(),
        ),
        "lean_web_search" => (
            "Search the web".to_string(),
            match tool_args.get("query").and_then(Value::as_str) {
                Some(q) if !q.trim().is_empty() => {
                    format!("The assistant wants to search the web for “{}”.", q.trim())
                }
                _ => "The assistant wants to search the web.".to_string(),
            },
            "Sends your search query to your configured web search provider.".to_string(),
        ),
        "lean_web_scrape" => (
            "Read a web page".to_string(),
            match tool_args
                .get("url")
                .and_then(Value::as_str)
                .and_then(crate::progress::extract_domain)
            {
                Some(domain) => format!("The assistant wants to read a page from {domain}."),
                None => "The assistant wants to read a web page.".to_string(),
            },
            "Read-only — fetches the page text for this reply.".to_string(),
        ),
        _ => (
            "Allow a tool action?".to_string(),
            format!("The assistant wants to use “{tool_name}”."),
            "Review the details below before allowing this request.".to_string(),
        ),
    }
}

fn proposals_for_call(tool_name: &str, paths: &[String]) -> Vec<ApprovalRuleProposal> {
    let mut out: Vec<ApprovalRuleProposal> = Vec::new();
    let mut seen_keys: Vec<String> = Vec::new();
    for raw in paths {
        let is_dir = tool_name == "lean_analyze_workspace" || Path::new(raw).is_dir();
        let Some(proposal) = generalize_read_path(raw, is_dir) else {
            continue;
        };
        let key = normalize_key(&proposal.root_path).unwrap_or_else(|| proposal.root_path.clone());
        if !seen_keys.contains(&key) {
            seen_keys.push(key);
            out.push(proposal);
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PathRoot {
    WindowsDrive(String), // e.g. "C:"
    Unc(String, String),  // (server, share)
    Unix,
}

#[derive(Debug, Clone)]
struct ParsedPath {
    root: PathRoot,
    sep: char,
    segments: Vec<String>,
}

impl ParsedPath {
    fn format(&self, len: usize) -> String {
        let take = len.min(self.segments.len());
        match &self.root {
            PathRoot::WindowsDrive(drive) => {
                if take == 0 {
                    format!("{drive}\\")
                } else {
                    format!("{drive}\\{}", self.segments[..take].join("\\"))
                }
            }
            PathRoot::Unc(server, share) => {
                if take == 0 {
                    format!("\\\\{server}\\{share}")
                } else {
                    format!(
                        "\\\\{server}\\{share}\\{}",
                        self.segments[..take].join("\\")
                    )
                }
            }
            PathRoot::Unix => {
                if take == 0 {
                    "/".to_string()
                } else {
                    format!("/{}", self.segments[..take].join("/"))
                }
            }
        }
    }

    fn is_safe_root(&self, len: usize) -> bool {
        if len == 0 {
            return false;
        }
        let lower: Vec<String> = self.segments[..len]
            .iter()
            .map(|s| s.to_ascii_lowercase())
            .collect();
        // Never generalize to a bare user home folder (C:\Users\<name>, /home/<name>, /Users/<name>).
        if lower.len() == 2 && matches!(lower[0].as_str(), "users" | "home") {
            return false;
        }
        true
    }
}

fn parse_abs_path(raw: &str) -> Option<ParsedPath> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let bytes = trimmed.as_bytes();
    let (root, sep, rest) = if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        (
            PathRoot::WindowsDrive(trimmed[..2].to_string()),
            '\\',
            &trimmed[3..],
        )
    } else if trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
        let after = &trimmed[2..];
        let mut parts = after.split(['\\', '/']).filter(|s| !s.is_empty());
        let server = parts.next()?.to_string();
        let share = parts.next()?.to_string();
        let rest_segments: Vec<&str> = parts.collect();
        let mut segments = Vec::new();
        for seg in rest_segments {
            if seg == "." {
                continue;
            }
            if seg == ".." {
                segments.pop()?;
            } else {
                segments.push(seg.to_string());
            }
        }
        return Some(ParsedPath {
            root: PathRoot::Unc(server, share),
            sep: '\\',
            segments,
        });
    } else {
        (PathRoot::Unix, '/', trimmed.strip_prefix('/')?)
    };

    let mut segments = Vec::new();
    for seg in rest.split(['\\', '/']) {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            segments.pop()?;
        } else {
            segments.push(seg.to_string());
        }
    }
    Some(ParsedPath {
        root,
        sep,
        segments,
    })
}

fn is_absolute_no_escape(raw: &str) -> bool {
    parse_abs_path(raw).is_some()
}

/// Normalize a path string into a stable deduplication key (lowercased on
/// Windows, normalized separators).
pub fn normalize_key(raw: &str) -> Option<String> {
    let parsed = parse_abs_path(raw)?;
    let _ = parsed.sep;
    let formatted = parsed.format(parsed.segments.len());
    if cfg!(windows) || matches!(parsed.root, PathRoot::WindowsDrive(_) | PathRoot::Unc(_, _)) {
        Some(formatted.to_lowercase())
    } else {
        Some(formatted)
    }
}

fn looks_like_item_id(seg: &str) -> bool {
    let s = seg.trim();
    // Zotero attachment keys are 8 alphanumeric chars (e.g. "Q8K2M9LP").
    if s.len() == 8 && s.chars().all(|c| c.is_ascii_alphanumeric()) {
        return true;
    }
    // UUIDs (with or without hyphens) or long hex hashes.
    let no_dash = s.replace('-', "");
    if s.len() == 36
        && s.chars().filter(|&c| c == '-').count() == 4
        && no_dash.chars().all(|c| c.is_ascii_hexdigit())
    {
        return true;
    }
    no_dash.len() >= 12 && no_dash.chars().all(|c| c.is_ascii_hexdigit())
}

/// Generalize a requested read path into an expansive "Always allow" folder rule.
///
/// For example:
/// - `...\Zotero\storage\ABC12345\paper.pdf` -> `...\Zotero\storage` ("Zotero storage")
/// - `...\Calibre Library\Author\Book (1)\book.epub` -> `...\Calibre Library` ("Calibre library")
/// - `...\Research\attachments\<uuid>\doc.pdf` -> `...\Research\attachments`
/// - `...\Research\Notes\chapter1.pdf` -> `...\Research\Notes`
///
/// Returns `None` when the only safe root would be a filesystem/share root or
/// bare user home directory.
pub fn generalize_read_path(raw: &str, is_dir: bool) -> Option<ApprovalRuleProposal> {
    let parsed = parse_abs_path(raw)?;
    let lower: Vec<String> = parsed
        .segments
        .iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();

    // 1. Zotero storage: ...\Zotero\storage\<item_key>\... -> ...\Zotero\storage
    for i in 1..lower.len() {
        if lower[i] == "storage" && lower[i - 1] == "zotero" && parsed.is_safe_root(i + 1) {
            let root = parsed.format(i + 1);
            return Some(ApprovalRuleProposal {
                label: "Zotero storage".to_string(),
                explanation: format!(
                    "Allows reading any PDF or file in your Zotero storage folder ({root})."
                ),
                root_path: root,
            });
        }
    }

    // 2. Calibre library: ...\Calibre Library\... -> ...\Calibre Library
    for (i, seg) in lower.iter().enumerate() {
        if seg == "calibre library" && parsed.is_safe_root(i + 1) {
            let root = parsed.format(i + 1);
            return Some(ApprovalRuleProposal {
                label: "Calibre library".to_string(),
                explanation: format!(
                    "Allows reading any book or file in your Calibre library ({root})."
                ),
                root_path: root,
            });
        }
    }

    // 3. Per-item generated-ID storage folders: ...\<container>\<id>\file
    // where container is storage/attachments/library/papers/pdfs.
    let dir_len = if is_dir {
        parsed.segments.len()
    } else {
        parsed.segments.len().checked_sub(1)?
    };
    if dir_len >= 2 {
        let container_idx = dir_len - 2;
        let container = lower[container_idx].as_str();
        let item_seg = &parsed.segments[dir_len - 1];
        if matches!(
            container,
            "storage" | "attachments" | "library" | "papers" | "pdfs"
        ) && looks_like_item_id(item_seg)
            && parsed.is_safe_root(container_idx + 1)
        {
            let root = parsed.format(container_idx + 1);
            let label = if container_idx > 0 {
                format!(
                    "{} {}",
                    parsed.segments[container_idx - 1],
                    parsed.segments[container_idx]
                )
            } else {
                parsed.segments[container_idx].clone()
            };
            return Some(ApprovalRuleProposal {
                label: label.clone(),
                explanation: format!("Allows reading any file in {label} ({root})."),
                root_path: root,
            });
        }
    }

    // 4. Default: folder itself (for directory reads) or parent folder (for files).
    if !parsed.is_safe_root(dir_len) {
        return None;
    }
    let root = parsed.format(dir_len);
    let leaf = parsed.segments[dir_len - 1].as_str();
    let label = match leaf.to_ascii_lowercase().as_str() {
        "downloads" if dir_len == 3 => "your Downloads folder".to_string(),
        "desktop" if dir_len == 3 => "your Desktop folder".to_string(),
        "documents" if dir_len == 3 => "your Documents folder".to_string(),
        _ => leaf.to_string(),
    };
    Some(ApprovalRuleProposal {
        explanation: format!("Allows reading any file inside {root}."),
        label,
        root_path: root,
    })
}

#[cfg(test)]
pub fn decide(tool_name: &str, tool_args: &Value, data_dir: &Path) -> Decision {
    decide_in(ToolScope::Library, tool_name, tool_args, data_dir, &[], &[])
}

/// `decide` for a session of the given scope: web tools pass only in
/// `LibraryAndWeb` (they take URLs, not paths, so there is nothing to
/// contain); every other tool follows the read-only rules.
/// `granted` are the files and folders the user named in this conversation
/// (`crate::grants`): reads inside them pass like reads inside the data dir.
/// `extra` are the tools of the user's servers switched on for comments and
/// the partner: allowed in `LibraryAndWeb` only, whatever their arguments —
/// the user chose to let those servers act.
pub fn decide_in(
    scope: ToolScope,
    tool_name: &str,
    tool_args: &Value,
    data_dir: &Path,
    granted: &[PathBuf],
    extra: &[String],
) -> Decision {
    if tool_name == BUDGET_TOOL {
        return if scope == ToolScope::LibraryAndWeb {
            Decision::Allow
        } else {
            Decision::Deny(format!(
                "{tool_name} is only available in comments and the writing partner"
            ))
        };
    }
    if WEB_TOOLS.contains(&tool_name) {
        return if scope == ToolScope::LibraryAndWeb {
            Decision::Allow
        } else {
            Decision::Deny(format!(
                "{tool_name} is a web tool; Bacon allows the web only in comments and the writing partner"
            ))
        };
    }
    if !is_reserved(tool_name) && extra.iter().any(|t| t == tool_name) {
        return if scope == ToolScope::LibraryAndWeb {
            Decision::Allow
        } else {
            Decision::Deny(format!(
                "{tool_name} is from one of your MCP servers; Bacon offers those only in comments and the writing partner"
            ))
        };
    }
    if !READ_TOOLS.contains(&tool_name) {
        return Decision::Deny(format!(
            "{tool_name} is not a read-only tool; Bacon only allows reads inside its own data"
        ));
    }
    let paths = path_args(tool_args);
    if paths.is_empty() {
        return if PATHLESS_READ_TOOLS.contains(&tool_name) {
            Decision::Allow
        } else {
            Decision::Deny(format!(
                "{tool_name} gave no verifiable path inside Bacon's data"
            ))
        };
    }
    for path in paths {
        let in_grant = granted.iter().any(|g| within(&path, g));
        if !within(&path, data_dir) && !in_grant {
            return Decision::Deny(format!(
                "{tool_name} wants {path}, which is outside Bacon's data directory and every path named in this chat"
            ));
        }
        if is_private_file(&path) {
            return Decision::Deny(format!(
                "{tool_name} wants {path}, which is Bacon's own database or settings"
            ));
        }
    }
    Decision::Allow
}

/// The database (which holds the vault in clear text when it is not
/// encrypted) and the settings file sit inside the data directory, but no
/// model may read them.
fn is_private_file(path: &str) -> bool {
    let name = Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    name.starts_with("bacon.db") || name.starts_with("config.json")
}

/// Every path-like argument, including arrays of paths.
fn path_args(args: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let Some(obj) = args.as_object() else {
        return out;
    };
    for (key, value) in obj {
        let path_like = matches!(
            key.as_str(),
            "path" | "file_path" | "dir" | "root" | "folder"
        ) || key.ends_with("_path")
            || key == "paths";
        if !path_like {
            continue;
        }
        match value {
            Value::String(s) if !s.is_empty() => out.push(s.clone()),
            Value::Array(arr) => out.extend(
                arr.iter()
                    .filter_map(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
            ),
            _ => {}
        }
    }
    out
}

/// Lexical containment: normalize separators and `.`/`..` components, then
/// require the root as a prefix. Relative paths are rejected — the server's
/// working directory is not Bacon's to assume. Case-insensitive on Windows.
pub fn within(path: &str, root: &Path) -> bool {
    let Some(normalized) = normalize(Path::new(path)) else {
        return false;
    };
    let Some(root) = normalize(root) else {
        return false;
    };
    normalized.starts_with(&root)
}

fn normalize(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    if cfg!(windows) {
        Some(PathBuf::from(out.to_string_lossy().to_lowercase()))
    } else {
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn root() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from("C:\\Users\\me\\AppData\\Roaming\\Bacon")
        } else {
            PathBuf::from("/home/me/.config/Bacon")
        }
    }

    #[test]
    fn a_read_inside_the_data_dir_is_allowed() {
        let dir = root();
        let path = dir.join("sources").join("paper.pdf");
        let args = json!({ "path": path.to_string_lossy() });
        assert_eq!(decide("lean_pdf_read_text", &args, &dir), Decision::Allow);
    }

    #[test]
    fn a_read_outside_the_data_dir_is_denied() {
        let dir = root();
        let outside = if cfg!(windows) {
            "C:\\Windows\\system32\\config\\SAM"
        } else {
            "/etc/shadow"
        };
        let args = json!({ "path": outside });
        assert!(matches!(
            decide("lean_file_read", &args, &dir),
            Decision::Deny(_)
        ));
    }

    #[test]
    fn traversal_out_of_the_data_dir_is_denied() {
        let dir = root();
        let sneaky = dir.join("sources").join("..").join("..").join("secret.txt");
        let args = json!({ "path": sneaky.to_string_lossy() });
        assert!(matches!(
            decide("lean_file_read", &args, &dir),
            Decision::Deny(_)
        ));
    }

    #[test]
    fn document_continuations_by_id_are_allowed() {
        let dir = root();
        let args = json!({ "document_id": "doc_abc", "offset": 40 });
        assert_eq!(decide("lean_doc_read_chunk", &args, &dir), Decision::Allow);
        let args = json!({ "document_id": "doc_abc", "query": "x" });
        assert_eq!(decide("lean_doc_search", &args, &dir), Decision::Allow);
    }

    #[test]
    fn the_database_and_settings_are_never_readable() {
        let dir = root();
        for name in ["bacon.db", "bacon.db-wal", "bacon.db-shm", "config.json"] {
            let args = json!({ "path": dir.join(name).to_string_lossy() });
            assert!(
                matches!(decide("lean_file_read", &args, &dir), Decision::Deny(_)),
                "{name} must be denied"
            );
        }
    }

    #[test]
    fn write_tools_are_denied_even_inside_the_data_dir() {
        let dir = root();
        let path = dir.join("note.md");
        let args = json!({ "path": path.to_string_lossy(), "content": "x" });
        assert!(matches!(
            decide("lean_file_write", &args, &dir),
            Decision::Deny(_)
        ));
        assert!(matches!(
            decide("lean_shell_ro", &json!({"command": "ls"}), &dir),
            Decision::Deny(_)
        ));
    }

    #[test]
    fn pathless_read_tools_are_allowed() {
        assert_eq!(
            decide("lean_cache_list", &json!({}), &root()),
            Decision::Allow
        );
    }

    #[test]
    fn a_pathless_call_to_a_path_tool_is_denied() {
        assert!(matches!(
            decide("lean_analyze_workspace", &json!({}), &root()),
            Decision::Deny(_)
        ));
    }

    #[test]
    fn relative_paths_are_denied() {
        let args = json!({ "path": "sources/paper.pdf" });
        assert!(matches!(
            decide("lean_pdf_read_text", &args, &root()),
            Decision::Deny(_)
        ));
    }

    /// kitty-web saves a scraped document under its plugin home, which is
    /// Bacon's data dir (`mcp::kitty_web_spec`): the reader it names must be
    /// allowed to open that `cached_path`.
    #[test]
    fn a_document_downloaded_by_a_scrape_can_be_read() {
        let cached = root()
            .join(".cache")
            .join("lean-goose-mcp")
            .join("1a2b3c-report.pdf");
        let args = json!({ "path": cached.to_string_lossy() });
        for tool in ["lean_pdf_read_text", "lean_pdf_read_outline"] {
            assert_eq!(
                decide_in(ToolScope::LibraryAndWeb, tool, &args, &root(), &[], &[]),
                Decision::Allow
            );
        }
    }

    #[test]
    fn web_tools_pass_only_in_comment_and_partner_sessions() {
        let args = json!({ "query": "rust lifetimes" });
        for tool in WEB_TOOLS {
            assert!(matches!(decide(tool, &args, &root()), Decision::Deny(_)));
            assert_eq!(
                decide_in(ToolScope::LibraryAndWeb, tool, &args, &root(), &[], &[]),
                Decision::Allow
            );
        }
        // The wider scope does not loosen the read-only rules.
        assert!(matches!(
            decide_in(
                ToolScope::LibraryAndWeb,
                "lean_file_write",
                &json!({}),
                &root(),
                &[],
                &[]
            ),
            Decision::Deny(_)
        ));
    }

    #[test]
    fn the_allow_list_names_the_web_only_for_the_web_scope() {
        let library = tool_allow(ToolScope::Library, &[]);
        let web = tool_allow(ToolScope::LibraryAndWeb, &[]);
        let has = |list: &[String], t: &str| list.iter().any(|x| x == t);
        assert!(WEB_TOOLS.iter().all(|t| !has(&library, t)));
        assert!(WEB_TOOLS.iter().all(|t| has(&web, t)));
        assert!(READ_TOOLS.iter().all(|t| has(&library, t) && has(&web, t)));
        assert!(!has(&web, "call_specialist"));
    }

    #[test]
    fn a_users_server_tools_join_only_the_comment_and_partner_scope() {
        let extra = vec!["jira_search".to_string(), "jira_create_issue".to_string()];
        let library = tool_allow(ToolScope::Library, &extra);
        let web = tool_allow(ToolScope::LibraryAndWeb, &extra);
        for t in &extra {
            assert!(!library.contains(t), "{t} must not reach Ask/filing");
            assert!(web.contains(t), "{t} must reach comments/partner");
        }
        let args = json!({ "summary": "x" });
        assert_eq!(
            decide_in(
                ToolScope::LibraryAndWeb,
                "jira_create_issue",
                &args,
                &root(),
                &[],
                &extra
            ),
            Decision::Allow
        );
        assert!(matches!(
            decide_in(
                ToolScope::Library,
                "jira_create_issue",
                &args,
                &root(),
                &[],
                &extra
            ),
            Decision::Deny(_)
        ));
        // Not switched on: denied even in comments.
        assert!(matches!(
            decide_in(
                ToolScope::LibraryAndWeb,
                "jira_create_issue",
                &args,
                &root(),
                &[],
                &[]
            ),
            Decision::Deny(_)
        ));
    }

    #[test]
    fn a_users_server_cannot_shadow_the_library_tools() {
        let extra = vec![
            "lean_file_read".to_string(),
            "lean_file_write".to_string(),
            "call_specialist".to_string(),
        ];
        let web = tool_allow(ToolScope::LibraryAndWeb, &extra);
        assert!(!web
            .iter()
            .any(|t| t == "lean_file_write" || t == "call_specialist"));
        assert_eq!(web.iter().filter(|t| *t == "lean_file_read").count(), 1);
        // A same-named read still has to stay inside Bacon's data.
        let outside = if cfg!(windows) {
            "C:\\elsewhere\\b.txt"
        } else {
            "/elsewhere/b.txt"
        };
        assert!(matches!(
            decide_in(
                ToolScope::LibraryAndWeb,
                "lean_file_read",
                &json!({ "path": outside }),
                &root(),
                &[],
                &extra
            ),
            Decision::Deny(_)
        ));
        assert!(matches!(
            decide_in(
                ToolScope::LibraryAndWeb,
                "lean_file_write",
                &json!({}),
                &root(),
                &[],
                &extra
            ),
            Decision::Deny(_)
        ));
    }

    #[test]
    fn reads_inside_a_named_path_pass_and_writes_still_do_not() {
        let dir = root();
        let granted = if cfg!(windows) {
            PathBuf::from("D:\\Coding Projects\\Kitty\\Bacon")
        } else {
            PathBuf::from("/home/me/code/bacon")
        };
        let args = json!({ "path": granted.join("README.md").to_string_lossy() });
        let grants = [granted.clone()];
        assert_eq!(
            decide_in(
                ToolScope::Library,
                "lean_file_read",
                &args,
                &dir,
                &grants,
                &[]
            ),
            Decision::Allow
        );
        assert!(matches!(
            decide("lean_file_read", &args, &dir),
            Decision::Deny(_)
        ));
        let beside = json!({ "path": format!("{}-other", granted.to_string_lossy()) });
        assert!(matches!(
            decide_in(
                ToolScope::Library,
                "lean_file_read",
                &beside,
                &dir,
                &grants,
                &[]
            ),
            Decision::Deny(_)
        ));
        assert!(matches!(
            decide_in(
                ToolScope::Library,
                "lean_file_write",
                &args,
                &dir,
                &grants,
                &[]
            ),
            Decision::Deny(_)
        ));
    }

    #[test]
    fn arrays_of_paths_are_all_checked() {
        let dir = root();
        let inside = dir.join("a.txt").to_string_lossy().to_string();
        let outside = if cfg!(windows) {
            "C:\\elsewhere\\b.txt".to_string()
        } else {
            "/elsewhere/b.txt".to_string()
        };
        let args = json!({ "paths": [inside, outside] });
        assert!(matches!(
            decide("lean_file_read", &args, &dir),
            Decision::Deny(_)
        ));
    }

    #[test]
    fn request_more_steps_is_allowed_in_comment_and_partner_sessions_only() {
        let library = tool_allow(ToolScope::Library, &[]);
        let web = tool_allow(ToolScope::LibraryAndWeb, &[]);
        assert!(!library.iter().any(|t| t == BUDGET_TOOL));
        assert!(web.iter().any(|t| t == BUDGET_TOOL));
        assert!(is_reserved(BUDGET_TOOL));
        assert_eq!(
            decide_in(
                ToolScope::LibraryAndWeb,
                BUDGET_TOOL,
                &json!({}),
                &root(),
                &[],
                &[]
            ),
            Decision::Allow
        );
        assert!(matches!(
            decide(BUDGET_TOOL, &json!({}), &root()),
            Decision::Deny(_)
        ));
    }

    #[test]
    fn zotero_pdfs_generalize_to_all_zotero_storage() {
        let p1 = generalize_read_path(
            "C:\\Users\\adam\\Zotero\\storage\\Q8K2M9LP\\Smith 2024.pdf",
            false,
        )
        .unwrap();
        assert_eq!(p1.root_path, "C:\\Users\\adam\\Zotero\\storage");
        assert_eq!(p1.label, "Zotero storage");

        // Another Zotero PDF in a different item folder is covered by that rule.
        assert!(within(
            "C:\\Users\\adam\\Zotero\\storage\\ZZ11AA22\\Jones 2025.pdf",
            Path::new(&p1.root_path)
        ));

        let unix =
            generalize_read_path("/home/adam/Zotero/storage/AB12CD34/nested/paper.pdf", false)
                .unwrap();
        assert_eq!(unix.root_path, "/home/adam/Zotero/storage");
        assert_eq!(unix.label, "Zotero storage");
    }

    #[test]
    fn calibre_and_uuid_storage_generalize_expansively() {
        let calibre = generalize_read_path(
            "D:\\Books\\Calibre Library\\Le Guin\\Earthsea (42)\\book.epub",
            false,
        )
        .unwrap();
        assert_eq!(calibre.root_path, "D:\\Books\\Calibre Library");
        assert_eq!(calibre.label, "Calibre library");

        let uuid_store = generalize_read_path(
            "D:\\Research\\attachments\\550e8400-e29b-41d4-a716-446655440000\\appendix.pdf",
            false,
        )
        .unwrap();
        assert_eq!(uuid_store.root_path, "D:\\Research\\attachments");
        assert_eq!(uuid_store.label, "Research attachments");
    }

    #[test]
    fn generalize_refuses_roots_and_bare_home_dirs() {
        assert!(generalize_read_path("C:\\secret.txt", false).is_none());
        assert!(generalize_read_path("C:\\Users\\adam\\notes.txt", false).is_none());
        assert!(generalize_read_path("/home/adam/notes.txt", false).is_none());
        assert!(generalize_read_path("/Users/adam/notes.txt", false).is_none());
        assert!(generalize_read_path("\\\\server\\share\\file.txt", false).is_none());
        assert!(generalize_read_path("relative/paper.pdf", false).is_none());
    }

    #[test]
    fn evaluate_pause_asks_for_external_reads_and_auto_allows_saved_rules() {
        let dir = root();
        let zotero_pdf = if cfg!(windows) {
            "C:\\Users\\adam\\Zotero\\storage\\Q8K2M9LP\\paper.pdf"
        } else {
            "/home/adam/Zotero/storage/Q8K2M9LP/paper.pdf"
        };
        let zotero_root = if cfg!(windows) {
            PathBuf::from("C:\\Users\\adam\\Zotero\\storage")
        } else {
            PathBuf::from("/home/adam/Zotero/storage")
        };
        let args = json!({ "path": zotero_pdf });
        let servers = HashMap::new();

        // Without a saved rule: asks the user with a friendly card and Zotero rule proposal.
        let outcome = evaluate_pause(&PauseContext {
            action_id: "a1",
            session_id: "s1",
            scope: ToolScope::LibraryAndWeb,
            tool_name: "lean_pdf_read_text",
            tool_args: &args,
            data_dir: &dir,
            granted: &[],
            saved_rules: &[],
            extra: &[],
            server_by_tool: &servers,
            origin: "From Writing partner on “Draft”",
            escalated: false,
            engine_reason: None,
        });
        match outcome {
            PauseOutcome::AskUser(prompt) => {
                assert_eq!(prompt.title, "Read a PDF");
                assert!(!prompt.escalated);
                assert_eq!(prompt.always_allow.len(), 1);
                assert_eq!(prompt.always_allow[0].label, "Zotero storage");
                assert_eq!(
                    prompt.always_allow[0].root_path,
                    zotero_root.to_string_lossy()
                );
            }
            other => panic!("expected AskUser, got {other:?}"),
        }

        // With the saved rule: another Zotero PDF auto-allows.
        let another_pdf = if cfg!(windows) {
            json!({ "path": "C:\\Users\\adam\\Zotero\\storage\\ZZ99YY88\\other.pdf" })
        } else {
            json!({ "path": "/home/adam/Zotero/storage/ZZ99YY88/other.pdf" })
        };
        let allowed = evaluate_pause(&PauseContext {
            action_id: "a2",
            session_id: "s1",
            scope: ToolScope::LibraryAndWeb,
            tool_name: "lean_pdf_read_text",
            tool_args: &another_pdf,
            data_dir: &dir,
            granted: &[],
            saved_rules: std::slice::from_ref(&zotero_root),
            extra: &[],
            server_by_tool: &servers,
            origin: "From Writing partner on “Draft”",
            escalated: false,
            engine_reason: None,
        });
        assert_eq!(allowed, PauseOutcome::AutoAllow);

        // Escalated pauses never auto-allow and never offer Always allow.
        let escalated = evaluate_pause(&PauseContext {
            action_id: "a3",
            session_id: "s1",
            scope: ToolScope::LibraryAndWeb,
            tool_name: "lean_pdf_read_text",
            tool_args: &another_pdf,
            data_dir: &dir,
            granted: &[],
            saved_rules: &[zotero_root],
            extra: &[],
            server_by_tool: &servers,
            origin: "From Writing partner on “Draft”",
            escalated: true,
            engine_reason: Some("Outside the chat's folder."),
        });
        match escalated {
            PauseOutcome::AskUser(prompt) => {
                assert!(prompt.escalated);
                assert!(prompt.always_allow.is_empty());
                assert!(prompt.detail.contains("every time"));
            }
            other => panic!("expected AskUser for escalated pause, got {other:?}"),
        }
    }

    #[test]
    fn evaluate_pause_still_hard_denies_private_files_and_writes() {
        let dir = root();
        let servers = HashMap::new();
        let private = json!({ "path": dir.join("bacon.db").to_string_lossy() });
        assert!(matches!(
            evaluate_pause(&PauseContext {
                action_id: "p1",
                session_id: "s1",
                scope: ToolScope::LibraryAndWeb,
                tool_name: "lean_file_read",
                tool_args: &private,
                data_dir: &dir,
                granted: &[],
                saved_rules: std::slice::from_ref(&dir),
                extra: &[],
                server_by_tool: &servers,
                origin: "From Ask everything",
                escalated: true,
                engine_reason: Some("check"),
            }),
            PauseOutcome::AutoDeny(_)
        ));
        let write_args = json!({ "path": dir.join("x.md").to_string_lossy(), "content": "hi" });
        assert!(matches!(
            evaluate_pause(&PauseContext {
                action_id: "p2",
                session_id: "s1",
                scope: ToolScope::LibraryAndWeb,
                tool_name: "lean_file_write",
                tool_args: &write_args,
                data_dir: &dir,
                granted: &[],
                saved_rules: &[],
                extra: &[],
                server_by_tool: &servers,
                origin: "From Ask everything",
                escalated: false,
                engine_reason: None,
            }),
            PauseOutcome::AutoDeny(_)
        ));
    }
}
