import { useEffect, useState } from 'react';
import { ipc } from '@/lib/ipc';
import { isAndroid } from '@/lib/platform';
import { useConfigDraft } from './useConfigDraft';

/** The personal dictionary: words added from the editor's right-click menu,
    each removable. Loaded once when the panel opens. */
function PersonalDictionary() {
  const [words, setWords] = useState<string[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    void ipc
      .spellPersonalWords()
      .then(setWords)
      .catch((e) => setError(String(e)));
  }, []);

  const remove = (word: string) => {
    void ipc
      .spellRemoveWord(word)
      .then(() => setWords((w) => (w ? w.filter((x) => x !== word) : w)))
      .catch((e) => setError(String(e)));
  };

  if (error) return <p className="form-error">{error}</p>;
  if (!words) return <p className="hint">Loading your words…</p>;
  if (words.length === 0)
    return (
      <p className="hint">
        No words yet. Right-click a misspelling in a note and choose “Add to dictionary”.
      </p>
    );
  return (
    <ul className="personal-dictionary">
      {words.map((w) => (
        <li key={w}>
          <span>{w}</span>
          <button className="ghost-btn" onClick={() => remove(w)} aria-label={`Remove ${w}`}>
            Remove
          </button>
        </li>
      ))}
    </ul>
  );
}

export default function AppearancePanel() {
  const { draft, set, save, saving, error } = useConfigDraft();
  if (!draft) return null;
  const zoomSteps = Array.from({ length: 16 }, (_, i) => (i + 5) / 10);
  const zoomOptions = zoomSteps.includes(draft.zoom)
    ? zoomSteps
    : [...zoomSteps, draft.zoom].sort((a, b) => a - b);

  return (
    <>
      <h2>Appearance</h2>
      <div className="field">
        <label htmlFor="theme-select">Theme</label>
        <select
          id="theme-select"
          value={draft.theme}
          onChange={(e) => set('theme', e.target.value)}
        >
          <option value="dark">Dark (default)</option>
          <option value="light">Light</option>
          <option value="system">Follow system</option>
        </select>
        <span className="hint">
          Every colour is a theme token; both themes meet WCAG AA contrast for body text.
        </span>
      </div>
      <div className="field">
        <label htmlFor="theme-style-select">Style</label>
        <select
          id="theme-style-select"
          value={draft.theme_style}
          onChange={(e) => set('theme_style', e.target.value)}
        >
          <option value="classic">Classic (serif, warm)</option>
          <option value="modern">Modern (Open Sans, monochrome)</option>
          <option value="cli">80s CLI (P39 phosphor, monospace)</option>
        </select>
        <span className="hint">
          The page face and palette. Both styles come in dark and light; controls and chats keep
          their own faces.
        </span>
      </div>
      <div className="field">
        <label htmlFor="ribbon-position">Formatting ribbon</label>
        <select
          id="ribbon-position"
          value={draft.ribbon_position}
          onChange={(e) => set('ribbon_position', e.target.value)}
        >
          <option value="bottom">Bottom (floating, default)</option>
          <option value="top">Top (attached to the page)</option>
        </select>
        <span className="hint">
          Where the formatting controls sit while you edit a note. At the top it is a bar attached
          to the top of the page, like a word processor's ribbon.
        </span>
      </div>
      {!isAndroid() && (
        <div className="field">
          <label htmlFor="zoom-select">Page zoom</label>
          <select
            id="zoom-select"
            value={draft.zoom}
            onChange={(e) => set('zoom', Number(e.target.value))}
          >
            {zoomOptions.map((z) => (
              <option key={z} value={z}>
                {Math.round(z * 100)}%
              </option>
            ))}
          </select>
          <span className="hint">
            Scales the whole page — text and controls together — without changing the line length.
            Ctrl+= zooms in, Ctrl+- out, Ctrl+0 resets.
          </span>
        </div>
      )}
      <h3>While you type</h3>
      <label className="field-row" style={{ fontSize: '0.9rem' }}>
        <input
          type="checkbox"
          checked={draft.smart_quotes}
          onChange={(e) => set('smart_quotes', e.target.checked)}
        />
        Curly quotes (“ ” ‘ ’)
      </label>
      <label className="field-row" style={{ fontSize: '0.9rem' }}>
        <input
          type="checkbox"
          checked={draft.smart_ellipses}
          onChange={(e) => set('smart_ellipses', e.target.checked)}
        />
        Ellipses (... becomes …)
      </label>
      <label className="field-row" style={{ fontSize: '0.9rem' }}>
        <input
          type="checkbox"
          checked={draft.smart_dashes}
          onChange={(e) => set('smart_dashes', e.target.checked)}
        />
        Em and en dashes (-- becomes —, 1-2 becomes 1–2)
      </label>
      <p className="hint">
        Conversions happen as you type, never in code, links or web addresses, and each one is its
        own undo step. Turning dashes off keeps the escapes that stop a lone -- from underlining the
        line above.
      </p>
      {!isAndroid() && (
        <>
          <h3>Spelling</h3>
          <label className="field-row" style={{ fontSize: '0.9rem' }}>
            <input
              type="checkbox"
              checked={draft.spellcheck_enabled}
              onChange={(e) => set('spellcheck_enabled', e.target.checked)}
            />
            Check spelling as I type
          </label>
          <div className="field">
            <label htmlFor="spell-locale">Dictionary</label>
            <select
              id="spell-locale"
              value={draft.spellcheck_locale}
              onChange={(e) => set('spellcheck_locale', e.target.value)}
              disabled={!draft.spellcheck_enabled}
            >
              <option value="en-US">English (US)</option>
              <option value="en-GB">English (UK)</option>
            </select>
            <span className="hint">
              Misspellings get a wavy underline; right-click one for suggestions or to add it to
              your dictionary. Code, web addresses and links are never checked.
            </span>
          </div>
          <div className="field">
            <label>Your words</label>
            <PersonalDictionary />
          </div>
        </>
      )}
      {error && <p className="form-error">{error}</p>}
      <button className="primary-btn" onClick={() => void save()} disabled={saving}>
        {saving ? 'Saving…' : 'Save'}
      </button>
    </>
  );
}
