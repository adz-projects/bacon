//! Plain-text families → markdown that shows them as they are: prose files
//! escaped (a `# comment` or `*` stays literal), data and config files in a
//! fenced block with their language, CSV/TSV and spreadsheets as tables, and
//! subtitles as a timed transcript.

use kitty_doc::markdown::{escape_inline, escape_text, render_table};

/// Tables larger than this are shown as a fenced block instead: a grid of
/// thousands of rows is slow to draw, and a block is still searchable.
pub const MAX_TABLE_ROWS: usize = 2_000;
const MAX_TABLE_COLS: usize = 40;

fn fence(lang: &str, body: &str) -> String {
    let body = body.trim_end_matches(['\n', '\r']);
    let longest = body
        .lines()
        .map(|l| l.trim_start().chars().take_while(|&c| c == '`').count())
        .max()
        .unwrap_or(0);
    let ticks = "`".repeat(longest.max(2) + 1);
    format!("{ticks}{lang}\n{body}\n{ticks}")
}

/// Prose kept line for line, with markup escaped.
pub fn prose(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    escape_text(text.trim_matches('\n'))
}

/// The markdown for a plain-text file by extension (`md` passes through).
pub fn convert(ext: &str, text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    match ext {
        "md" | "markdown" => text.trim().to_string(),
        "txt" | "text" | "rst" => prose(&text),
        "json" | "jsonl" | "ndjson" => fence("json", &text),
        "xml" => fence("xml", &text),
        "yaml" | "yml" => fence("yaml", &text),
        "toml" => fence("toml", &text),
        "ini" => fence("ini", &text),
        "log" => fence("text", &text),
        "csv" => delimited(&text, b',', "csv"),
        "tsv" => delimited(&text, b'\t', "tsv"),
        "srt" | "vtt" => transcript(&text),
        _ => prose(&text),
    }
}

/// Rows of cells as a pipe table (first row the header), or a fenced block
/// when it is too large to draw as a grid.
pub fn table_or_block(rows: &[Vec<String>], lang: &str, raw: impl FnOnce() -> String) -> String {
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    if rows.is_empty() || width == 0 {
        return String::new();
    }
    if rows.len() > MAX_TABLE_ROWS || width > MAX_TABLE_COLS {
        return fence(lang, &raw());
    }
    let escaped: Vec<Vec<String>> = rows
        .iter()
        .map(|r| r.iter().map(|c| escape_inline(c.trim())).collect())
        .collect();
    render_table(&escaped)
}

fn delimited(text: &str, delimiter: u8, lang: &str) -> String {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes());
    let mut rows: Vec<Vec<String>> = Vec::new();
    for rec in reader.records() {
        match rec {
            Ok(r) => rows.push(r.iter().map(str::to_string).collect()),
            // Not really delimited: show it as it is.
            Err(_) => return fence(lang, text),
        }
    }
    while rows
        .last()
        .is_some_and(|r| r.iter().all(|c| c.trim().is_empty()))
    {
        rows.pop();
    }
    table_or_block(&rows, lang, || text.to_string())
}

/// Spreadsheet sheets as `## Sheet` headings over tables.
pub fn sheets(sheets: &[(String, Vec<Vec<String>>)]) -> String {
    let mut parts = Vec::new();
    for (name, rows) in sheets {
        let body = table_or_block(rows, "tsv", || {
            rows.iter()
                .map(|r| r.join("\t"))
                .collect::<Vec<_>>()
                .join("\n")
        });
        if body.is_empty() {
            continue;
        }
        if sheets.len() > 1 {
            parts.push(format!("## {}", escape_inline(name.trim())));
        }
        parts.push(body);
    }
    parts.join("\n\n")
}

fn clean_cue(line: &str) -> String {
    // WebVTT voice tags name the speaker; other tags are styling.
    let mut out = String::new();
    let mut rest = line;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('>') else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let tag = &rest[start + 1..start + end];
        if let Some(name) = tag.strip_prefix("v ") {
            out.push_str(name.trim());
            out.push_str(": ");
        }
        rest = &rest[start + end + 1..];
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// Subtitle cues as one line each: `[00:01:02] text`.
fn transcript(text: &str) -> String {
    let mut lines = Vec::new();
    for block in text.split("\n\n") {
        let mut stamp: Option<String> = None;
        let mut words: Vec<String> = Vec::new();
        for line in block.lines() {
            let l = line.trim();
            if l.is_empty() || l == "WEBVTT" || l.starts_with("NOTE") || l.starts_with("STYLE") {
                continue;
            }
            if let Some((start, _)) = l.split_once("-->") {
                let s = start.trim().replace(',', ".");
                let s = s.split('.').next().unwrap_or("").to_string();
                // `01:02` (VTT short form) → `00:01:02`.
                let s = if s.matches(':').count() == 1 {
                    format!("00:{s}")
                } else {
                    s
                };
                stamp = Some(s);
                continue;
            }
            if stamp.is_none() && l.chars().all(|c| c.is_ascii_digit()) {
                continue; // an SRT cue number
            }
            if stamp.is_some() {
                let c = clean_cue(l);
                if !c.is_empty() {
                    words.push(c);
                }
            }
        }
        if let (Some(s), false) = (stamp, words.is_empty()) {
            lines.push(format!("\\[{s}\\] {}", escape_inline(&words.join(" "))));
        }
    }
    lines.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_comments_are_not_headings() {
        assert_eq!(
            convert("yaml", "# comment\nkey: v\n"),
            "```yaml\n# comment\nkey: v\n```"
        );
        assert_eq!(
            convert("txt", "# not a heading\n*a*"),
            "\\# not a heading\n\\*a\\*"
        );
    }

    #[test]
    fn csv_becomes_a_table() {
        assert_eq!(
            convert("csv", "name,year\n\"Propp, V.\",1928\n"),
            "| name | year |\n| --- | --- |\n| Propp, V. | 1928 |"
        );
    }

    #[test]
    fn large_tables_fall_back_to_a_block() {
        let text: String = (0..=MAX_TABLE_ROWS).map(|i| format!("{i},x\n")).collect();
        assert!(convert("csv", &text).starts_with("```csv\n0,x"));
    }

    #[test]
    fn subtitles_become_a_timed_transcript() {
        let srt = "1\n00:00:01,000 --> 00:00:03,000\nHello there.\n\n2\n00:00:04,500 --> 00:00:06,000\nSecond <i>cue</i>\nline two.\n";
        assert_eq!(
            convert("srt", srt),
            "\\[00:00:01\\] Hello there.\n\n\\[00:00:04\\] Second cue line two."
        );
        let vtt = "WEBVTT\n\n01:02.000 --> 01:04.000\n<v Ana>Hi</v>\n";
        assert_eq!(convert("vtt", vtt), "\\[00:01:02\\] Ana: Hi");
    }

    #[test]
    fn several_sheets_get_headings() {
        let s = vec![
            (
                "Grades".to_string(),
                vec![vec!["A".to_string(), "B".to_string()]],
            ),
            ("Empty".to_string(), vec![]),
            ("Notes".to_string(), vec![vec!["x".to_string()]]),
        ];
        assert_eq!(
            sheets(&s),
            "## Grades\n\n| A | B |\n| --- | --- |\n\n## Notes\n\n| x |\n| --- |"
        );
    }
}
