//! The MCP tool surface. Read tools search/read; write tools only create or
//! append (never overwrite, move or delete). Every tool returns a JSON
//! envelope so the calling model gets structured, id-carrying results.

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{ServerCapabilities, ServerInfo};
use rmcp::{tool, tool_handler, tool_router, ServerHandler};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use crate::{db, engine};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SearchRequest {
    /// Keywords or a natural-language question to search the library for.
    pub query: String,
    /// Max results (default 10).
    pub limit: Option<u32>,
    /// Optional genre id or name filter (e.g. "research-article").
    pub genre: Option<String>,
    /// Optional Schema.org type filter (ancestor-aware, e.g. "Article" matches ScholarlyArticle).
    pub schema_type: Option<String>,
    /// Optional subject name, alias, or id filter.
    pub subject: Option<String>,
    /// Optional folder id: search only that folder and its subfolders.
    pub folder_id: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReadNoteRequest {
    /// A note id from bacon_search or bacon_list operations.
    pub note_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReadPassageRequest {
    /// A chunk id from bacon_search results.
    pub chunk_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CreateNoteRequest {
    /// The note title.
    pub title: String,
    /// The markdown body.
    pub body: String,
    /// Optional suggested Bacon genre id or name.
    pub suggested_genre: Option<String>,
    /// Optional suggested subject names (up to 4).
    pub suggested_subjects: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AppendNoteRequest {
    /// The note to append to.
    pub note_id: String,
    /// Markdown text to append (a version is saved first).
    pub text: String,
}

pub struct BaconServer {
    tool_router: ToolRouter<Self>,
}

impl BaconServer {
    pub fn new() -> Self {
        Self {
            tool_router: Self::tool_router(),
        }
    }
}

impl Default for BaconServer {
    fn default() -> Self {
        Self::new()
    }
}

fn ok(value: serde_json::Value) -> String {
    json!({ "status": "success", "data": value }).to_string()
}

fn err(message: &str) -> String {
    json!({ "status": "error", "error": message }).to_string()
}

/// Reciprocal rank fusion over keyword and vector hits (k = 60), matching the
/// ranking Bacon itself uses.
fn fuse(
    keyword: Vec<db::SearchHit>,
    vector: Vec<db::SearchHit>,
    limit: usize,
) -> Vec<db::SearchHit> {
    const K: f64 = 60.0;
    let mut scores: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
    let mut by_id: std::collections::HashMap<String, db::SearchHit> =
        std::collections::HashMap::new();
    for (rank, hit) in keyword.into_iter().enumerate() {
        *scores.entry(hit.chunk_id.clone()).or_insert(0.0) += 1.0 / (K + rank as f64 + 1.0);
        by_id.entry(hit.chunk_id.clone()).or_insert(hit);
    }
    for (rank, hit) in vector.into_iter().enumerate() {
        *scores.entry(hit.chunk_id.clone()).or_insert(0.0) += 1.0 / (K + rank as f64 + 1.0);
        by_id.entry(hit.chunk_id.clone()).or_insert(hit);
    }
    let mut fused: Vec<db::SearchHit> = by_id
        .into_values()
        .map(|mut h| {
            h.score = scores.get(&h.chunk_id).copied().unwrap_or(0.0);
            h
        })
        .collect();
    fused.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    fused.truncate(limit);
    fused
}

#[tool_router]
impl BaconServer {
    #[tool(
        name = "bacon_search",
        description = "Search the Bacon notebook library (notes and imported sources) by keyword and meaning, optionally filtered by genre, ancestor-aware schema_type, subject, or folder."
    )]
    pub async fn bacon_search(&self, Parameters(req): Parameters<SearchRequest>) -> String {
        let limit = req.limit.unwrap_or(10).clamp(1, 50) as usize;
        let has_filters = req.genre.is_some() || req.schema_type.is_some() || req.subject.is_some();
        let fetch_limit = if has_filters {
            (limit * 10).min(500)
        } else {
            limit
        };
        let pool = match db::open().await {
            Ok(p) => p,
            Err(e) => return err(&e),
        };
        let folder = req.folder_id.as_deref().map(str::trim);
        let scope = match folder.filter(|f| !f.is_empty()) {
            Some(id) => match db::folder_scope(&pool, id).await {
                Ok(s) => Some(s),
                Err(e) => return err(&e),
            },
            None => None,
        };
        let scope = scope.as_deref();
        let keyword = match db::search_keyword(&pool, &req.query, scope, fetch_limit).await {
            Ok(h) => h,
            Err(e) => return err(&e),
        };
        let vector = engine::vector_search(&req.query, scope, fetch_limit).await;
        let fused = fuse(keyword, vector, fetch_limit);
        match db::enrich_and_filter_hits(
            &pool,
            fused,
            req.genre.as_deref(),
            req.schema_type.as_deref(),
            req.subject.as_deref(),
            limit,
        )
        .await
        {
            Ok(hits) => ok(json!({ "hits": hits })),
            Err(e) => err(&e),
        }
    }

    #[tool(
        name = "bacon_read_note",
        description = "Read one Bacon note by id: its title, full markdown body, folder and tags."
    )]
    pub async fn bacon_read_note(&self, Parameters(req): Parameters<ReadNoteRequest>) -> String {
        let pool = match db::open().await {
            Ok(p) => p,
            Err(e) => return err(&e),
        };
        match db::read_note(&pool, &req.note_id).await {
            Ok(note) => ok(json!(note)),
            Err(e) => err(&e),
        }
    }

    #[tool(
        name = "bacon_read_passage",
        description = "Read one indexed passage (chunk) by its chunk id, with its source note/source title and page. Vision-read passages are labelled read_by='vision'."
    )]
    pub async fn bacon_read_passage(
        &self,
        Parameters(req): Parameters<ReadPassageRequest>,
    ) -> String {
        let pool = match db::open().await {
            Ok(p) => p,
            Err(e) => return err(&e),
        };
        match db::read_passage(&pool, &req.chunk_id).await {
            Ok(p) => ok(json!(p)),
            Err(e) => err(&e),
        }
    }

    #[tool(
        name = "bacon_list_folders",
        description = "List the Bacon folder tree (id, parent, name). 'general' is the default starting folder."
    )]
    pub async fn bacon_list_folders(&self) -> String {
        let pool = match db::open().await {
            Ok(p) => p,
            Err(e) => return err(&e),
        };
        match db::list_folders(&pool).await {
            Ok(folders) => ok(json!({ "folders": folders })),
            Err(e) => err(&e),
        }
    }

    #[tool(
        name = "bacon_list_genres",
        description = "List Bacon's 28 genres, their families, default Schema.org types, and item counts."
    )]
    pub async fn bacon_list_genres(&self) -> String {
        let pool = match db::open().await {
            Ok(p) => p,
            Err(e) => return err(&e),
        };
        match db::list_genres(&pool).await {
            Ok(genres) => ok(json!({ "genres": genres })),
            Err(e) => err(&e),
        }
    }

    #[tool(
        name = "bacon_list_subjects",
        description = "List the user's subjects (what notes and sources are about) with item counts."
    )]
    pub async fn bacon_list_subjects(&self) -> String {
        let pool = match db::open().await {
            Ok(p) => p,
            Err(e) => return err(&e),
        };
        match db::list_subjects(&pool).await {
            Ok(subjects) => ok(json!({ "subjects": subjects })),
            Err(e) => err(&e),
        }
    }

    #[tool(name = "bacon_list_tags", description = "List all Bacon tag names.")]
    pub async fn bacon_list_tags(&self) -> String {
        let pool = match db::open().await {
            Ok(p) => p,
            Err(e) => return err(&e),
        };
        match db::list_tags(&pool).await {
            Ok(tags) => ok(json!({ "tags": tags })),
            Err(e) => err(&e),
        }
    }

    #[tool(
        name = "bacon_create_note",
        description = "Create a new note in Bacon. It lands in 'General' (created_by='tool') and optionally accepts suggested_genre and suggested_subjects. Returns the new note id. Never overwrites existing notes."
    )]
    pub async fn bacon_create_note(
        &self,
        Parameters(req): Parameters<CreateNoteRequest>,
    ) -> String {
        if req.title.trim().is_empty() && req.body.trim().is_empty() {
            return err("a note needs a title or a body");
        }
        let pool = match db::open().await {
            Ok(p) => p,
            Err(e) => return err(&e),
        };
        let subjects = req.suggested_subjects.unwrap_or_default();
        match db::create_note(
            &pool,
            &req.title,
            &req.body,
            req.suggested_genre.as_deref(),
            &subjects,
        )
        .await
        {
            Ok(id) => ok(json!({ "note_id": id, "folder_id": db::GENERAL })),
            Err(e) => err(&e),
        }
    }

    #[tool(
        name = "bacon_append_note",
        description = "Append markdown text to an existing Bacon note. A version of the current state is saved first, so the append is undoable. Never overwrites, moves or deletes."
    )]
    pub async fn bacon_append_note(
        &self,
        Parameters(req): Parameters<AppendNoteRequest>,
    ) -> String {
        if req.text.trim().is_empty() {
            return err("nothing to append");
        }
        let pool = match db::open().await {
            Ok(p) => p,
            Err(e) => return err(&e),
        };
        match db::append_note(&pool, &req.note_id, &req.text).await {
            Ok(()) => ok(json!({ "note_id": req.note_id, "appended": true })),
            Err(e) => err(&e),
        }
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for BaconServer {
    fn get_info(&self) -> ServerInfo {
        ServerInfo::new(ServerCapabilities::builder().enable_tools().build())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(id: &str) -> db::SearchHit {
        db::SearchHit {
            chunk_id: id.to_string(),
            note_id: None,
            source_id: None,
            title: String::new(),
            text: String::new(),
            page: None,
            read_by: "text".to_string(),
            score: 0.0,
            genre: None,
            schema_type: None,
            subjects: Vec::new(),
        }
    }

    #[test]
    fn fusion_rewards_hits_found_by_both() {
        let fused = fuse(vec![hit("a"), hit("b")], vec![hit("b"), hit("c")], 10);
        assert_eq!(fused[0].chunk_id, "b");
        assert_eq!(fused.len(), 3);
    }

    #[test]
    fn the_tool_router_exposes_all_nine_tools() {
        let server = BaconServer::new();
        let names: Vec<String> = server
            .tool_router
            .list_all()
            .into_iter()
            .map(|t| t.name.to_string())
            .collect();
        for expected in [
            "bacon_search",
            "bacon_read_note",
            "bacon_read_passage",
            "bacon_list_folders",
            "bacon_list_tags",
            "bacon_list_genres",
            "bacon_list_subjects",
            "bacon_create_note",
            "bacon_append_note",
        ] {
            assert!(
                names.iter().any(|n| n == expected),
                "missing {expected}: {names:?}"
            );
        }
    }
}
