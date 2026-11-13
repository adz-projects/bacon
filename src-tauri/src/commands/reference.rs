//! Look up a bibliographic record for the Cite action. The frontend decides
//! what the selection looks like (DOI, ISBN or an author-and-title line); the
//! value is validated again here, so only a well-formed identifier or a short
//! cleaned query ever reaches an external service.

use crate::reference::{self, Reference};

#[tauri::command]
pub async fn lookup_reference(kind: String, value: String) -> Result<Vec<Reference>, String> {
    let found = match kind.as_str() {
        "doi" => {
            let doi = reference::normalize_doi(&value).ok_or("That does not look like a DOI")?;
            reference::lookup_doi(&doi).await?
        }
        "isbn" => {
            let isbn = reference::normalize_isbn(&value)
                .ok_or("That does not look like a valid ISBN (check the last digit)")?;
            reference::lookup_isbn(&isbn).await?
        }
        "text" => {
            let query = reference::clean_query(&value);
            if query.split_whitespace().count() < 2 {
                return Err("Select a line with an author and a title".to_string());
            }
            reference::search_text(&query).await?
        }
        _ => return Err("Unknown kind of reference".to_string()),
    };
    if found.is_empty() {
        return Err("No match was found. Check the text, or try a DOI or ISBN.".to_string());
    }
    Ok(found)
}
