//! The vault: a system folder (`db::VAULT`) whose notes no model ever sees.
//!
//! "Never" is structural rather than a promise in each prompt: vault notes are
//! not chunked, so retrieval and search cannot return them; they are left out
//! of the library map, filing and tagging, comment threads and the MCP server
//! refuse them; and nothing but notes may live there. Those rules sit beside
//! the code each one guards; this module is the part about secrecy at rest.
//!
//! The vault may also be encrypted. The password is stretched with Argon2id
//! into a key that lives only in memory while the vault is unlocked; a note's
//! title and body are then stored sealed with AES-256-GCM (`notes.encrypted`).
//! Only a sealed known value is stored to check the password with — a lost
//! password means the notes cannot be recovered, by design.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use rand::RngCore;
use serde::Serialize;
use sqlx::SqlitePool;
use zeroize::Zeroizing;

pub const LOCKED: &str = "The vault is locked";
const PREFIX: &str = "bv1:";
const VERIFIER_PLAIN: &str = "bacon-vault-ok";
pub const MIN_PASSWORD_CHARS: usize = 8;

pub type Key = Zeroizing<[u8; 32]>;

#[cfg(not(test))]
fn kdf_params() -> Params {
    // 64 MiB, 3 passes: a deliberate fraction of a second per guess.
    Params::new(64 * 1024, 3, 1, Some(32)).expect("valid argon2 parameters")
}

#[cfg(test)]
fn kdf_params() -> Params {
    Params::new(8, 1, 1, Some(32)).expect("valid argon2 parameters")
}

pub fn new_salt() -> [u8; 16] {
    let mut salt = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut salt);
    salt
}

pub fn derive_key(password: &str, salt: &[u8]) -> Result<Key, String> {
    let mut out = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, kdf_params())
        .hash_password_into(password.as_bytes(), salt, out.as_mut_slice())
        .map_err(|e| format!("could not derive the vault key: {e}"))?;
    Ok(out)
}

/// `bv1:` + base64(nonce ‖ ciphertext). A fresh random nonce every time.
pub fn seal(key: &Key, plaintext: &str) -> Result<String, String> {
    let cipher = Aes256Gcm::new_from_slice(key.as_slice()).map_err(|e| e.to_string())?;
    let mut nonce = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce);
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce), plaintext.as_bytes())
        .map_err(|_| "could not encrypt".to_string())?;
    let mut blob = nonce.to_vec();
    blob.extend_from_slice(&ciphertext);
    Ok(format!(
        "{PREFIX}{}",
        base64::engine::general_purpose::STANDARD.encode(blob)
    ))
}

/// The reverse of `seal`. Fails for a wrong key as well as for damaged data
/// (AES-GCM cannot tell them apart, and does not need to).
pub fn open(key: &Key, sealed: &str) -> Result<String, String> {
    const BAD: &str = "that could not be decrypted";
    let encoded = sealed.strip_prefix(PREFIX).ok_or(BAD)?;
    let blob = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| BAD.to_string())?;
    if blob.len() < 12 + 16 {
        return Err(BAD.to_string());
    }
    let (nonce, ciphertext) = blob.split_at(12);
    let cipher = Aes256Gcm::new_from_slice(key.as_slice()).map_err(|e| e.to_string())?;
    let plain = cipher
        .decrypt(Nonce::from_slice(nonce), ciphertext)
        .map_err(|_| BAD.to_string())?;
    String::from_utf8(plain).map_err(|_| BAD.to_string())
}

// ----- the unlocked session -------------------------------------------------

struct Session {
    key: Key,
    last_used: Instant,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

fn session() -> std::sync::MutexGuard<'static, Option<Session>> {
    SESSION.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn is_unlocked() -> bool {
    session().is_some()
}

fn unlock_with(key: Key) {
    *session() = Some(Session {
        key,
        last_used: Instant::now(),
    });
}

/// Forget the key. Whatever is open stays on screen until the UI is told.
pub fn lock() {
    *session() = None;
}

/// Run `f` with the key, counting it as use. `Err(LOCKED)` while locked.
pub fn with_key<T>(f: impl FnOnce(&Key) -> Result<T, String>) -> Result<T, String> {
    let mut guard = session();
    let s = guard.as_mut().ok_or_else(|| LOCKED.to_string())?;
    s.last_used = Instant::now();
    f(&s.key)
}

/// Whether the vault is open and has not been used for `after`.
pub fn is_idle(after: Duration) -> bool {
    session()
        .as_ref()
        .is_some_and(|s| s.last_used.elapsed() >= after)
}

/// Lock when the key has been idle for `after`. True when it just locked.
pub fn lock_if_idle(after: Duration) -> bool {
    let mut guard = session();
    match guard.as_ref() {
        Some(s) if s.last_used.elapsed() >= after => {
            *guard = None;
            true
        }
        _ => false,
    }
}

// ----- settings and transitions ----------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub encrypted: bool,
    pub unlocked: bool,
    pub note_count: i64,
}

struct Meta {
    encrypted: bool,
    salt: Option<Vec<u8>>,
    verifier: Option<String>,
}

async fn meta(pool: &SqlitePool) -> Result<Meta, String> {
    let (encrypted, salt, verifier) = sqlx::query_as::<_, (i64, Option<Vec<u8>>, Option<String>)>(
        "SELECT encrypted, salt, verifier FROM vault_meta WHERE id = 1",
    )
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(Meta {
        encrypted: encrypted != 0,
        salt,
        verifier,
    })
}

pub async fn is_encrypted(pool: &SqlitePool) -> Result<bool, String> {
    Ok(meta(pool).await?.encrypted)
}

pub async fn status(pool: &SqlitePool) -> Result<Status, String> {
    let encrypted = is_encrypted(pool).await?;
    let note_count: i64 = sqlx::query_scalar("SELECT count(*) FROM notes WHERE folder_id = ?")
        .bind(crate::db::VAULT)
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(Status {
        encrypted,
        unlocked: !encrypted || is_unlocked(),
        note_count,
    })
}

fn check_new_password(password: &str) -> Result<(), String> {
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(format!(
            "Choose a password of at least {MIN_PASSWORD_CHARS} characters"
        ));
    }
    Ok(())
}

/// Key derivation is deliberately slow; keep it off the async threads.
async fn derive_blocking(password: &str, salt: Vec<u8>) -> Result<Key, String> {
    let password = password.to_string();
    tokio::task::spawn_blocking(move || derive_key(&password, &salt))
        .await
        .map_err(|e| e.to_string())?
}

/// The key for `password`, if it is the vault's.
async fn verified_key(pool: &SqlitePool, password: &str) -> Result<Key, String> {
    let m = meta(pool).await?;
    let (Some(salt), Some(verifier)) = (m.salt, m.verifier) else {
        return Err("The vault is not encrypted".to_string());
    };
    let key = derive_blocking(password, salt).await?;
    match open(&key, &verifier) {
        Ok(v) if v == VERIFIER_PLAIN => Ok(key),
        _ => Err("That password is not right".to_string()),
    }
}

pub async fn unlock(pool: &SqlitePool, password: &str) -> Result<(), String> {
    unlock_with(verified_key(pool, password).await?);
    Ok(())
}

/// What `vault_meta` holds after a transition.
struct MetaUpdate {
    encrypted: bool,
    salt: Option<Vec<u8>>,
    verifier: Option<String>,
}

/// Rewrite every vault note with `transform` (title, body → title, body) and
/// the new `encrypted` flag, and update `vault_meta`, in one transaction.
async fn rewrite_notes(
    pool: &SqlitePool,
    encrypted_now: bool,
    mut transform: impl FnMut(&str, &str) -> Result<(String, String), String>,
    meta_update: MetaUpdate,
) -> Result<(), String> {
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    let rows = sqlx::query_as::<_, (String, String, String)>(
        "SELECT id, title, body_md FROM notes WHERE folder_id = ?",
    )
    .bind(crate::db::VAULT)
    .fetch_all(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    for (id, title, body) in &rows {
        let (title, body) = transform(title, body)?;
        sqlx::query("UPDATE notes SET title = ?, body_md = ?, encrypted = ? WHERE id = ?")
            .bind(title)
            .bind(body)
            .bind(i64::from(encrypted_now))
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
    }
    // History and any index rows would hold the text in the clear.
    if encrypted_now {
        sqlx::query(
            "DELETE FROM note_versions WHERE note_id IN (SELECT id FROM notes WHERE folder_id = ?)",
        )
        .bind(crate::db::VAULT)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    }
    sqlx::query("DELETE FROM chunks WHERE note_id IN (SELECT id FROM notes WHERE folder_id = ?)")
        .bind(crate::db::VAULT)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("UPDATE vault_meta SET encrypted = ?, salt = ?, verifier = ? WHERE id = 1")
        .bind(i64::from(meta_update.encrypted))
        .bind(meta_update.salt)
        .bind(meta_update.verifier)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())
}

/// Best effort at removing the old plaintext from the database file itself:
/// rewrite the file and fold the log in. Failure is not an error.
async fn scrub(pool: &SqlitePool) {
    let _ = sqlx::query("INSERT INTO chunks_fts(chunks_fts) VALUES('optimize')")
        .execute(pool)
        .await;
    let _ = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(pool)
        .await;
    let _ = sqlx::query("VACUUM").execute(pool).await;
}

/// Turn encryption on: everything in the vault is sealed under `password`, its
/// version history is dropped (it holds the old text), and the vault is open.
pub async fn enable_encryption(pool: &SqlitePool, password: &str) -> Result<(), String> {
    check_new_password(password)?;
    if is_encrypted(pool).await? {
        return Err("The vault is already encrypted".to_string());
    }
    let salt = new_salt().to_vec();
    let key = derive_blocking(password, salt.clone()).await?;
    let verifier = seal(&key, VERIFIER_PLAIN)?;
    rewrite_notes(
        pool,
        true,
        |title, body| Ok((seal(&key, title)?, seal(&key, body)?)),
        MetaUpdate {
            encrypted: true,
            salt: Some(salt),
            verifier: Some(verifier),
        },
    )
    .await?;
    unlock_with(key);
    scrub(pool).await;
    Ok(())
}

/// Turn encryption off: needs the password, and leaves the notes readable in
/// the open (still never read by a model).
pub async fn disable_encryption(pool: &SqlitePool, password: &str) -> Result<(), String> {
    let key = verified_key(pool, password).await?;
    rewrite_notes(
        pool,
        false,
        |title, body| Ok((open(&key, title)?, open(&key, body)?)),
        MetaUpdate {
            encrypted: false,
            salt: None,
            verifier: None,
        },
    )
    .await?;
    lock();
    Ok(())
}

/// Change the password: every note is re-sealed under the new key.
pub async fn change_password(pool: &SqlitePool, old: &str, new: &str) -> Result<(), String> {
    check_new_password(new)?;
    let old_key = verified_key(pool, old).await?;
    let salt = new_salt().to_vec();
    let new_key = derive_blocking(new, salt.clone()).await?;
    let verifier = seal(&new_key, VERIFIER_PLAIN)?;
    rewrite_notes(
        pool,
        true,
        |title, body| {
            Ok((
                seal(&new_key, &open(&old_key, title)?)?,
                seal(&new_key, &open(&old_key, body)?)?,
            ))
        },
        MetaUpdate {
            encrypted: true,
            salt: Some(salt),
            verifier: Some(verifier),
        },
    )
    .await?;
    unlock_with(new_key);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{folders, notes, test_pool, VAULT};

    /// The session is process-wide, so tests that touch it must not overlap.
    static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    fn key(password: &str) -> Key {
        derive_key(password, b"0123456789abcdef").unwrap()
    }

    #[test]
    fn what_is_sealed_opens_with_the_same_key_only() {
        let k = key("correct horse");
        let sealed = seal(&k, "dear diary, ünïcode ✓").unwrap();
        assert!(sealed.starts_with("bv1:"));
        assert!(!sealed.contains("diary"));
        assert_eq!(open(&k, &sealed).unwrap(), "dear diary, ünïcode ✓");
        assert!(open(&key("wrong horse"), &sealed).is_err());
    }

    #[test]
    fn sealing_twice_gives_different_text_and_tampering_is_caught() {
        let k = key("pw-pw-pw-pw");
        assert_ne!(seal(&k, "same").unwrap(), seal(&k, "same").unwrap());
        let mut sealed = seal(&k, "same").unwrap();
        sealed.push('A');
        assert!(open(&k, &sealed).is_err());
        assert!(open(&k, "not sealed at all").is_err());
        assert_eq!(open(&k, &seal(&k, "").unwrap()).unwrap(), "");
    }

    #[test]
    fn the_same_password_and_salt_give_the_same_key() {
        assert_eq!(*key("a-password"), *key("a-password"));
        assert_ne!(*key("a-password"), *key("another-one"));
        assert_ne!(
            *derive_key("a-password", b"0123456789abcdef").unwrap(),
            *derive_key("a-password", b"fedcba9876543210").unwrap()
        );
    }

    #[test]
    fn the_key_is_only_there_while_unlocked_and_idle_locks_it() {
        let _g = SERIAL.blocking_lock();
        lock();
        assert_eq!(with_key(|_| Ok(())).unwrap_err(), LOCKED);
        unlock_with(key("a-password"));
        assert!(with_key(|_| Ok(())).is_ok());
        assert!(!lock_if_idle(Duration::from_secs(60)));
        assert!(is_unlocked());
        assert!(lock_if_idle(Duration::ZERO));
        assert!(!is_unlocked());
    }

    async fn vault_with_note(pool: &SqlitePool, title: &str, body: &str) -> String {
        let note = notes::create_note(pool, Some(VAULT), title).await.unwrap();
        notes::update(pool, &note.id, None, Some(body))
            .await
            .unwrap();
        note.id
    }

    async fn raw(pool: &SqlitePool, id: &str) -> (String, String, i64) {
        sqlx::query_as("SELECT title, body_md, encrypted FROM notes WHERE id = ?")
            .bind(id)
            .fetch_one(pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn turning_encryption_on_seals_the_notes_and_off_restores_them() {
        let _g = SERIAL.lock().await;
        lock();
        let pool = test_pool().await;
        let id = vault_with_note(&pool, "Secret title", "secret body").await;
        folders::create_folder(&pool, "Elsewhere", None)
            .await
            .unwrap();
        let other = notes::create_note(&pool, None, "Plain note").await.unwrap();

        enable_encryption(&pool, "long enough pw").await.unwrap();
        let (title, body, encrypted) = raw(&pool, &id).await;
        assert_eq!(encrypted, 1);
        assert!(!title.contains("Secret") && !body.contains("secret"));
        // Notes outside the vault are untouched.
        assert_eq!(raw(&pool, &other.id).await.2, 0);
        // While unlocked the note reads normally.
        assert_eq!(notes::get(&pool, &id).await.unwrap().body_md, "secret body");

        lock();
        assert!(!status(&pool).await.unwrap().unlocked);
        assert_eq!(notes::get(&pool, &id).await.unwrap_err(), LOCKED);

        assert!(unlock(&pool, "the wrong one").await.is_err());
        assert!(!is_unlocked());
        unlock(&pool, "long enough pw").await.unwrap();
        assert_eq!(notes::get(&pool, &id).await.unwrap().title, "Secret title");

        disable_encryption(&pool, "long enough pw").await.unwrap();
        let (title, body, encrypted) = raw(&pool, &id).await;
        assert_eq!(
            (title.as_str(), body.as_str(), encrypted),
            ("Secret title", "secret body", 0)
        );
        assert!(!is_unlocked());
        assert!(status(&pool).await.unwrap().unlocked);
    }

    #[tokio::test]
    async fn the_wrong_password_cannot_turn_encryption_off() {
        let _g = SERIAL.lock().await;
        lock();
        let pool = test_pool().await;
        let id = vault_with_note(&pool, "t", "b").await;
        enable_encryption(&pool, "long enough pw").await.unwrap();
        assert!(disable_encryption(&pool, "not the password").await.is_err());
        assert_eq!(raw(&pool, &id).await.2, 1);
        assert!(is_encrypted(&pool).await.unwrap());
    }

    #[tokio::test]
    async fn changing_the_password_reseals_everything() {
        let _g = SERIAL.lock().await;
        lock();
        let pool = test_pool().await;
        let id = vault_with_note(&pool, "t", "the body").await;
        enable_encryption(&pool, "first password").await.unwrap();
        assert!(change_password(&pool, "not it", "second password")
            .await
            .is_err());
        assert!(change_password(&pool, "first password", "short")
            .await
            .is_err());
        change_password(&pool, "first password", "second password")
            .await
            .unwrap();
        lock();
        assert!(unlock(&pool, "first password").await.is_err());
        unlock(&pool, "second password").await.unwrap();
        assert_eq!(notes::get(&pool, &id).await.unwrap().body_md, "the body");
    }

    #[tokio::test]
    async fn a_short_password_is_refused() {
        let _g = SERIAL.lock().await;
        lock();
        let pool = test_pool().await;
        assert!(enable_encryption(&pool, "short").await.is_err());
        assert!(!is_encrypted(&pool).await.unwrap());
    }

    #[tokio::test]
    async fn moving_a_note_into_an_open_vault_removes_what_a_model_could_reach() {
        let _g = SERIAL.lock().await;
        lock();
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "Private").await.unwrap();
        notes::update(&pool, &note.id, None, Some("some text"))
            .await
            .unwrap();
        crate::db::chunks::reindex_note(&pool, &note.id)
            .await
            .unwrap();
        let tag = crate::db::tags::create_tag(&pool, "private-ish")
            .await
            .unwrap();
        crate::db::tags::set_note_tags(&pool, &note.id, &[tag.id], "user")
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO filing_decisions (id, note_id, confidence, source, alternatives, at)
             VALUES ('d1', ?, 0.9, 'provider', '[]', 'now')",
        )
        .bind(&note.id)
        .execute(&pool)
        .await
        .unwrap();

        let moved = notes::move_note(&pool, &note.id, VAULT).await.unwrap();
        assert_eq!((moved.folder_id.as_str(), moved.encrypted), (VAULT, false));
        let chunks: i64 = sqlx::query_scalar("SELECT count(*) FROM chunks")
            .fetch_one(&pool)
            .await
            .unwrap();
        let decisions: i64 = sqlx::query_scalar("SELECT count(*) FROM filing_decisions")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!((chunks, decisions), (0, 0));
        // Its tags are gone (and the now-unused tag with them), and it does not
        // appear under "All notes".
        assert!(crate::db::tags::list(&pool).await.unwrap().is_empty());
        assert!(notes::list(&pool, None, None).await.unwrap().is_empty());
        assert_eq!(
            notes::list(&pool, Some(VAULT), None).await.unwrap().len(),
            1
        );
        // Editing it never brings the index back.
        notes::update(&pool, &note.id, None, Some("more text"))
            .await
            .unwrap();
        assert_eq!(
            crate::db::chunks::reindex_note(&pool, &note.id)
                .await
                .unwrap(),
            0
        );
        assert!(notes::in_vault(&pool, &note.id).await.unwrap());
        // Out again: it is a normal note, and can be indexed.
        let out = notes::move_note(&pool, &note.id, crate::db::GENERAL)
            .await
            .unwrap();
        assert!(!out.encrypted);
        assert!(
            crate::db::chunks::reindex_note(&pool, &note.id)
                .await
                .unwrap()
                > 0
        );
    }

    #[tokio::test]
    async fn moving_into_an_encrypted_vault_seals_and_needs_it_unlocked() {
        let _g = SERIAL.lock().await;
        lock();
        let pool = test_pool().await;
        enable_encryption(&pool, "long enough pw").await.unwrap();
        let note = notes::create_note(&pool, None, "Plain title")
            .await
            .unwrap();
        notes::update(&pool, &note.id, None, Some("plain body"))
            .await
            .unwrap();
        crate::db::versions::snapshot_if_changed(&pool, &note.id, "edit")
            .await
            .unwrap();

        // Locked: the move is refused and nothing changes.
        lock();
        assert_eq!(
            notes::move_note(&pool, &note.id, VAULT).await.unwrap_err(),
            LOCKED
        );
        assert_eq!(
            notes::get(&pool, &note.id).await.unwrap().folder_id,
            crate::db::GENERAL
        );

        unlock(&pool, "long enough pw").await.unwrap();
        let moved = notes::move_note(&pool, &note.id, VAULT).await.unwrap();
        assert!(moved.encrypted);
        let (title, body, encrypted) = raw(&pool, &note.id).await;
        assert!(!title.contains("Plain") && !body.contains("plain"));
        assert_eq!(encrypted, 1);
        let versions: i64 = sqlx::query_scalar("SELECT count(*) FROM note_versions")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(versions, 0);
        // It keeps no history from now on either.
        assert!(
            crate::db::versions::snapshot_if_changed(&pool, &note.id, "edit")
                .await
                .unwrap()
                .is_none()
        );

        // Out of the vault, opened again.
        let out = notes::move_note(&pool, &note.id, crate::db::GENERAL)
            .await
            .unwrap();
        assert_eq!(
            (out.title.as_str(), out.body_md.as_str(), out.encrypted),
            ("Plain title", "plain body", false)
        );
        assert_eq!(raw(&pool, &note.id).await.1, "plain body");
    }

    #[tokio::test]
    async fn a_note_made_in_an_encrypted_vault_is_sealed_and_listed_as_locked_when_locked() {
        let _g = SERIAL.lock().await;
        lock();
        let pool = test_pool().await;
        enable_encryption(&pool, "long enough pw").await.unwrap();
        let note = notes::create_note(&pool, Some(VAULT), "Diary")
            .await
            .unwrap();
        notes::update(&pool, &note.id, None, Some("dear diary"))
            .await
            .unwrap();
        let (title, body, encrypted) = raw(&pool, &note.id).await;
        assert!(!title.contains("Diary") && !body.contains("diary") && encrypted == 1);

        let open_list = notes::list(&pool, Some(VAULT), None).await.unwrap();
        assert_eq!(
            (open_list[0].title.as_str(), open_list[0].locked),
            ("Diary", false)
        );

        lock();
        let locked_list = notes::list(&pool, Some(VAULT), None).await.unwrap();
        assert_eq!(
            (locked_list[0].title.as_str(), locked_list[0].locked),
            ("Locked note", true)
        );
        // No writing to it, and no creating in it, while locked.
        assert_eq!(
            notes::update(&pool, &note.id, None, Some("x"))
                .await
                .unwrap_err(),
            LOCKED
        );
        assert_eq!(
            notes::create_note(&pool, Some(VAULT), "n")
                .await
                .unwrap_err(),
            LOCKED
        );
        // Skipping the index needs no key.
        assert_eq!(
            crate::db::chunks::reindex_note(&pool, &note.id)
                .await
                .unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn encrypting_drops_the_old_plaintext_history_and_index() {
        let _g = SERIAL.lock().await;
        lock();
        let pool = test_pool().await;
        let id = vault_with_note(&pool, "t", "plain history").await;
        crate::db::versions::snapshot_if_changed(&pool, &id, "edit")
            .await
            .unwrap();
        sqlx::query("INSERT INTO chunks (id, note_id, ordinal, text) VALUES ('c1', ?, 0, 'plain')")
            .bind(&id)
            .execute(&pool)
            .await
            .unwrap();
        enable_encryption(&pool, "long enough pw").await.unwrap();
        let versions: i64 = sqlx::query_scalar("SELECT count(*) FROM note_versions")
            .fetch_one(&pool)
            .await
            .unwrap();
        let chunks: i64 = sqlx::query_scalar("SELECT count(*) FROM chunks")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!((versions, chunks), (0, 0));
    }
}
