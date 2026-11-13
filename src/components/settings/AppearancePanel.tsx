import { useConfigDraft } from './useConfigDraft';

export default function AppearancePanel() {
  const { draft, set, save, saving, error } = useConfigDraft();
  if (!draft) return null;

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
      {error && <p className="form-error">{error}</p>}
      <button className="primary-btn" onClick={() => void save()} disabled={saving}>
        {saving ? 'Saving…' : 'Save'}
      </button>
    </>
  );
}
