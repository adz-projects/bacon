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
      {error && <p className="form-error">{error}</p>}
      <button className="primary-btn" onClick={() => void save()} disabled={saving}>
        {saving ? 'Saving…' : 'Save'}
      </button>
    </>
  );
}
