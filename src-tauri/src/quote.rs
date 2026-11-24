//! Finding a passage a model quoted back in the note's text. Models bend
//! what they copy - runs of whitespace, curly versus straight quotes, outer
//! quotation marks - so an exact search alone misses passages that are
//! plainly there. Used by the critique (anchoring findings) and partner
//! revisions (placing SEARCH/REPLACE edits).

/// Where `quote` sits in `body` (UTF-8 byte range). Exact first; then a
/// match that forgives what models change when they copy - runs of
/// whitespace and curly versus straight quotes - and outer quotation marks
/// the model wrapped the span in.
pub fn find_quote(body: &str, quote: &str) -> Option<(usize, usize)> {
    let q = quote.trim();
    if q.is_empty() {
        return None;
    }
    if let Some(at) = body.find(q) {
        return Some((at, at + q.len()));
    }
    if let Some(found) = loose_find(body, q) {
        return Some(found);
    }
    let unwrapped = q
        .trim_matches(|c| matches!(c, '"' | '\u{201C}' | '\u{201D}'))
        .trim();
    if unwrapped != q && !unwrapped.is_empty() {
        return loose_find(body, unwrapped);
    }
    None
}

fn fold(c: char) -> char {
    match c {
        '\u{2018}' | '\u{2019}' | '\u{201B}' | '\u{2032}' => '\'',
        '\u{201C}' | '\u{201D}' | '\u{201F}' | '\u{2033}' => '"',
        '\u{00A0}' => ' ',
        c => c,
    }
}

fn loose_find(body: &str, q: &str) -> Option<(usize, usize)> {
    let first = fold(q.chars().next()?);
    body.char_indices()
        .filter(|(_, c)| fold(*c) == first)
        .find_map(|(at, _)| loose_match_at(body, at, q).map(|end| (at, end)))
}

/// The end of a loose match of `q` starting at `start`, if there is one.
fn loose_match_at(body: &str, start: usize, q: &str) -> Option<usize> {
    let mut b = body[start..].char_indices().peekable();
    let mut qc = q.chars().peekable();
    let mut end = start;
    while let Some(&c) = qc.peek() {
        if c.is_whitespace() {
            while qc.peek().is_some_and(|c| c.is_whitespace()) {
                qc.next();
            }
            // At least one whitespace character in the body, then all of them.
            let (_, bc) = b.next()?;
            if !fold(bc).is_whitespace() {
                return None;
            }
            while b.peek().is_some_and(|(_, c)| fold(*c).is_whitespace()) {
                b.next();
            }
            continue;
        }
        let (i, bc) = b.next()?;
        if fold(bc) != fold(c) {
            return None;
        }
        qc.next();
        end = start + i + bc.len_utf8();
    }
    Some(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quote_is_found_even_when_the_model_bent_it() {
        let body = "# Title\n\nIt\u{2019}s a  long\nsentence here. Another one.";
        // Exact.
        assert_eq!(
            find_quote(body, "Another one."),
            Some((body.len() - 12, body.len()))
        );
        // Straight apostrophe, collapsed whitespace, wrapped in quotes.
        let (s, e) = find_quote(body, "\"It's a long sentence here.\"").unwrap();
        assert_eq!(&body[s..e], "It\u{2019}s a  long\nsentence here.");
        // Whitespace must exist where the quote has it.
        assert_eq!(find_quote("ab cd", "abcd"), None);
        assert_eq!(find_quote(body, "not in the note"), None);
        assert_eq!(find_quote(body, "   "), None);
    }
}
