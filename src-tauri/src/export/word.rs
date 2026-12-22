//! A note's markdown in the dialect kitty-doc's Word writer reads. That
//! writer goes line by line with a few patterns and is much simpler than the
//! editor: it has no escapes, reads italics only as `*x*`, cannot tell where
//! bold ends inside italics, and does not look inside a link's label. So the
//! text is read here the way the editor reads it (`src/lib/footnotes.ts`,
//! `Lenient`) and written out again as flat runs the writer cannot misread.

use std::collections::HashMap;

/// Zero-width space: keeps two marks apart, or a character from starting a
/// list, heading or quote. Invisible in the document.
const ZWSP: char = '\u{200B}';

const BOLD: u8 = 1;
const ITALIC: u8 = 2;
const STRIKE: u8 = 4;
const CODE: u8 = 8;
const SUB: u8 = 16;
const SUP: u8 = 32;

/// What a divider becomes: the writer would print its `---`.
const DIVIDER: &str = "────────────────────";

/// Fenced code is left as it is; everything else goes through [`line`].
pub fn dialect(body: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    let links = definitions(body);
    // Whether the line above is a line of plain text, which a `---` under it
    // makes a heading.
    let mut text_above = false;
    for line in body.split('\n') {
        let trimmed = line.trim();
        let mark = fence_mark(trimmed);
        if let Some((ch, len)) = fence {
            if mark.is_some_and(|(c, n)| c == ch && n >= len)
                && trimmed.trim_start_matches(ch).is_empty()
            {
                fence = None;
            }
            out.push(line.to_string());
            continue;
        }
        if mark.is_some() {
            fence = mark;
            text_above = false;
            out.push(line.to_string());
            continue;
        }
        let ruled = |c: char| trimmed.len() >= 2 && trimmed.chars().all(|x| x == c);
        if text_above && (ruled('=') || ruled('-')) {
            let level = if ruled('=') { "# " } else { "## " };
            if let Some(last) = out.last_mut() {
                *last = format!("{level}{}", last.trim_start());
            }
            text_above = false;
            continue;
        }
        if is_divider(trimmed) {
            text_above = false;
            out.push(DIVIDER.to_string());
            continue;
        }
        if definition(trimmed).is_some() {
            text_above = false;
            continue;
        }
        text_above = !trimmed.is_empty() && !trimmed.starts_with('|') && prefix_len(line) == 0;
        out.push(convert(line, &links));
    }
    out.join("\n")
}

fn fence_mark(trimmed: &str) -> Option<(char, usize)> {
    let ch = trimmed.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let len = trimmed.chars().take_while(|c| *c == ch).count();
    (len >= 3 && (ch == '~' || !trimmed[len..].contains('`'))).then_some((ch, len))
}

fn is_divider(trimmed: &str) -> bool {
    let mut marks = trimmed.chars().filter(|c| !c.is_whitespace());
    let Some(first) = marks.next().filter(|c| "-*_".contains(*c)) else {
        return false;
    };
    let rest: Vec<char> = marks.collect();
    rest.len() >= 2 && rest.iter().all(|c| *c == first)
}

/// `[label]: address` (not a footnote's `[^1]:`).
fn definition(trimmed: &str) -> Option<(String, String)> {
    let rest = trimmed.strip_prefix('[')?;
    let (label, after) = rest.split_once("]:")?;
    if label.is_empty() || label.starts_with('^') || label.contains(['[', ']']) {
        return None;
    }
    let url = after.split_whitespace().next()?;
    Some((
        label.trim().to_lowercase(),
        url.trim_matches(['<', '>']).to_string(),
    ))
}

fn definitions(body: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for line in body.lines() {
        if let Some((label, url)) = definition(line.trim()) {
            out.entry(label).or_insert(url);
        }
    }
    out
}

/// The length of a line's block markup: indentation, `>`s, a heading's `#`s,
/// a bullet or number, a footnote's `[^1]:`.
fn prefix_len(line: &str) -> usize {
    let bytes = line.as_bytes();
    let space = |i: usize| bytes.get(i).is_some_and(|b| *b == b' ' || *b == b'\t');
    let skip = |mut i: usize| {
        while space(i) {
            i += 1;
        }
        i
    };
    let mut at = 0;
    loop {
        let i = skip(at);
        if bytes.get(i) != Some(&b'>') {
            break;
        }
        at = i + 1;
    }
    let start = skip(at);
    let rest = &line[start..];
    let hashes = rest.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) && space(start + hashes) {
        return skip(start + hashes);
    }
    if rest.starts_with(['-', '*', '+']) && space(start + 1) {
        return skip(start + 1);
    }
    let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if (1..=9).contains(&digits)
        && matches!(bytes.get(start + digits), Some(b'.' | b')'))
        && space(start + digits + 1)
    {
        return skip(start + digits + 1);
    }
    if rest.starts_with("[^") {
        if let Some(end) = rest.find("]:") {
            return skip(start + end + 2);
        }
    }
    at
}

fn convert(line: &str, links: &HashMap<String, String>) -> String {
    let trimmed = line.trim_start();
    if trimmed.starts_with('|') {
        return table_row(line, links);
    }
    let split = prefix_len(line);
    let (prefix, mut rest) = line.split_at(split);
    let mut prefix = prefix.to_string();
    if prefix.trim_start().starts_with(['-', '*', '+']) {
        for (from, to) in [("[ ] ", "☐ "), ("[x] ", "☑ "), ("[X] ", "☑ ")] {
            if let Some(tail) = rest.strip_prefix(from) {
                prefix.push_str(to);
                rest = tail;
            }
        }
    }
    if prefix.is_empty() {
        let lead = rest.len() - rest.trim_start().len();
        prefix = rest[..lead].to_string();
        rest = &rest[lead..];
    }
    // A `\` left at the end of a line is markdown's own line break.
    let slashes = rest.chars().rev().take_while(|c| *c == '\\').count();
    if slashes % 2 == 1 {
        rest = &rest[..rest.len() - 1];
    }
    // A literal (escaped) block marker at the start of the text.
    let mut head = String::new();
    if let Some(c) = rest
        .strip_prefix('\\')
        .and_then(|r| r.chars().next())
        .filter(|c| "-+*#>".contains(*c))
    {
        head = format!("{ZWSP}{c}");
        rest = &rest[2..];
    } else if let Some(pos) = rest.find("\\.") {
        if pos > 0 && rest[..pos].chars().all(|c| c.is_ascii_digit()) {
            head = format!("{}.{ZWSP}", &rest[..pos]);
            rest = &rest[pos + 2..];
        }
    }
    format!("{prefix}{head}{}", inline(rest, links))
}

/// A table row, cell by cell: a mark in one cell never pairs with the next.
fn table_row(line: &str, links: &HashMap<String, String>) -> String {
    if line
        .chars()
        .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
    {
        return line.to_string();
    }
    let mut cells = vec![String::new()];
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                let cell = cells.last_mut().expect("never empty");
                match chars.next() {
                    // The writer would end the cell there.
                    Some('|') => cell.push('∣'),
                    Some(next) => {
                        cell.push('\\');
                        cell.push(next);
                    }
                    None => {}
                }
            }
            '|' => cells.push(String::new()),
            _ => cells.last_mut().expect("never empty").push(c),
        }
    }
    cells
        .iter()
        .map(|c| inline(c, links))
        .collect::<Vec<_>>()
        .join("|")
}

#[derive(Debug, Clone, PartialEq)]
enum Item {
    Text {
        ch: char,
        /// Escaped, so never markup.
        literal: bool,
    },
    /// Goes to the writer as it is: a picture, a footnote reference.
    Raw(String),
    Link {
        label: String,
        url: String,
    },
    Delim {
        ch: char,
        count: usize,
        open: bool,
        close: bool,
    },
}

type Run = (Item, u8);

fn inline(text: &str, links: &HashMap<String, String>) -> String {
    write(read(text, links))
}

/// The visible text of a stretch of markdown, no formats.
fn flat(text: &str, links: &HashMap<String, String>) -> String {
    read(text, links)
        .into_iter()
        .map(|(item, _)| match item {
            Item::Text { ch, .. } => ch.to_string(),
            Item::Link { label, .. } => label,
            Item::Raw(_) => String::new(),
            Item::Delim { ch, count, .. } => ch.to_string().repeat(count),
        })
        .collect()
}

fn read(text: &str, links: &HashMap<String, String>) -> Vec<Run> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<Run> = Vec::new();
    let mut tags: Vec<String> = Vec::new();
    let tag_fmt = |tags: &[String]| tags.iter().fold(0, |f, t| f | tag_bit(t).unwrap_or(0));
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let fmt = tag_fmt(&tags);
        let rest: String = if "`<&![".contains(c) {
            chars[i..].iter().collect()
        } else {
            String::new()
        };
        match c {
            '\\' if chars.get(i + 1).is_some_and(|n| n.is_ascii_punctuation()) => {
                let item = Item::Text {
                    ch: chars[i + 1],
                    literal: true,
                };
                out.push((item, fmt));
                i += 2;
                continue;
            }
            '`' => {
                let ticks = run_of(&chars, i, '`');
                if let Some(end) = closing_ticks(&chars, i + ticks, ticks) {
                    for ch in &chars[i + ticks..end] {
                        let item = Item::Text {
                            ch: *ch,
                            literal: true,
                        };
                        out.push((item, fmt | CODE));
                    }
                    i = end + ticks;
                } else {
                    for _ in 0..ticks {
                        let item = Item::Text {
                            ch: '`',
                            literal: true,
                        };
                        out.push((item, fmt));
                    }
                    i += ticks;
                }
                continue;
            }
            '&' => {
                if let Some((ch, len)) = entity(&rest) {
                    out.push((Item::Text { ch, literal: true }, fmt));
                    i += len;
                    continue;
                }
            }
            '<' => {
                if let Some((name, closing, len)) = tag(&rest) {
                    if name == "br" || name == "wbr" {
                        let item = Item::Text {
                            ch: ' ',
                            literal: false,
                        };
                        out.push((item, fmt));
                        i += len;
                        continue;
                    }
                    if closing {
                        if let Some(at) = tags.iter().rposition(|t| *t == name) {
                            tags.remove(at);
                            i += len;
                            continue;
                        }
                    } else if rest.to_lowercase().contains(&format!("</{name}>")) {
                        tags.push(name);
                        i += len;
                        continue;
                    }
                } else if let Some(end) = rest.find('>') {
                    let url = &rest[1..end];
                    if url.starts_with("http://") || url.starts_with("https://") {
                        let item = Item::Link {
                            label: url.to_string(),
                            url: url.to_string(),
                        };
                        out.push((item, fmt));
                        i += rest[..=end].chars().count();
                        continue;
                    }
                }
            }
            '!' => {
                if let Some((label, Target::Url(url), len)) = bracketed(&rest[1..]) {
                    let alt = flat(&label, links).replace(['[', ']'], "");
                    out.push((Item::Raw(format!("![{alt}]({})", picture(&url))), fmt));
                    i += 1 + len;
                    continue;
                }
            }
            '[' => {
                if rest.starts_with("[^") {
                    if let Some(end) = rest.find(']').filter(|e| {
                        *e > 2 && !rest[2..*e].contains(|c: char| c.is_whitespace() || c == '[')
                    }) {
                        out.push((Item::Raw(rest[..=end].to_string()), fmt));
                        i += rest[..=end].chars().count();
                        continue;
                    }
                }
                if let Some((label, target, len)) = bracketed(&rest) {
                    let url = match target {
                        Target::Url(url) => Some(url),
                        Target::Reference(name) => links.get(&name.to_lowercase()).cloned(),
                    };
                    if let Some(url) = url {
                        let mut label = flat(&label, links);
                        if label.trim().is_empty() {
                            label.clone_from(&url);
                        }
                        out.push((Item::Link { label, url }, fmt));
                        i += len;
                        continue;
                    }
                }
            }
            '*' | '_' | '~' => {
                let count = run_of(&chars, i, c);
                let before = i.checked_sub(1).map(|p| chars[p]);
                let after = chars.get(i + count).copied();
                let (open, close) = flanks(c, count, before, after);
                let item = Item::Delim {
                    ch: c,
                    count,
                    open,
                    close,
                };
                out.push((item, fmt));
                i += count;
                continue;
            }
            _ => {}
        }
        out.push((
            Item::Text {
                ch: c,
                literal: false,
            },
            fmt,
        ));
        i += 1;
    }
    pair(&mut out);
    out
}

fn run_of(chars: &[char], from: usize, c: char) -> usize {
    chars[from..].iter().take_while(|x| **x == c).count()
}

fn closing_ticks(chars: &[char], from: usize, ticks: usize) -> Option<usize> {
    let mut i = from;
    while i < chars.len() {
        if chars[i] != '`' {
            i += 1;
            continue;
        }
        let n = run_of(chars, i, '`');
        if n == ticks {
            return Some(i);
        }
        i += n;
    }
    None
}

/// Whether a run of marks can open or close a format, as the editor's
/// `Lenient` grammar has it.
fn flanks(ch: char, count: usize, before: Option<char>, after: Option<char>) -> (bool, bool) {
    let space = |c: Option<char>| c.map_or(true, char::is_whitespace);
    let punct = |c: Option<char>| c.is_some_and(|c| !c.is_alphanumeric() && !c.is_whitespace());
    let prose = |c: Option<char>| c.is_some_and(|c| ".,;:!?…\"'“”‘’«»—–`~-".contains(c));
    let left = !space(after) && (!punct(after) || space(before) || punct(before));
    let right = !space(before) && (!punct(before) || space(after) || punct(after));
    match ch {
        '~' => (count == 2 && !space(after), count == 2 && !space(before)),
        '_' => (
            left && (!right || punct(before)),
            right && (!left || punct(after)),
        ),
        _ if count >= 2 => (!space(after), !space(before)),
        _ => (
            left || (!space(after) && prose(after)),
            right || (!space(before) && prose(before)),
        ),
    }
}

/// Match openers with closers, giving what is between them its format.
fn pair(items: &mut [Run]) {
    let mut at = 0;
    while at < items.len() {
        let Item::Delim {
            ch, count, close, ..
        } = items[at].0
        else {
            at += 1;
            continue;
        };
        if !close || count == 0 {
            at += 1;
            continue;
        }
        let opener = (0..at).rev().find(|k| {
            matches!(items[*k].0, Item::Delim { ch: c, count: n, open: true, .. }
                if c == ch && n > 0 && (ch != '~' || n == 2))
        });
        let Some(from) = opener else {
            at += 1;
            continue;
        };
        let Item::Delim { count: have, .. } = items[from].0 else {
            unreachable!("found as a delimiter");
        };
        let used = if have >= 2 && count >= 2 { 2 } else { 1 };
        let bit = match (ch, used) {
            ('~', _) => STRIKE,
            (_, 2) => BOLD,
            _ => ITALIC,
        };
        for (item, fmt) in &mut items[from + 1..at] {
            *fmt |= bit;
            // Marks left unmatched in between stay as text.
            if let Item::Delim { open, close, .. } = item {
                *open = false;
                *close = false;
            }
        }
        for k in [from, at] {
            if let Item::Delim { count, .. } = &mut items[k].0 {
                *count -= used;
            }
        }
    }
}

fn write(items: Vec<Run>) -> String {
    let mut runs: Vec<Run> = Vec::new();
    for (item, fmt) in items {
        match item {
            Item::Delim { ch, count, .. } => {
                let text = Item::Text { ch, literal: false };
                runs.extend(std::iter::repeat((text, fmt)).take(count));
            }
            other => runs.push((other, fmt)),
        }
    }
    let count = |c: char| {
        runs.iter()
            .filter(|(i, f)| {
                f & CODE == 0
                    && matches!(i, Item::Text { ch, literal } if *ch == c && (c != '*' || !literal))
            })
            .count()
    };
    let formatted = runs.iter().any(|(_, f)| f & (BOLD | ITALIC) != 0);
    // One star alone is harmless; two would pair up.
    let star = count('*') > 1 || formatted;
    let (tick, tilde) = (count('`') > 1, count('~') > 1);
    let mut out = String::new();
    let mut i = 0;
    while i < runs.len() {
        let fmt = runs[i].1;
        match &runs[i].0 {
            Item::Raw(raw) => {
                out.push_str(raw);
                i += 1;
                continue;
            }
            Item::Link { label, url } => {
                let label = label.replace('[', "(").replace(']', ")");
                let url = url.replace(' ', "%20").replace(')', "%29");
                out.push_str(&wrapped(&format!("[{label}]({url})"), fmt & !CODE));
                i += 1;
                continue;
            }
            _ => {}
        }
        let mut text = String::new();
        while let Some((Item::Text { ch, literal }, f)) = runs.get(i) {
            if *f != fmt {
                break;
            }
            if fmt & CODE != 0 {
                text.push(if *ch == '`' { 'ˋ' } else { *ch });
            } else {
                match ch {
                    '*' if star || *literal => text.push('∗'),
                    '`' if tick => text.push('ˋ'),
                    '~' if tilde => text.extend(['~', ZWSP]),
                    '[' if *literal => text.extend(['[', ZWSP]),
                    ']' if *literal => text.extend([']', ZWSP]),
                    c => text.push(raised(*c, fmt)),
                }
            }
            i += 1;
        }
        out.push_str(&wrapped(&text, fmt));
    }
    out
}

/// `text` in the writer's marks, spaces at its edges left outside them.
fn wrapped(text: &str, fmt: u8) -> String {
    let core = text.trim();
    if fmt & (BOLD | ITALIC | STRIKE | CODE) == 0 || core.is_empty() {
        return text.to_string();
    }
    let lead = &text[..text.len() - text.trim_start().len()];
    let trail = &text[text.trim_end().len()..];
    let mut inner = core.to_string();
    if fmt & CODE != 0 {
        // The writer gives code no other format.
        return format!("{lead}`{inner}`{trail}");
    }
    if fmt & ITALIC != 0 {
        inner = format!("*{inner}*");
    }
    if fmt & BOLD != 0 {
        inner = if fmt & ITALIC != 0 {
            format!("**{ZWSP}{inner}{ZWSP}**")
        } else {
            format!("**{inner}**")
        };
    }
    if fmt & STRIKE != 0 {
        inner = format!("~~{inner}~~");
    }
    format!("{lead}{inner}{trail}")
}

/// The raised or lowered form of a character, where there is one.
fn raised(c: char, fmt: u8) -> char {
    const PLAIN: &str = "0123456789+-=()n";
    let row = if fmt & SUP != 0 {
        "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ⁿ"
    } else if fmt & SUB != 0 {
        "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎ₙ"
    } else {
        return c;
    };
    PLAIN
        .chars()
        .position(|p| p == c)
        .and_then(|i| row.chars().nth(i))
        .unwrap_or(c)
}

fn tag_bit(name: &str) -> Option<u8> {
    Some(match name {
        "b" | "strong" => BOLD,
        "i" | "em" => ITALIC,
        "s" | "del" | "strike" => STRIKE,
        "sub" => SUB,
        "sup" => SUP,
        "u" | "ins" | "mark" | "small" | "kbd" => 0,
        _ => return None,
    })
}

/// An HTML tag the editor draws: its name, whether it closes, its length in
/// characters.
fn tag(rest: &str) -> Option<(String, bool, usize)> {
    let end = rest.find('>')?;
    let body = rest[1..end].trim_end_matches('/');
    let closing = body.starts_with('/');
    let name = body
        .trim_start_matches('/')
        .split_whitespace()
        .next()?
        .to_lowercase();
    if name != "br" && name != "wbr" {
        tag_bit(&name)?;
    }
    Some((name, closing, rest[..=end].chars().count()))
}

enum Target {
    Url(String),
    Reference(String),
}

/// `[label](url "title")` or `[label][name]`: the label, where it goes and
/// the length in characters.
fn bracketed(rest: &str) -> Option<(String, Target, usize)> {
    let mut depth = 0usize;
    let mut escaped = false;
    let mut close = None;
    for (at, c) in rest.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' => escaped = true,
            '[' => depth += 1,
            ']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    close = Some(at);
                    break;
                }
            }
            _ if depth == 0 => return None,
            _ => {}
        }
    }
    let close = close?;
    let label = rest[1..close].to_string();
    let after = &rest[close + 1..];
    let (target, len) = if let Some(inner) = after.strip_prefix('(') {
        let mut depth = 0usize;
        let end = inner.char_indices().find_map(|(at, c)| match c {
            '(' => {
                depth += 1;
                None
            }
            ')' if depth == 0 => Some(at),
            ')' => {
                depth -= 1;
                None
            }
            _ => None,
        })?;
        let url = inner[..end].split_whitespace().next()?;
        let url = url.trim_matches(['<', '>']).to_string();
        (Target::Url(url), end + 2)
    } else {
        let inner = after.strip_prefix('[')?;
        let end = inner.find(']').filter(|e| *e > 0)?;
        (Target::Reference(inner[..end].trim().to_string()), end + 2)
    };
    let chars = rest[..close + 1 + len].chars().count();
    Some((label, target, chars))
}

/// A picture kept by Bacon, as a path beside its settings (see
/// `super::export_docx`'s `base_dir`).
fn picture(url: &str) -> String {
    match crate::images::file_name(url) {
        Some(name) => format!("{}/{name}", crate::images::DIR),
        None => url.to_string(),
    }
}

/// A character reference (`&nbsp;`, `&#8212;`) and its length.
fn entity(rest: &str) -> Option<(char, usize)> {
    let end = rest.find(';').filter(|e| (2..=12).contains(e))?;
    let name = &rest[1..end];
    let ch = if let Some(num) = name.strip_prefix('#') {
        let code = match num.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => num.parse().ok()?,
        };
        char::from_u32(code).filter(|c| !c.is_control())?
    } else {
        match name {
            "nbsp" => '\u{a0}',
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            "copy" => '©',
            "reg" => '®',
            "trade" => '™',
            "hellip" => '…',
            "mdash" => '—',
            "ndash" => '–',
            "lsquo" => '‘',
            "rsquo" => '’',
            "ldquo" => '“',
            "rdquo" => '”',
            "laquo" => '«',
            "raquo" => '»',
            "bull" => '•',
            "middot" => '·',
            "times" => '×',
            "divide" => '÷',
            "minus" => '−',
            "plusmn" => '±',
            "deg" => '°',
            "micro" => 'µ',
            "euro" => '€',
            "pound" => '£',
            "cent" => '¢',
            "sect" => '§',
            "para" => '¶',
            "rarr" => '→',
            "larr" => '←',
            _ => return None,
        }
    };
    Some((ch, end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(cases: &[(&str, &str)]) {
        for (text, want) in cases {
            let got = dialect(text).replace(ZWSP, "·");
            assert_eq!(got, *want, "{text}");
        }
    }

    #[test]
    fn formats_nest_the_way_the_writer_reads_them() {
        check(&[
            ("***x***", "**·*x*·**"),
            ("**a _b_ c**", "**a** **·*b*·** **c**"),
            ("_a **b**_", "*a* **·*b*·**"),
            ("~~**x**~~", "~~**x**~~"),
            ("un*believ*able", "un*believ*able"),
            ("**bold.**next", "**bold.**next"),
            ("[**b** x](https://x.y)", "[b x](https://x.y)"),
            ("**[b](https://x.y)**", "**[b](https://x.y)**"),
            ("``a`b``", "`aˋb`"),
        ]);
    }

    #[test]
    fn literal_characters_never_become_markup() {
        check(&[
            ("a \\*b\\* c", "a ∗b∗ c"),
            ("2 * 3 * 4", "2 ∗ 3 ∗ 4"),
            ("C:\\\\dir", "C:\\dir"),
            ("\\~\\~x\\~\\~", "~·~·x~·~·"),
            ("snake_case_name", "snake_case_name"),
            ("1986\\. A year", "1986.· A year"),
        ]);
    }

    #[test]
    fn imported_codes_become_what_they_stand_for() {
        check(&[
            ("a&nbsp;b &amp; c", "a\u{a0}b & c"),
            ("H<sub>2</sub>O x<sup>2</sup>", "H₂O x²"),
            ("<u>under</u> <b>bold</b>", "under **bold**"),
            ("a < b", "a < b"),
            ("Title\n=====\ntext", "# Title\ntext"),
            ("Title\n---\ntext", "## Title\ntext"),
            ("[t][r]\n\n[r]: https://x.y", "[t](https://x.y)\n"),
            ("one\\\ntwo", "one\ntwo"),
        ]);
    }

    #[test]
    fn dividers_and_tables_keep_their_shape() {
        assert_eq!(dialect("a\n\n---\n\nb"), format!("a\n\n{DIVIDER}\n\nb"));
        assert_eq!(dialect("***"), DIVIDER);
        check(&[(
            "| *a | b* | x\\|y |\n| --- | --- | --- |",
            "| *a | b* | x∣y |\n| --- | --- | --- |",
        )]);
    }

    #[test]
    fn a_kept_picture_is_found_beside_the_settings() {
        check(&[(
            "![a cat](bacon-image:image_0b0e8f5e11114222.png)",
            "![a cat](images/image_0b0e8f5e11114222.png)",
        )]);
    }
}
