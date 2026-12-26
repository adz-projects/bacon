//! Bacon's read-only approval gate (spec v1 policy: deny anything that is
//! not a read of what the chat may see).
//!
//! The engine pauses a turn on any tool call that needs approval and reports
//! it on the app event stream; Bacon must answer or the turn stalls. The
//! gate answers every pause automatically: read-only tools whose paths are
//! verifiably ones the chat may read are allowed, everything else is denied
//! with a reason the UI can show. Bacon's data dir holds the database, its
//! backups, the settings and what every chat downloaded, so being inside it is
//! not enough: only the places in `may_read_data` can be read.
//!
//! Web tools (`kitty-web`) are the one exception to "reads inside Bacon's
//! data": they are allowed only in comment threads and partner mode
//! (`ToolScope::LibraryAndWeb`), never in Ask, folder chat, filing or vision.
//! The same scope is pinned on every session as the engine's `tool_allow`
//! (`tool_allow`), so a session outside it is never even offered them.
//!
//! Bacon's own library tools (`LIBRARY_TOOLS`, served by `bacon-mcp`) let the
//! model search and read the library itself. They join Ask everything
//! (`ToolScope::LibrarySearch`), comment threads and partner mode. Folder chat
//! (`ToolScope::Folder`) has the ones that can be held to its folder
//! (`FOLDER_TOOLS`), and each call is checked against it (`FolderReach`). The
//! tools that create or append notes are never offered to Bacon's own chats.
//!
//! The user's own MCP servers follow the same rule as the web: a server switched on for
//! "comments and the writing partner" in Settings → MCP servers adds its tools
//! to that scope only (`extra` below), and they pass the gate there and
//! nowhere else. Its tools may not reuse a kitty-tools/kitty-web name
//! (`is_reserved`), so they can never slip past the read-only rules.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

/// kitty-tools' read surface. Anything not listed is denied, including the
/// shell tool and every tool that writes. Every name here must be one the
/// bundled server offers (`the_lists_name_only_tools_the_bundled_servers_offer`):
/// a stale one is a tool the model is promised and never given.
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
    "lean_file_search",
    "lean_read_image",
    "lean_analyze_workspace",
    "lean_cache_list",
];

/// Reads the contents of every file under the folder it is given, so the
/// folder itself is judged, not only its name (`decide_in`).
const FOLDER_SEARCH: &str = "lean_file_search";

/// Read tools that need no path argument: they operate on the plugin home,
/// which Bacon scopes to its own data dir via `KITTY_PLUGIN_HOME`.
///
/// The `lean_doc_*` continuation tools address a document already in that
/// cache by `document_id` — and only a read that passed this gate can have
/// put it there.
const PATHLESS_READ_TOOLS: &[&str] = &["lean_doc_read_chunk", "lean_doc_search", "lean_cache_list"];

/// kitty-web's tools: web search, its result paging, finding a document by
/// its title, and page scraping (reading only: a scrape that names a file to
/// save to is refused).
pub const WEB_TOOLS: &[&str] = &[
    "lean_web_search",
    "lean_web_search_read_chunk",
    "lean_web_find_document",
    "lean_web_scrape",
];

/// bacon-mcp's read tools: search the library and read what it holds. The
/// vault is invisible to that server. Its two writing tools
/// (`bacon_create_note`, `bacon_append_note`) are for other apps only.
pub const LIBRARY_TOOLS: &[&str] = &[
    "bacon_search",
    "bacon_read_note",
    "bacon_read_passage",
    "bacon_list_folders",
    "bacon_list_genres",
    "bacon_list_subjects",
    "bacon_list_tags",
];

/// Those a folder chat has. The lists cover the whole library, so it does
/// without them; its library map shows what its folder holds.
pub const FOLDER_TOOLS: &[&str] = &["bacon_search", "bacon_read_note", "bacon_read_passage"];

/// The engine's task plan: the steps of a long request, kept by the engine
/// and given back to the model. It writes only the chat's own plan.
pub const PLAN_TOOL: &str = "plan";

/// The engine's synthetic step-budget extension tool: lets long partner and
/// comment turns request another batch of steps instead of stopping at the
/// 20-step checkpoint.
pub const BUDGET_TOOL: &str = "request_more_steps";

/// Names a user's server may not contribute: everything kitty-tools and
/// kitty-web offer (`lean_*`), everything bacon-mcp offers (`bacon_*`, its
/// writing tools included), and the engine's own delegation, step-budget and
/// plan tools. A server advertising one of these is not given it — the
/// read-only rules for the library tools must not be bypassed by a same-named
/// tool elsewhere.
pub fn is_reserved(tool_name: &str) -> bool {
    tool_name.starts_with("lean_")
        || tool_name.starts_with("bacon_")
        || ["call_specialist", BUDGET_TOOL, PLAN_TOOL].contains(&tool_name)
}

/// Which tools a session may use. Every model turn names its scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolScope {
    /// The read-only file tools only: filing, vision, titles, the style sheet.
    Library,
    /// Those plus searching the library, both held to one folder and its
    /// subfolders: folder chat and compile.
    Folder,
    /// The file tools plus searching the whole library: Ask everything.
    LibrarySearch,
    /// Those plus the web and task plans: comment threads and partner mode.
    LibraryAndWeb,
}

impl ToolScope {
    /// The library tools a session of this scope is offered.
    fn library_tools(self) -> &'static [&'static str] {
        match self {
            ToolScope::Library => &[],
            ToolScope::Folder => FOLDER_TOOLS,
            ToolScope::LibrarySearch | ToolScope::LibraryAndWeb => LIBRARY_TOOLS,
        }
    }
}

/// What a folder chat covers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderReach {
    /// The folder the chat was opened on.
    pub id: String,
    /// It and its subfolders.
    pub folders: HashSet<String>,
    /// The ids of the notes and sources in them.
    pub items: HashSet<String>,
}

/// Which chat is asking, and where it may read inside Bacon's own folder.
#[derive(Debug, Clone, Copy)]
pub struct Reach<'a> {
    pub data_dir: &'a Path,
    pub session_id: &'a str,
    /// A folder chat's folder. `None` in every other chat, and in a folder
    /// chat whose folder could not be read, which then reaches nothing.
    pub folder: Option<&'a FolderReach>,
}

/// The engine `tool_allow` list for a scope (session metadata). An explicit
/// list, never "unrestricted": anything not named here is neither offered
/// nor dispatched, specialists included. `extra` are the tools of the user's
/// servers switched on for comments and the partner; they join the
/// `LibraryAndWeb` scope only.
pub fn tool_allow(scope: ToolScope, extra: &[String]) -> Vec<String> {
    let mut tools: Vec<String> = READ_TOOLS.iter().map(|t| t.to_string()).collect();
    tools.extend(scope.library_tools().iter().map(|t| t.to_string()));
    if scope == ToolScope::LibraryAndWeb {
        tools.extend(WEB_TOOLS.iter().map(|t| t.to_string()));
        tools.push(BUDGET_TOOL.to_string());
        tools.push(PLAN_TOOL.to_string());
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
    pub folder: Option<&'a FolderReach>,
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
/// - Bacon's own files (`bacon.db*`, `config.json*`, and anything in its data
///   dir that `may_read_data` does not name) are always hard-denied.
/// - Escalated pauses (API v3) are never auto-approved and never offer
///   "Always allow".
/// - Reads the chat may make in Bacon's data dir, session grants, or saved
///   approval rules auto-allow.
/// - Reads of valid absolute paths outside those roots ask the user with a
///   friendly card and expansive "Always allow" folder rule proposals.
/// - Non-read tools, out-of-scope tools, and unverified/relative paths are
///   hard-denied.
pub fn evaluate_pause(ctx: &PauseContext<'_>) -> PauseOutcome {
    let paths = path_args(ctx.tool_args);
    let reach = Reach {
        data_dir: ctx.data_dir,
        session_id: ctx.session_id,
        folder: ctx.folder,
    };
    let mut all_grants: Vec<PathBuf> =
        Vec::with_capacity(ctx.granted.len() + ctx.saved_rules.len());
    all_grants.extend_from_slice(ctx.granted);
    all_grants.extend_from_slice(ctx.saved_rules);
    if READ_TOOLS.contains(&ctx.tool_name) {
        let private = paths
            .iter()
            .find_map(|p| off_limits(ctx.scope, ctx.tool_name, p, &reach, &all_grants));
        if let Some(reason) = private {
            return PauseOutcome::AutoDeny(reason.to_string());
        }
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

    match decide_in(
        ctx.scope,
        ctx.tool_name,
        ctx.tool_args,
        &reach,
        &all_grants,
        ctx.extra,
    ) {
        Decision::Allow => PauseOutcome::AutoAllow,
        Decision::Deny(reason) => {
            let can_ask_read = READ_TOOLS.contains(&ctx.tool_name)
                && !paths.is_empty()
                && paths.iter().all(|p| is_absolute_no_escape(p));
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
        FOLDER_SEARCH => (
            "Search inside a folder".to_string(),
            match tool_args.get("pattern").and_then(Value::as_str) {
                Some(p) if !p.trim().is_empty() => format!(
                    "The assistant wants to look for “{}” in the files in {subject}.",
                    p.trim()
                ),
                _ => format!("The assistant wants to search the files in {subject}."),
            },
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
        let is_dir = tool_name == "lean_analyze_workspace"
            || (tool_name == FOLDER_SEARCH && Path::new(raw).extension().is_none())
            || Path::new(raw).is_dir();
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
    decide_in(
        ToolScope::Library,
        tool_name,
        tool_args,
        &Reach {
            data_dir,
            session_id: "s1",
            folder: None,
        },
        &[],
        &[],
    )
}

/// `decide` for a session of the given scope: web tools pass only in
/// `LibraryAndWeb` (they take URLs, not paths, so there is nothing to
/// contain), the library tools in a folder chat only for its own folder, and
/// every other tool follows the read-only rules.
/// `granted` are the files and folders the user named in this conversation
/// (`crate::grants`): reads inside them pass too.
/// `extra` are the tools of the user's servers switched on for comments and
/// the partner: allowed in `LibraryAndWeb` only, whatever their arguments —
/// the user chose to let those servers act.
pub fn decide_in(
    scope: ToolScope,
    tool_name: &str,
    tool_args: &Value,
    reach: &Reach<'_>,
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
        if scope != ToolScope::LibraryAndWeb {
            return Decision::Deny(format!(
                "{tool_name} is a web tool; Bacon allows the web only in comments and the writing partner"
            ));
        }
        // A scrape saves to disk when it is given a path. Leaving it out loses
        // nothing: a document is kept in the cache and its reply says where.
        return if path_args(tool_args).is_empty() {
            Decision::Allow
        } else {
            Decision::Deny(format!(
                "{tool_name} may read the web but not save files here; call it again without path"
            ))
        };
    }
    if LIBRARY_TOOLS.contains(&tool_name) {
        return if !scope.library_tools().contains(&tool_name) {
            Decision::Deny(format!(
                "{tool_name} covers the whole library, which this chat may not search"
            ))
        } else if scope == ToolScope::Folder {
            decide_in_folder(tool_name, tool_args, reach.folder)
        } else {
            Decision::Allow
        };
    }
    if tool_name == PLAN_TOOL {
        return if scope == ToolScope::LibraryAndWeb {
            Decision::Allow
        } else {
            Decision::Deny(format!(
                "{tool_name} is only available in comments and the writing partner"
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
        if let Some(reason) = off_limits(scope, tool_name, &path, reach, granted) {
            return Decision::Deny(format!("{tool_name} wants {path}. {reason}"));
        }
        if !within(&path, reach.data_dir) && !granted.iter().any(|g| within(&path, g)) {
            return Decision::Deny(format!(
                "{tool_name} wants {path}, which is outside Bacon's data directory and every path named in this chat"
            ));
        }
    }
    Decision::Allow
}

/// A library tool in a folder chat: only what is in the folder or below it.
/// The refusals are for the model, so they say what to do instead.
fn decide_in_folder(tool_name: &str, args: &Value, folder: Option<&FolderReach>) -> Decision {
    let Some(folder) = folder else {
        return Decision::Deny("Bacon could not tell which folder this chat covers".to_string());
    };
    let arg = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or("");
    let inside = match tool_name {
        "bacon_search" => {
            return if folder.folders.contains(arg("folder_id")) {
                Decision::Allow
            } else {
                Decision::Deny(format!(
                    "This chat covers one folder. Call bacon_search again with folder_id \"{}\".",
                    folder.id
                ))
            };
        }
        "bacon_read_note" => folder.items.contains(arg("note_id")),
        "bacon_read_passage" => {
            passage_item(arg("chunk_id")).is_some_and(|id| folder.items.contains(id))
        }
        _ => false,
    };
    if inside {
        Decision::Allow
    } else {
        Decision::Deny(
            "That is not in the folder this chat covers. Use the ids in the library map."
                .to_string(),
        )
    }
}

/// The note or source a passage id (`note:{id}:{n}`, `source:{id}:{n}`)
/// belongs to.
fn passage_item(chunk_id: &str) -> Option<&str> {
    let rest = chunk_id
        .strip_prefix("note:")
        .or_else(|| chunk_id.strip_prefix("source:"))?;
    let (id, n) = rest.rsplit_once(':')?;
    n.bytes().all(|b| b.is_ascii_digit()).then_some(id)
}

/// The database (which holds the vault in clear text when it is not
/// encrypted) and the settings file, wherever they are: no model may read
/// them.
fn is_private_file(path: &str) -> bool {
    let name = Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    name.starts_with("bacon.db") || name.starts_with("config.json")
}

/// Why a read of `path` is refused whatever the user allowed elsewhere, or
/// `None` when it is not one of Bacon's own files this chat has no business in.
fn off_limits(
    scope: ToolScope,
    tool_name: &str,
    path: &str,
    reach: &Reach<'_>,
    granted: &[PathBuf],
) -> Option<&'static str> {
    if is_private_file(path) {
        return Some("Bacon keeps its own database and settings off limits to AI tools.");
    }
    if within(path, reach.data_dir) {
        if may_read_data(scope, path, reach, granted) {
            return None;
        }
        return Some(if scope == ToolScope::Folder {
            "This chat reads only the documents in its own folder."
        } else {
            "Bacon keeps its own files, and those of other chats, off limits to AI tools."
        });
    }
    // A search reads every file below its folder, and one around the data dir
    // (a named `AppData`, a drive) reaches all of it.
    (tool_name == FOLDER_SEARCH && within(&reach.data_dir.to_string_lossy(), Path::new(path)))
        .then_some("Bacon keeps its own files off limits to AI tools; search a narrower folder.")
}

/// The folders of Bacon's data a user may open to a chat by naming them.
/// Never the database's backups or what other chats downloaded.
const NAMEABLE: &[&str] = &["sources", "images", "logs"];

/// Whether a chat may read `path`, which is inside Bacon's data dir. A list of
/// what is open, not of what is closed, so a folder Bacon adds later starts
/// closed:
/// - the kept originals of imported documents, in a folder chat only those of
///   its own folder;
/// - what this chat itself downloaded (`{plugin home}/.cache/kitty-chats/{chat}`,
///   where the engine has kitty-web save it);
/// - `NAMEABLE` folders and files the user named here.
fn may_read_data(scope: ToolScope, path: &str, reach: &Reach<'_>, granted: &[PathBuf]) -> bool {
    let sources = reach.data_dir.join("sources");
    if within(path, &sources) {
        let open = match (scope, reach.folder) {
            (ToolScope::Folder, None) => false,
            (ToolScope::Folder, Some(folder)) => kept_for(path, &sources)
                .is_some_and(|name| folder.items.iter().any(|id| is_original_of(&name, id))),
            _ => true,
        };
        if open {
            return true;
        }
    }
    let plain = !reach.session_id.is_empty()
        && reach
            .session_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if plain {
        let own = reach
            .data_dir
            .join(".cache")
            .join("kitty-chats")
            .join(reach.session_id);
        if within(path, &own) {
            return true;
        }
    }
    NAMEABLE
        .iter()
        .any(|d| within(path, &reach.data_dir.join(d)))
        && granted
            .iter()
            .any(|g| within(&g.to_string_lossy(), reach.data_dir) && within(path, g))
}

/// The name directly under `sources` that `path` is or is inside of; `None`
/// for the folder itself.
fn kept_for(path: &str, sources: &Path) -> Option<String> {
    let path = normalize(Path::new(path))?;
    let rest = path.strip_prefix(normalize(sources)?).ok()?;
    let name = rest.components().next()?;
    Some(name.as_os_str().to_string_lossy().into_owned())
}

/// Originals are kept as `{source id}_{file name}`
/// (`commands::sources::kept_original`). `name` comes from `normalize`, which
/// lowercases on Windows.
fn is_original_of(name: &str, id: &str) -> bool {
    let prefix = format!("{id}_");
    if cfg!(windows) {
        name.starts_with(&prefix.to_lowercase())
    } else {
        name.starts_with(&prefix)
    }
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

    /// A chat that is not a folder chat, on `data_dir`.
    fn at(data_dir: &Path) -> Reach<'_> {
        Reach {
            data_dir,
            session_id: "s1",
            folder: None,
        }
    }

    #[test]
    fn a_kept_original_can_be_read() {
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
    fn a_folder_search_never_reaches_the_database_or_settings() {
        let dir = root();
        let search = |path: &Path, grants: &[PathBuf]| {
            decide_in(
                ToolScope::LibraryAndWeb,
                "lean_file_search",
                &json!({ "pattern": "password", "path": path.to_string_lossy() }),
                &at(&dir),
                grants,
                &[],
            )
        };
        assert_eq!(search(&dir.join("sources"), &[]), Decision::Allow);
        for private in ["", "backups", "logs", "bacon.db"] {
            assert!(
                matches!(search(&dir.join(private), &[]), Decision::Deny(_)),
                "{private:?} must be denied"
            );
        }
        // Naming a folder around Bacon's data does not open it either.
        let around = dir.parent().unwrap().to_path_buf();
        assert!(matches!(
            search(&around, std::slice::from_ref(&around)),
            Decision::Deny(_)
        ));
        let elsewhere = if cfg!(windows) {
            PathBuf::from("D:\\Thesis")
        } else {
            PathBuf::from("/home/me/thesis")
        };
        assert_eq!(
            search(&elsewhere, std::slice::from_ref(&elsewhere)),
            Decision::Allow
        );
        // No folder means the session's own, which is Bacon's data.
        assert!(matches!(
            decide("lean_file_search", &json!({ "pattern": "x" }), &dir),
            Decision::Deny(_)
        ));
    }

    #[test]
    fn a_scrape_may_not_save_a_file() {
        let inside = root().join("config.json");
        for args in [
            json!({ "url": "https://example.org", "path": inside.to_string_lossy() }),
            json!({ "urls": ["https://example.org"], "path": "work/sources" }),
        ] {
            assert!(matches!(
                decide_in(
                    ToolScope::LibraryAndWeb,
                    "lean_web_scrape",
                    &args,
                    &at(&root()),
                    &[],
                    &[]
                ),
                Decision::Deny(_)
            ));
        }
        // An empty path is no path.
        assert_eq!(
            decide_in(
                ToolScope::LibraryAndWeb,
                "lean_web_scrape",
                &json!({ "url": "https://example.org", "path": "" }),
                &at(&root()),
                &[],
                &[]
            ),
            Decision::Allow
        );
    }

    #[test]
    fn library_search_is_for_ask_comments_and_the_partner() {
        let args = json!({ "query": "tides" });
        for tool in LIBRARY_TOOLS {
            for (scope, ok) in [
                (ToolScope::Library, false),
                (ToolScope::Folder, false),
                (ToolScope::LibrarySearch, true),
                (ToolScope::LibraryAndWeb, true),
            ] {
                // A folder chat has some, held to its folder (below).
                if scope == ToolScope::Folder && FOLDER_TOOLS.contains(tool) {
                    continue;
                }
                assert_eq!(tool_allow(scope, &[]).iter().any(|t| t == tool), ok);
                let decision = decide_in(scope, tool, &args, &at(&root()), &[], &[]);
                assert_eq!(decision == Decision::Allow, ok, "{tool} in {scope:?}");
            }
        }
        // Ask everything searches the library and still never the web.
        let ask = tool_allow(ToolScope::LibrarySearch, &["jira_search".to_string()]);
        assert!(!ask
            .iter()
            .any(|t| WEB_TOOLS.contains(&t.as_str()) || t == PLAN_TOOL || t == "jira_search"));
    }

    #[test]
    fn no_chat_may_write_notes_through_the_library_server() {
        // Not even when one of the user's servers offers the same names.
        let extra = [
            "bacon_create_note".to_string(),
            "bacon_append_note".to_string(),
            "plan".to_string(),
        ];
        for scope in [
            ToolScope::Library,
            ToolScope::LibrarySearch,
            ToolScope::LibraryAndWeb,
        ] {
            let allowed = tool_allow(scope, &extra);
            for tool in &extra[..2] {
                assert!(!allowed.contains(tool), "{tool} in {scope:?}");
                assert!(matches!(
                    decide_in(scope, tool, &json!({}), &at(&root()), &[], &extra),
                    Decision::Deny(_)
                ));
            }
        }
        let web = tool_allow(ToolScope::LibraryAndWeb, &extra);
        assert_eq!(web.iter().filter(|t| *t == "plan").count(), 1);
    }

    /// The tools a bundled MCP server answers `tools/list` with, by name.
    #[cfg(windows)]
    fn offered(server: &str) -> Option<HashMap<String, Value>> {
        use std::io::{BufRead, BufReader, Write};
        use std::process::{Command, Stdio};
        let exe = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("binaries")
            .join(format!("{server}-x86_64-pc-windows-msvc.exe"));
        if !exe.exists() {
            eprintln!("skipped: {} is not fetched", exe.display());
            return None;
        }
        let home = std::env::temp_dir().join(format!("bacon-tools-{server}"));
        std::fs::create_dir_all(&home).unwrap();
        let mut child = Command::new(&exe)
            .env("KITTY_PLUGIN_HOME", &home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        for message in [
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                "protocolVersion": "2024-11-05", "capabilities": {},
                "clientInfo": {"name": "bacon-test", "version": "0"}}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        ] {
            writeln!(input, "{message}").unwrap();
        }
        let answer = lines.by_ref().map_while(Result::ok).find_map(|line| {
            let v: Value = serde_json::from_str(&line).ok()?;
            (v["id"] == 2).then_some(v)
        });
        let _ = child.kill();
        let _ = child.wait();
        let answer = answer.expect("the server answers tools/list");
        Some(
            answer["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| (t["name"].as_str().unwrap().to_string(), t.clone()))
                .collect(),
        )
    }

    /// The lists are promises to the model, so they are checked against the
    /// servers Bacon ships, not against a copy of their names. Skipped when the
    /// binaries have not been fetched (`scripts/fetch-binaries.ps1`).
    #[test]
    #[cfg(windows)]
    fn the_lists_name_only_tools_the_bundled_servers_offer() {
        for (server, listed) in [
            ("kitty-tools", READ_TOOLS),
            ("kitty-web", WEB_TOOLS),
            ("bacon-mcp", LIBRARY_TOOLS),
            ("bacon-mcp", FOLDER_TOOLS),
        ] {
            let Some(offered) = offered(server) else {
                continue;
            };
            for tool in listed {
                assert!(
                    offered.contains_key(*tool),
                    "{tool} is allowed but {server} does not offer it: {:?}",
                    offered.keys()
                );
            }
        }
        // Every web tool there is, is one Bacon has judged.
        if let Some(offered) = offered("kitty-web") {
            assert_eq!(offered.len(), WEB_TOOLS.len(), "{:?}", offered.keys());
        }
        // A folder chat's searches are held to its folder by this argument.
        if let Some(offered) = offered("bacon-mcp") {
            let search = &offered["bacon_search"]["inputSchema"]["properties"];
            assert!(search["folder_id"].is_object(), "{search}");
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
        let cache = root().join(".cache");
        let read = |path: PathBuf| {
            decide_in(
                ToolScope::LibraryAndWeb,
                "lean_pdf_read_text",
                &json!({ "path": path.to_string_lossy() }),
                &at(&root()),
                &[],
                &[],
            )
        };
        let of = |chat: &str| {
            cache
                .join("kitty-chats")
                .join(chat)
                .join("downloads")
                .join("1a2b3c-report.pdf")
        };
        assert_eq!(read(of("s1")), Decision::Allow);
        // Not one another chat downloaded or read, however it learned of it.
        for path in [
            of("s2"),
            of("s12"),
            of("s1")
                .join("..")
                .join("..")
                .join("..")
                .join("s2")
                .join("x.pdf"),
            cache.join("lean-goose-mcp").join("old.pdf"),
            cache
                .join("lean-goose-mcp")
                .join("documents")
                .join("doc-0123456789abcdef.json"),
        ] {
            assert!(
                matches!(read(path.clone()), Decision::Deny(_)),
                "{path:?} must be denied"
            );
        }
    }

    #[test]
    fn only_named_places_in_the_data_dir_are_open() {
        let dir = root();
        let everywhere = [dir.clone(), dir.parent().unwrap().to_path_buf()];
        for scope in [
            ToolScope::Library,
            ToolScope::Folder,
            ToolScope::LibrarySearch,
            ToolScope::LibraryAndWeb,
        ] {
            for closed in [
                "backups/bacon-20261225-101500-schema23.db",
                ".cache/lean-goose-mcp/documents/doc-0123456789abcdef.json",
                "personal-dictionary.txt",
                "something-new/file.txt",
            ] {
                let args = json!({ "path": dir.join(closed).to_string_lossy() });
                // Naming Bacon's folder, or one around it, does not open them.
                for grants in [&[][..], &everywhere[..]] {
                    assert!(
                        matches!(
                            decide_in(scope, "lean_file_read", &args, &at(&dir), grants, &[]),
                            Decision::Deny(_)
                        ),
                        "{closed} in {scope:?}"
                    );
                }
            }
            // A log the user points at can be read; unnamed, it cannot.
            let log = dir.join("logs").join("bacon.log");
            let args = json!({ "path": log.to_string_lossy() });
            let read = |grants: &[PathBuf]| {
                decide_in(scope, "lean_file_read", &args, &at(&dir), grants, &[])
            };
            assert!(matches!(read(&[]), Decision::Deny(_)));
            assert_eq!(read(std::slice::from_ref(&log)), Decision::Allow);
        }
    }

    fn a_folder() -> FolderReach {
        FolderReach {
            id: "folder_a".into(),
            folders: ["folder_a", "folder_b"].map(String::from).into(),
            items: ["note_1", "source_1"].map(String::from).into(),
        }
    }

    #[test]
    fn a_folder_chat_reads_only_its_own_folders_originals() {
        let dir = root();
        let folder = a_folder();
        let read = |tool: &str, name: &str, folder: Option<&FolderReach>, grants: &[PathBuf]| {
            decide_in(
                ToolScope::Folder,
                tool,
                &json!({ "pattern": "x", "path": dir.join("sources").join(name).to_string_lossy() }),
                &Reach {
                    data_dir: &dir,
                    session_id: "s1",
                    folder,
                },
                grants,
                &[],
            )
        };
        let own = Some(&folder);
        assert_eq!(
            read("lean_pdf_read_text", "source_1_Paper.pdf", own, &[]),
            Decision::Allow
        );
        for elsewhere in ["source_2_Other.pdf", "source_11_Other.pdf", "Paper.pdf", ""] {
            for tool in [
                "lean_pdf_read_text",
                "lean_file_search",
                "lean_analyze_workspace",
            ] {
                assert!(
                    matches!(read(tool, elsewhere, own, &[]), Decision::Deny(_)),
                    "{tool} on {elsewhere:?}"
                );
            }
        }
        // A folder that could not be read opens nothing.
        assert!(matches!(
            read("lean_pdf_read_text", "source_1_Paper.pdf", None, &[]),
            Decision::Deny(_)
        ));
        // The user may still name one.
        let named = dir.join("sources").join("source_2_Other.pdf");
        assert_eq!(
            read("lean_pdf_read_text", "source_2_Other.pdf", own, &[named]),
            Decision::Allow
        );
    }

    #[test]
    fn a_folder_chat_searches_only_its_own_folder() {
        let folder = a_folder();
        let dir = root();
        let call = |tool: &str, args: Value, folder: Option<&FolderReach>| {
            decide_in(
                ToolScope::Folder,
                tool,
                &args,
                &Reach {
                    data_dir: &dir,
                    session_id: "s1",
                    folder,
                },
                &[],
                &[],
            )
        };
        for (tool, args) in [
            (
                "bacon_search",
                json!({ "query": "x", "folder_id": "folder_a" }),
            ),
            (
                "bacon_search",
                json!({ "query": "x", "folder_id": "folder_b" }),
            ),
            ("bacon_read_note", json!({ "note_id": "note_1" })),
            ("bacon_read_passage", json!({ "chunk_id": "note:note_1:0" })),
            (
                "bacon_read_passage",
                json!({ "chunk_id": "source:source_1:12" }),
            ),
        ] {
            assert_eq!(
                call(tool, args.clone(), Some(&folder)),
                Decision::Allow,
                "{tool} {args}"
            );
            assert!(matches!(call(tool, args, None), Decision::Deny(_)));
        }
        for (tool, args) in [
            ("bacon_search", json!({ "query": "x" })),
            (
                "bacon_search",
                json!({ "query": "x", "folder_id": "folder_c" }),
            ),
            (
                "bacon_search",
                json!({ "query": "x", "folder_id": ["folder_a"] }),
            ),
            ("bacon_read_note", json!({ "note_id": "note_2" })),
            ("bacon_read_passage", json!({ "chunk_id": "note:note_2:0" })),
            ("bacon_read_passage", json!({ "chunk_id": "note_1" })),
            ("bacon_list_folders", json!({})),
            ("bacon_list_tags", json!({})),
        ] {
            assert!(
                matches!(call(tool, args.clone(), Some(&folder)), Decision::Deny(_)),
                "{tool} {args}"
            );
        }
        // A search that left the folder out is told which one to give.
        let Decision::Deny(why) = call("bacon_search", json!({ "query": "x" }), Some(&folder))
        else {
            panic!("refused");
        };
        assert!(why.contains("folder_a"));
        // It is offered what it can use, and nothing of the web.
        let offered = tool_allow(ToolScope::Folder, &["jira_search".to_string()]);
        assert!(FOLDER_TOOLS.iter().all(|t| offered.iter().any(|o| o == t)));
        assert_eq!(offered.len(), READ_TOOLS.len() + FOLDER_TOOLS.len());
    }

    /// Bacon's own files are refused outright: no card offers to open them.
    #[test]
    fn a_closed_place_in_the_data_dir_is_never_put_to_the_user() {
        let dir = root();
        let folder = a_folder();
        let servers = HashMap::new();
        for closed in ["backups/bacon-1-schema2.db", "sources/source_2_Other.pdf"] {
            let args = json!({ "path": dir.join(closed).to_string_lossy() });
            for escalated in [false, true] {
                let outcome = evaluate_pause(&PauseContext {
                    action_id: "a",
                    session_id: "s1",
                    scope: ToolScope::Folder,
                    tool_name: "lean_pdf_read_text",
                    tool_args: &args,
                    data_dir: &dir,
                    folder: Some(&folder),
                    granted: &[],
                    saved_rules: &[],
                    extra: &[],
                    server_by_tool: &servers,
                    origin: "From folder chat in “A”",
                    escalated,
                    engine_reason: None,
                });
                assert!(matches!(outcome, PauseOutcome::AutoDeny(_)), "{closed}");
            }
        }
    }

    #[test]
    fn web_tools_pass_only_in_comment_and_partner_sessions() {
        let args = json!({ "query": "rust lifetimes" });
        for tool in WEB_TOOLS {
            assert!(matches!(decide(tool, &args, &root()), Decision::Deny(_)));
            assert_eq!(
                decide_in(
                    ToolScope::LibraryAndWeb,
                    tool,
                    &args,
                    &at(&root()),
                    &[],
                    &[]
                ),
                Decision::Allow
            );
        }
        // The wider scope does not loosen the read-only rules.
        assert!(matches!(
            decide_in(
                ToolScope::LibraryAndWeb,
                "lean_file_write",
                &json!({}),
                &at(&root()),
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
                &at(&root()),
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
                &at(&root()),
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
                &at(&root()),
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
                &at(&root()),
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
                &at(&root()),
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
                &at(&dir),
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
                &at(&dir),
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
                &at(&dir),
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
                &at(&root()),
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
            folder: None,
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
            folder: None,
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
            folder: None,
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
                folder: None,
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
                folder: None,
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
