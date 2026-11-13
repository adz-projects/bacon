//! Deterministic export (spec: no model in the path). Word through
//! kitty-doc's writer; CSV through the csv crate; pre-export accessibility
//! checks the user sees before anything is written.

use std::path::{Path, PathBuf};

use serde::Serialize;

/// One pre-export finding. The user sees the list and decides; the model
/// may draft alt text for an image finding, but only with the user's approval.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ExportCheck {
    pub kind: String, // heading_skip | image_alt | table_header
    pub line: usize,  // 1-based
    pub message: String,
    /// The markdown image target, for `image_alt` findings (alt drafting).
    #[serde(default)]
    pub image_src: Option<String>,
}

/// GFM tables in a markdown body: consecutive `|…|` lines with a separator
/// row. Returns each table's rows (header first), cells trimmed.
pub fn parse_tables(body: &str) -> Vec<Vec<Vec<String>>> {
    let mut tables = Vec::new();
    let mut current: Vec<Vec<String>> = Vec::new();
    let mut saw_separator = false;
    let is_row = |line: &str| {
        let t = line.trim();
        t.starts_with('|') && t.ends_with('|') && t.len() > 1
    };
    let is_separator = |line: &str| {
        let t = line.trim();
        t.starts_with('|')
            && t.ends_with('|')
            && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
            && t.contains('-')
    };
    let cells = |line: &str| -> Vec<String> {
        let t = line.trim().trim_matches('|');
        t.split('|').map(|c| c.trim().to_string()).collect()
    };
    for line in body.lines() {
        if is_row(line) {
            if is_separator(line) {
                saw_separator = true;
                continue;
            }
            current.push(cells(line));
        } else {
            if saw_separator && !current.is_empty() {
                tables.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
            saw_separator = false;
        }
    }
    if saw_separator && !current.is_empty() {
        tables.push(current);
    }
    tables
}

/// Accessibility checks before Word export: skipped heading levels, images
/// without alt text, tables without a header row.
pub fn preexport_checks(body: &str) -> Vec<ExportCheck> {
    let mut checks = Vec::new();
    let mut prev_level = 0usize;
    let mut in_fence = false;

    for (i, line) in body.lines().enumerate() {
        let line_no = i + 1;
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        if trimmed.starts_with('#') {
            let level = trimmed.chars().take_while(|c| *c == '#').count();
            if level <= 6 && trimmed[level..].starts_with(' ') {
                if level > prev_level + 1 {
                    checks.push(ExportCheck {
                        kind: "heading_skip".to_string(),
                        line: line_no,
                        message: format!(
                            "Heading {level} follows heading {prev_level} — a level is skipped"
                        ),
                        image_src: None,
                    });
                }
                prev_level = level;
            }
        }
        // Images with empty alt text: ![ ](…) or ![](…)
        let mut rest = line;
        while let Some(at) = rest.find("![") {
            let after = &rest[at + 2..];
            if let Some(close) = after.find(']') {
                let alt = &after[..close];
                let follows = after[close..].starts_with("](");
                if follows && alt.trim().is_empty() {
                    // Capture the image target so the UI can offer alt drafting.
                    let src = after[close + 2..]
                        .find(')')
                        .map(|end| after[close + 2..close + 2 + end].to_string());
                    checks.push(ExportCheck {
                        kind: "image_alt".to_string(),
                        line: line_no,
                        message: "Image without alt text".to_string(),
                        image_src: src,
                    });
                }
                rest = &after[close..];
            } else {
                break;
            }
        }
    }

    for table in parse_tables(body) {
        if let Some(header) = table.first() {
            if header.iter().all(|c| c.is_empty()) {
                checks.push(ExportCheck {
                    kind: "table_header".to_string(),
                    line: 0,
                    message: "A table has no header row text".to_string(),
                    image_src: None,
                });
            }
        }
    }
    checks
}

/// Word export: same note, same file. The writer is pure and deterministic
/// (fixed zip timestamps, no clock anywhere in the path).
pub fn export_docx(title: &str, body: &str, dest: &Path) -> Result<(), String> {
    kitty_doc::docx::write::write_document(
        dest,
        Some(body),
        kitty_doc::docx::write::WriteMode::Create,
        Some(title),
        "en-US",
    )
    .map(|_| ())
    .map_err(|e| format!("{e:?}"))
}

/// One CSV per table in the note, written into `dest_dir`. Returns the paths.
pub fn export_tables_csv(title: &str, body: &str, dest_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let tables = parse_tables(body);
    if tables.is_empty() {
        return Err("This note has no tables to export".to_string());
    }
    std::fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let safe_title = sanitize_filename(title);
    let mut paths = Vec::new();
    for (i, table) in tables.iter().enumerate() {
        let path = dest_dir.join(format!("{safe_title}_table_{}.csv", i + 1));
        let mut writer = csv::Writer::from_path(&path).map_err(|e| e.to_string())?;
        for row in table {
            writer.write_record(row).map_err(|e| e.to_string())?;
        }
        writer.flush().map_err(|e| e.to_string())?;
        paths.push(path);
    }
    Ok(paths)
}

/// A folder's note list as CSV.
pub fn export_folder_csv(
    rows: &[(String, String, String, String, String)], // title, folder, tags, created, updated
    dest: &Path,
) -> Result<(), String> {
    let mut writer = csv::Writer::from_path(dest).map_err(|e| e.to_string())?;
    writer
        .write_record(["title", "folder", "tags", "created_at", "updated_at"])
        .map_err(|e| e.to_string())?;
    for row in rows {
        writer
            .write_record([&row.0, &row.1, &row.2, &row.3, &row.4])
            .map_err(|e| e.to_string())?;
    }
    writer.flush().map_err(|e| e.to_string())?;
    Ok(())
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "note".to_string()
    } else {
        trimmed.chars().take(80).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = "# Title\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n| 3 | 4 |\n\nText\n\n| X |\n| --- |\n| 9 |\n";

    #[test]
    fn tables_parse_with_headers_and_cells() {
        let tables = parse_tables(BODY);
        assert_eq!(tables.len(), 2);
        assert_eq!(tables[0][0], vec!["A", "B"]);
        assert_eq!(tables[0].len(), 3);
        assert_eq!(tables[1][1], vec!["9"]);
    }

    #[test]
    fn a_pipe_line_without_separator_is_not_a_table() {
        assert!(parse_tables("| just | pipes |\nno separator").is_empty());
    }

    #[test]
    fn checks_flag_skipped_headings_empty_alt_and_empty_headers() {
        let body = "# H1\n\n### H3\n\n![](img.png)\n\n|  |\n| --- |\n| x |\n";
        let checks = preexport_checks(body);
        assert!(checks.iter().any(|c| c.kind == "heading_skip"));
        assert!(checks.iter().any(|c| c.kind == "image_alt"));
        assert!(checks.iter().any(|c| c.kind == "table_header"));
    }

    #[test]
    fn clean_body_has_no_checks() {
        let body = "# H1\n\n## H2\n\n![A chart](chart.png)\n\n| A |\n| --- |\n| 1 |\n";
        assert!(preexport_checks(body).is_empty());
    }

    #[test]
    fn headings_inside_code_fences_are_ignored() {
        let body = "# H1\n\n```\n### not a heading\n```\n";
        assert!(preexport_checks(body).is_empty());
    }

    /// Spec: same note, same file — byte-for-byte.
    #[test]
    fn docx_export_is_deterministic() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.docx");
        let b = dir.path().join("b.docx");
        export_docx("Test Note", BODY, &a).unwrap();
        export_docx("Test Note", BODY, &b).unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
    }

    /// The editor writes strikethrough as `~~text~~`; Word gets a real strike
    /// run, not literal tildes.
    #[test]
    fn strikethrough_exports_as_formatting_not_tildes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.docx");
        export_docx("Strike", "keep ~~dropped~~ keep", &path).unwrap();
        let paragraphs = kitty_doc::docx::read_paragraphs(&path).unwrap();
        let text: String = paragraphs
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("keep dropped keep"), "{text}");
        assert!(!text.contains('~'), "{text}");
    }

    #[test]
    fn csv_export_writes_one_file_per_table() {
        let dir = tempfile::tempdir().unwrap();
        let paths = export_tables_csv("My Note", BODY, dir.path()).unwrap();
        assert_eq!(paths.len(), 2);
        let content = std::fs::read_to_string(&paths[0]).unwrap();
        assert!(content.contains("A,B"));
        assert!(content.contains("1,2"));
    }

    #[test]
    fn filenames_are_sanitized() {
        assert_eq!(sanitize_filename("a/b:c*?"), "a_b_c__");
        assert_eq!(sanitize_filename("   "), "note");
    }
}
