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
    let body = docx_dialect(body);
    kitty_doc::docx::write::write_document(
        dest,
        Some(&body),
        kitty_doc::docx::write::WriteMode::Create,
        Some(title),
        "en-US",
    )
    .map(|_| ())
    .map_err(|e| format!("{e:?}"))
}

/// Zero-width space: put in front of a character that must not start a
/// list, heading or quote in the Word writer. Invisible in the document.
const ZWSP: char = '\u{200B}';

/// A note's markdown in the dialect kitty-doc's Word writer reads. That
/// writer is line-based and simpler than the editor's markdown:
/// * it has no backslash escapes — the editor keeps a typed `-`, `#`, `>`,
///   `1.` or `*` literal by escaping it (`\-`); here a line-start one gets a
///   zero-width space in front instead (so it cannot start a list or heading),
///   and an inline `\*` becomes `∗`, since the writer pairs any two asterisks;
/// * it reads italics only as `*x*`, while Bacon writes `_x_`;
/// * task boxes (`- [ ]`) become ☐ / ☑.
///
/// Fenced code is left as it is.
pub fn docx_dialect(body: &str) -> String {
    let mut out = Vec::new();
    let mut fence: Option<&str> = None;
    for line in body.split('\n') {
        let trimmed = line.trim_start();
        if let Some(marker) = fence {
            if trimmed.starts_with(marker) {
                fence = None;
            }
            out.push(line.to_string());
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = Some(&trimmed[..3]);
            out.push(line.to_string());
            continue;
        }
        out.push(docx_line(line));
    }
    out.join("\n")
}

fn docx_line(line: &str) -> String {
    let indent_len = line.len() - line.trim_start().len();
    let (indent, rest) = line.split_at(indent_len);
    let mut rest = rest.to_string();

    // Task boxes.
    for (from, to) in [("- [ ] ", "- ☐ "), ("- [x] ", "- ☑ "), ("- [X] ", "- ☑ ")] {
        if let Some(tail) = rest.strip_prefix(from) {
            rest = format!("{to}{tail}");
        }
    }
    // A literal (escaped) block marker at the line start.
    let mut head = String::new();
    if let Some(after) = rest.strip_prefix('\\') {
        if let Some(c) = after.chars().next().filter(|c| "-+*#>".contains(*c)) {
            head = format!("{ZWSP}{c}");
            rest = after[c.len_utf8()..].to_string();
        }
    } else if let Some(pos) = rest.find("\\.") {
        if pos > 0 && rest[..pos].chars().all(|c| c.is_ascii_digit()) {
            head = format!("{}.{ZWSP}", &rest[..pos]);
            rest = rest[pos + 2..].to_string();
        }
    }
    format!("{indent}{head}{}", docx_inline(&rest))
}

/// Inline: Bacon's `_italic_` as `*italic*`, escapes resolved; inline code
/// spans untouched.
fn docx_inline(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '`' {
            // Copy a code span through its closing backtick.
            if let Some(end) = chars[i + 1..].iter().position(|&x| x == '`') {
                out.extend(&chars[i..=i + 1 + end]);
                i += end + 2;
                continue;
            }
        }
        if c == '\\' {
            if let Some(&next) = chars.get(i + 1) {
                if next.is_ascii_punctuation() {
                    out.push(match next {
                        '*' => '∗',
                        other => other,
                    });
                    i += 2;
                    continue;
                }
            }
        }
        if c == '_' && !word(i.checked_sub(1).and_then(|p| chars.get(p))) {
            // An opening `_` (not inside a word) followed by text and a closing
            // `_` that is not inside a word either.
            if chars.get(i + 1).is_some_and(|n| !n.is_whitespace()) {
                let close = (i + 2..chars.len()).find(|&j| {
                    chars[j] == '_'
                        && !chars[j - 1].is_whitespace()
                        && chars[j - 1] != '\\'
                        && !word(chars.get(j + 1))
                });
                if let Some(j) = close {
                    out.push('*');
                    out.push_str(&docx_inline(&chars[i + 1..j].iter().collect::<String>()));
                    out.push('*');
                    i = j + 1;
                    continue;
                }
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// One piece of an assembled document, in reading order.
#[derive(Debug, Clone, PartialEq)]
pub enum AssemblePart {
    /// A subfolder heading. `depth` is how far below the exported folder it is (≥ 1).
    Folder { name: String, depth: usize },
    /// A note. `depth` 0 is a note directly in the exported folder.
    Note {
        title: String,
        body: String,
        depth: usize,
    },
}

const MAX_HEADING: usize = 6;

/// Shift every ATX heading in `body` down `by` levels (capped at 6), leaving
/// fenced code alone, so a note's own `# Heading` nests under its title in
/// the assembled document.
pub fn shift_headings(body: &str, by: usize) -> String {
    let mut fence: Option<(char, usize)> = None;
    let mut out: Vec<String> = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim_start();
        let first = trimmed.as_bytes().first().copied().unwrap_or(0);
        if first == b'`' || first == b'~' {
            let ticks = trimmed.bytes().take_while(|&b| b == first).count();
            if ticks >= 3 {
                let ch = first as char;
                match fence {
                    None if ch == '~' || !trimmed[ticks..].contains('`') => {
                        fence = Some((ch, ticks));
                        out.push(line.to_string());
                        continue;
                    }
                    Some((open_ch, open_len))
                        if ch == open_ch
                            && ticks >= open_len
                            && trimmed[ticks..].trim().is_empty() =>
                    {
                        fence = None;
                        out.push(line.to_string());
                        continue;
                    }
                    _ => {}
                }
            }
        }
        let level = trimmed.chars().take_while(|c| *c == '#').count();
        if fence.is_none()
            && (1..=MAX_HEADING).contains(&level)
            && trimmed[level..].starts_with(' ')
        {
            let new_level = (level + by).min(MAX_HEADING);
            out.push(format!(
                "{} {}",
                "#".repeat(new_level),
                trimmed[level..].trim()
            ));
        } else {
            out.push(line.to_string());
        }
    }
    out.join("\n")
}

/// Footnote labels are only unique within one note; two notes that both use
/// `[^1]` would collide once joined, so each note's labels get its own prefix.
fn prefix_footnotes(body: &str, prefix: &str) -> String {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"\[\^([^\]\s]+)\]").expect("static regex"));
    re.replace_all(body, |c: &regex::Captures| format!("[^{prefix}-{}]", &c[1]))
        .into_owned()
}

/// Join a folder's notes into one markdown document. Each note's title
/// becomes a heading (level 1 for a note directly in the folder, deeper for
/// notes in subfolders, whose own folder names become headings), and the
/// note's headings nest beneath it. Pure: the same parts give the same text.
pub fn assemble_document(parts: &[AssemblePart]) -> String {
    let mut out: Vec<String> = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        match part {
            AssemblePart::Folder { name, depth } => {
                let level = (*depth).clamp(1, MAX_HEADING);
                out.push(format!("{} {}", "#".repeat(level), name.trim()));
            }
            AssemblePart::Note { title, body, depth } => {
                let level = (depth + 1).clamp(1, MAX_HEADING);
                let title = if title.trim().is_empty() {
                    "Untitled"
                } else {
                    title.trim()
                };
                out.push(format!("{} {title}", "#".repeat(level)));
                let nested = shift_headings(body.trim(), level);
                let body = prefix_footnotes(&nested, &format!("n{index}"));
                if !body.trim().is_empty() {
                    out.push(body);
                }
            }
        }
    }
    out.join("\n\n")
}

/// One note as a standalone markdown document: its title as a level-1
/// heading, its own headings shifted beneath it (fenced code untouched) —
/// the same shape the Word export and the folder assembly give a note.
/// Pure: the same note gives the same text.
pub fn note_markdown(title: &str, body: &str) -> String {
    let title = if title.trim().is_empty() {
        "Untitled"
    } else {
        title.trim()
    };
    let body = shift_headings(body.trim(), 1);
    if body.trim().is_empty() {
        format!("# {title}")
    } else {
        format!("# {title}\n\n{body}")
    }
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

fn is_windows_reserved(stem: &str) -> bool {
    matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned
        .trim_matches(|c: char| c.is_whitespace() || c == '.')
        .chars()
        .take(80)
        .collect::<String>();
    let trimmed = trimmed.trim_end_matches(|c: char| c.is_whitespace() || c == '.');
    if trimmed.is_empty() {
        return "note".to_string();
    }
    let stem = trimmed.split('.').next().unwrap_or(trimmed);
    if is_windows_reserved(stem) {
        format!("_{trimmed}")
    } else {
        trimmed.to_string()
    }
}

/// Unique, case-insensitive filesystem names for sibling items (files or
/// subdirectories), with `_2`, `_3`… suffixes when sanitized names collide.
/// Assigned in A–Z order (ties by the order given, which the caller sorts by
/// id). Each plain name belongs to the first item that uses it; suffixes skip
/// names another item owns (case-insensitively, for Windows and macOS), so an
/// item literally named `Foo_2` keeps `Foo_2` and a second `Foo` becomes
/// `Foo_3`.
pub fn unique_names(raw: &[String], fallback: &str, ext: &str) -> Vec<String> {
    let bases: Vec<String> = raw
        .iter()
        .map(|t| {
            let t = t.trim();
            sanitize_filename(if t.is_empty() { fallback } else { t })
        })
        .collect();
    let mut order: Vec<usize> = (0..raw.len()).collect();
    order.sort_by(|&a, &b| {
        bases[a]
            .to_lowercase()
            .cmp(&bases[b].to_lowercase())
            .then(a.cmp(&b))
    });
    // Each plain name (case-folded) belongs to the first item in `order` that uses it.
    let mut owner: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for &i in &order {
        owner
            .entry(format!("{}{ext}", bases[i]).to_lowercase())
            .or_insert(i);
    }
    let mut taken: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut out = vec![String::new(); raw.len()];
    for i in order {
        let plain = format!("{}{ext}", bases[i]);
        let plain_key = plain.to_lowercase();
        let name = if owner[&plain_key] == i && !taken.contains(&plain_key) {
            plain
        } else {
            let mut n = 2;
            let mut cand = format!("{}_{n}{ext}", bases[i]);
            while taken.contains(&cand.to_lowercase()) || owner.contains_key(&cand.to_lowercase()) {
                n += 1;
                cand = format!("{}_{n}{ext}", bases[i]);
            }
            cand
        };
        taken.insert(name.to_lowercase());
        out[i] = name;
    }
    out
}

/// Markdown file names for one folder's notes: the sanitized title, with
/// `_2`, `_3`… suffixes when names collide (including case-only collisions on
/// Windows). Deterministic: the same folder always produces the same names.
pub fn md_filenames(titles: &[String]) -> Vec<String> {
    unique_names(titles, "Untitled", ".md")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_reach_the_word_writer_in_its_own_dialect() {
        // Italics as the writer reads them; snake_case left alone.
        assert_eq!(
            docx_dialect("an _idea_ in my_var_name"),
            "an *idea* in my_var_name"
        );
        // Escaped (literal) line-start markers cannot start a list or heading.
        assert_eq!(docx_dialect("\\- not a bullet"), "\u{200B}- not a bullet");
        assert_eq!(docx_dialect("\\# of items"), "\u{200B}# of items");
        assert_eq!(docx_dialect("3\\. done"), "3.\u{200B} done");
        // Inline escapes resolve; a literal asterisk cannot pair up.
        assert_eq!(docx_dialect("2*3\\*4"), "2*3∗4");
        // Task boxes, and code left as it is.
        assert_eq!(docx_dialect("- [ ] a\n- [x] b"), "- ☐ a\n- ☑ b");
        assert_eq!(docx_dialect("```\n_x_ \\-\n```"), "```\n_x_ \\-\n```");
        assert_eq!(docx_dialect("use `_x_` here"), "use `_x_` here");
    }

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

    fn note(title: &str, body: &str, depth: usize) -> AssemblePart {
        AssemblePart::Note {
            title: title.to_string(),
            body: body.to_string(),
            depth,
        }
    }

    #[test]
    fn headings_shift_down_but_code_fences_are_left_alone() {
        let body = "# One\ntext\n## Two\n```\n# not a heading\n```\n####### seven\n#tag";
        assert_eq!(
            shift_headings(body, 1),
            "## One\ntext\n### Two\n```\n# not a heading\n```\n####### seven\n#tag"
        );
        // Capped at the deepest level Word's styles go to.
        assert_eq!(shift_headings("##### Five", 3), "###### Five");
    }

    #[test]
    fn a_folder_assembles_into_one_document_with_nested_headings() {
        let doc = assemble_document(&[
            note("Intro", "Opening words.\n\n# Background\nMore.", 0),
            note("Methods", "# Setup\nSteps.", 0),
            AssemblePart::Folder {
                name: "Appendix".to_string(),
                depth: 1,
            },
            note("Data", "Numbers.", 1),
        ]);
        assert_eq!(
            doc,
            "# Intro\n\nOpening words.\n\n## Background\nMore.\n\n# Methods\n\n## Setup\nSteps.\n\n# Appendix\n\n## Data\n\nNumbers."
        );
        // The assembled text passes through the same pre-export checks as any note.
        assert!(preexport_checks(&doc).is_empty());
    }

    #[test]
    fn a_note_without_a_title_or_body_still_gets_a_heading() {
        assert_eq!(
            assemble_document(&[note("  ", "", 0), note("B", "text", 0)]),
            "# Untitled\n\n# B\n\ntext"
        );
    }

    #[test]
    fn footnote_labels_do_not_collide_between_notes() {
        let doc = assemble_document(&[
            note("A", "Claim[^1].\n\n[^1]: Source A.", 0),
            note("B", "Claim[^1].\n\n[^1]: Source B.", 0),
        ]);
        assert!(doc.contains("[^n0-1]: Source A."), "{doc}");
        assert!(doc.contains("[^n1-1]: Source B."), "{doc}");
        assert!(!doc.contains("[^1]"), "{doc}");
    }

    #[test]
    fn an_assembled_document_exports_to_word_deterministically() {
        let dir = tempfile::tempdir().unwrap();
        let parts = [
            note("One", "# Alpha\ntext **bold**", 0),
            note("Two", "more", 0),
        ];
        let body = assemble_document(&parts);
        let a = dir.path().join("a.docx");
        let b = dir.path().join("b.docx");
        export_docx("Folder", &body, &a).unwrap();
        export_docx("Folder", &body, &b).unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
        let text: String = kitty_doc::docx::read_paragraphs(&a)
            .unwrap()
            .iter()
            .map(|p| p.text.clone())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("One") && text.contains("Alpha") && text.contains("Two"));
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
        assert_eq!(sanitize_filename(".."), "note");
        assert_eq!(sanitize_filename("AUX"), "_AUX");
        assert_eq!(sanitize_filename("nul.txt"), "_nul.txt");
    }

    #[test]
    fn note_markdown_nests_the_notes_headings_under_its_title() {
        assert_eq!(
            note_markdown("My Note", "# Alpha\ntext\n\n## Beta\nmore"),
            "# My Note\n\n## Alpha\ntext\n\n### Beta\nmore"
        );
        // Fenced code keeps its `#` lines, even with inner `~~~` or shorter fences.
        assert_eq!(
            note_markdown("T", "````\n~~~\n# not a heading\n```\n````"),
            "# T\n\n````\n~~~\n# not a heading\n```\n````"
        );
        assert_eq!(note_markdown("  ", "  "), "# Untitled");
    }

    #[test]
    fn md_filenames_are_unique_and_deterministic() {
        let titles = vec![
            "Beta".to_string(),
            "Alpha".to_string(),
            "Alpha".to_string(),
            "  ".to_string(),
        ];
        let names = md_filenames(&titles);
        // Assigned in A–Z order: the two Alphas take Alpha.md and Alpha_2.md.
        assert_eq!(names[0], "Beta.md");
        assert_eq!(names[1], "Alpha.md");
        assert_eq!(names[2], "Alpha_2.md");
        assert_eq!(names[3], "Untitled.md");
        assert_eq!(names, md_filenames(&titles));
    }

    #[test]
    fn md_filenames_never_overwrite_a_literal_suffix_or_case_variant() {
        // A note literally titled "Foo_2" keeps its name; the second "Foo"
        // skips past it instead of colliding. Case-only variants get distinct
        // names too so Windows never overwrites one with the other.
        let titles = vec!["Foo".to_string(), "foo_2".to_string(), "foo".to_string()];
        let names = md_filenames(&titles);
        assert_eq!(names[0], "Foo.md");
        assert_eq!(names[1], "foo_2.md");
        assert_eq!(names[2], "foo_3.md");
    }
}
