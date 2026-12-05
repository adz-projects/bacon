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

use std::path::{Component, Path, PathBuf};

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
}
