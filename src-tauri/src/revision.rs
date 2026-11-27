//! Partner revisions as targeted edits. Revise used to ask for the complete
//! note back, character for character, to change a sentence: the reply grew
//! with the note, a thinking model deliberated over copying it, and a long
//! note ran past the reply cap - the `draft` block came back cut off and
//! nothing was written. Now the model returns only what changes, as
//! SEARCH/REPLACE blocks, and Bacon applies them to the note as it is now.
//!
//! ```text
//! <<<<<<< SEARCH
//! the passage, copied exactly from the note
//! =======
//! what replaces it
//! >>>>>>> REPLACE
//! ```
//!
//! The blocks sit in a ` ```edits ` fence (hidden in the chat), but are read
//! wherever they are in the reply: a note's own code fences inside a SEARCH
//! would close the fence early. All or nothing - a revision with one edit
//! that cannot be placed changes nothing.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub search: String,
    pub replace: String,
}

/// An edit that could not be placed: an excerpt of its SEARCH and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Miss {
    pub excerpt: String,
    pub reason: &'static str,
}

fn marker(line: &str, ch: char, word: &str) -> bool {
    let t = line.trim();
    let run = t.chars().take_while(|&c| c == ch).count();
    run >= 5 && t[run..].trim().eq_ignore_ascii_case(word)
}

/// Every SEARCH/REPLACE block in `reply`, in order. `None` when there is
/// none; an unfinished block (a reply cut off mid-edit) is left out.
pub fn parse(reply: &str) -> Option<Vec<Edit>> {
    #[derive(PartialEq)]
    enum At {
        Outside,
        Search,
        Replace,
    }
    let mut at = At::Outside;
    let (mut search, mut replace) = (Vec::new(), Vec::new());
    let mut edits = Vec::new();
    for line in reply.lines() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        match at {
            At::Outside if marker(line, '<', "SEARCH") => {
                search.clear();
                replace.clear();
                at = At::Search;
            }
            At::Search if marker(line, '=', "") => at = At::Replace,
            At::Search => search.push(line),
            At::Replace if marker(line, '>', "REPLACE") => {
                edits.push(Edit {
                    search: search.join("\n"),
                    replace: replace.join("\n"),
                });
                at = At::Outside;
            }
            At::Replace => replace.push(line),
            At::Outside => {}
        }
    }
    (!edits.is_empty()).then_some(edits)
}

fn excerpt(text: &str) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = one_line.chars().take(80).collect();
    if one_line.chars().count() > 80 {
        out.push('…');
    }
    out
}

/// Apply `edits` to `body` in order, each on the text the previous one left.
/// A SEARCH must occur exactly once (an exact match first; else the tolerant
/// match the critique uses for quotes). Any edit that cannot be placed fails
/// the whole revision and is reported.
pub fn apply(body: &str, edits: &[Edit]) -> Result<String, Vec<Miss>> {
    let mut text = body.to_string();
    let mut misses = Vec::new();
    for edit in edits {
        if edit.search.trim().is_empty() {
            misses.push(Miss {
                excerpt: excerpt(&edit.replace),
                reason: "its SEARCH was empty",
            });
            continue;
        }
        let range = match text.matches(edit.search.as_str()).count() {
            1 => text
                .find(edit.search.as_str())
                .map(|at| (at, at + edit.search.len())),
            0 => crate::quote::find_quote(&text, &edit.search),
            _ => {
                misses.push(Miss {
                    excerpt: excerpt(&edit.search),
                    reason: "it occurs more than once",
                });
                continue;
            }
        };
        match range {
            Some((start, end)) => text.replace_range(start..end, &edit.replace),
            None => misses.push(Miss {
                excerpt: excerpt(&edit.search),
                reason: "it is not in the note",
            }),
        }
    }
    if misses.is_empty() {
        Ok(text)
    } else {
        Err(misses)
    }
}

/// Where one edit's SEARCH sits in `body`: exactly once, else the tolerant
/// match the critique uses for quotes.
pub fn locate(body: &str, edit: &Edit) -> Result<(usize, usize), Miss> {
    if edit.search.trim().is_empty() {
        return Err(Miss {
            excerpt: excerpt(&edit.replace),
            reason: "its SEARCH was empty",
        });
    }
    let found = match body.matches(edit.search.as_str()).count() {
        1 => body
            .find(edit.search.as_str())
            .map(|at| (at, at + edit.search.len())),
        0 => crate::quote::find_quote(body, &edit.search),
        _ => {
            return Err(Miss {
                excerpt: excerpt(&edit.search),
                reason: "it occurs more than once",
            })
        }
    };
    found.ok_or_else(|| Miss {
        excerpt: excerpt(&edit.search),
        reason: "it is not in the note",
    })
}

/// A change placed on the note: the range it replaces and the new text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
}

/// Every edit placed on `body` as it is - each on its own, not on the text an
/// earlier edit left - in note order, for review as suggestions. `None` when
/// one cannot be placed alone or two overlap: those edits only work applied
/// in order (`apply`). Edits that change nothing are left out.
pub fn place(body: &str, edits: &[Edit]) -> Option<Vec<Placed>> {
    let mut out = Vec::with_capacity(edits.len());
    for edit in edits {
        let (start, end) = locate(body, edit).ok()?;
        if body[start..end] != edit.replace {
            out.push(Placed {
                start,
                end,
                replacement: edit.replace.clone(),
            });
        }
    }
    out.sort_by_key(|p| p.start);
    if out.windows(2).any(|w| w[0].end > w[1].start) {
        return None;
    }
    Some(out)
}

/// The misses, one line each, for the model's retry and the user's error.
pub fn describe(misses: &[Miss]) -> String {
    misses
        .iter()
        .map(|m| format!("- \"{}\" ({})", m.excerpt, m.reason))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(search: &str, replace: &str) -> String {
        format!("<<<<<<< SEARCH\n{search}\n=======\n{replace}\n>>>>>>> REPLACE\n")
    }

    #[test]
    fn blocks_are_read_in_a_fence_or_bare_and_a_cut_off_one_is_dropped() {
        let reply = format!(
            "Tightened the opening.\n```edits\n{}{}```\nDone.",
            block("Old line.", "New line."),
            block("Gone.", "")
        );
        let edits = parse(&reply).unwrap();
        assert_eq!(edits.len(), 2);
        assert_eq!(edits[0].search, "Old line.");
        assert_eq!(edits[1].replace, "");
        // Multi-line passages keep their line breaks; CRLF is read too.
        let multi =
            parse("<<<<<<< SEARCH\r\na\r\nb\r\n=======\r\nc\r\n>>>>>>> REPLACE\r\n").unwrap();
        assert_eq!(multi[0].search, "a\nb");
        assert_eq!(multi[0].replace, "c");
        // A reply cut off mid-edit has no complete block.
        assert!(parse("<<<<<<< SEARCH\nx\n=======\ny").is_none());
        assert!(parse("just prose").is_none());
    }

    #[test]
    fn edits_apply_in_order_and_leave_everything_else_alone() {
        let body = "# Title\n\nFirst paragraph.\n\nSecond paragraph.\n";
        let edits = parse(&format!(
            "{}{}",
            block("First paragraph.", "First, sharper."),
            block(
                "First, sharper.\n\nSecond paragraph.",
                "One merged paragraph."
            )
        ))
        .unwrap();
        assert_eq!(
            apply(body, &edits).unwrap(),
            "# Title\n\nOne merged paragraph.\n"
        );
    }

    #[test]
    fn a_bent_quote_still_lands_but_an_ambiguous_or_missing_one_fails_everything() {
        let body = "It\u{2019}s  here.\nRepeat. Repeat.";
        let ok = apply(
            body,
            &[Edit {
                search: "It's here.".into(),
                replace: "It is here.".into(),
            }],
        );
        assert_eq!(ok.unwrap(), "It is here.\nRepeat. Repeat.");

        let misses = apply(
            body,
            &[
                Edit {
                    search: "It's here.".into(),
                    replace: "x".into(),
                },
                Edit {
                    search: "Repeat.".into(),
                    replace: "y".into(),
                },
                Edit {
                    search: "Nowhere".into(),
                    replace: "z".into(),
                },
            ],
        )
        .unwrap_err();
        assert_eq!(misses.len(), 2);
        assert_eq!(misses[0].reason, "it occurs more than once");
        assert_eq!(misses[1].reason, "it is not in the note");
        assert!(describe(&misses).contains("\"Nowhere\" (it is not in the note)"));
    }

    #[test]
    fn edits_are_placed_on_the_note_as_it_is_for_review() {
        let body = "Alpha one.\n\nBeta two.\n\nGamma three.";
        let edits = parse(&format!(
            "{}{}{}",
            block("Gamma three.", "Gamma 3."),
            block("Alpha one.", "Alpha 1."),
            block("Beta two.", "Beta two.")
        ))
        .unwrap();
        let placed = place(body, &edits).unwrap();
        // In note order, and the edit that changes nothing is left out.
        assert_eq!(placed.len(), 2);
        assert_eq!(&body[placed[0].start..placed[0].end], "Alpha one.");
        assert_eq!(placed[1].replacement, "Gamma 3.");
    }

    #[test]
    fn edits_that_build_on_each_other_cannot_be_reviewed_one_by_one() {
        let body = "# Title\n\nFirst paragraph.\n\nSecond paragraph.\n";
        let edits = parse(&format!(
            "{}{}",
            block("First paragraph.", "First, sharper."),
            block("First, sharper.\n\nSecond paragraph.", "Merged.")
        ))
        .unwrap();
        assert_eq!(place(body, &edits), None);
        let overlapping = parse(&format!(
            "{}{}",
            block("First paragraph.", "x"),
            block("paragraph.\n\nSecond", "y")
        ))
        .unwrap();
        assert_eq!(place(body, &overlapping), None);
    }
}
