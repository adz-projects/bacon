import { useState } from 'react';
import Dialog from '@/components/shared/Dialog';
import { useConfigStore } from '@/stores/configStore';
import { useNotesStore } from '@/stores/notesStore';

export default function TagsEditor({ onClose }: { onClose: () => void }) {
  const tags = useNotesStore((s) => s.tags);
  const currentTags = useNotesStore((s) => s.currentTags);
  const setCurrentTags = useNotesStore((s) => s.setCurrentTags);
  const createTag = useNotesStore((s) => s.createTag);
  const authorTag = useConfigStore((s) => s.config?.author_context_tag?.trim() ?? '');

  const [selected, setSelected] = useState<Set<string>>(new Set(currentTags.map((t) => t.id)));
  // New tags are held as names and only created on Save, so a tag never
  // exists unless it is attached to this note — cancelling leaves no orphan.
  const [newTags, setNewTags] = useState<string[]>([]);
  const [newTag, setNewTag] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const toggle = (id: string) =>
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  const addTag = () => {
    const name = newTag.trim();
    if (!name) return;
    const lower = name.toLowerCase();
    const existing = tags.find((t) => t.name.toLowerCase() === lower);
    if (existing) {
      setSelected((prev) => new Set(prev).add(existing.id));
    } else if (!newTags.some((n) => n.toLowerCase() === lower)) {
      setNewTags((prev) => [...prev, name]);
    }
    setNewTag('');
  };

  const removeNewTag = (name: string) => setNewTags((prev) => prev.filter((n) => n !== name));

  const authorTagObj = authorTag
    ? tags.find((t) => t.name.toLowerCase() === authorTag.toLowerCase())
    : undefined;
  const authorActive = authorTag
    ? authorTagObj
      ? selected.has(authorTagObj.id)
      : newTags.some((n) => n.toLowerCase() === authorTag.toLowerCase())
    : false;

  const toggleAuthorContext = () => {
    if (!authorTag) return;
    if (authorTagObj) {
      toggle(authorTagObj.id);
    } else if (authorActive) {
      setNewTags((prev) => prev.filter((n) => n.toLowerCase() !== authorTag.toLowerCase()));
    } else {
      setNewTags((prev) => [...prev, authorTag]);
    }
  };

  const save = async () => {
    setSaving(true);
    setError(null);
    try {
      const ids = new Set(selected);
      for (const name of newTags) {
        const tag = await createTag(name);
        ids.add(tag.id);
      }
      await setCurrentTags([...ids]);
      onClose();
    } catch (e) {
      setError(String(e));
      setSaving(false);
    }
  };

  return (
    <Dialog title="Tags" onClose={onClose}>
      {authorTag && (
        <div className="author-context-toggle">
          <button
            type="button"
            className={`tag-chip${authorActive ? ' selected' : ''}`}
            onClick={toggleAuthorContext}
            aria-pressed={authorActive}
          >
            {authorActive ? '✓ ' : ''}Use as author context (#{authorTag})
          </button>
          <p className="hint" style={{ margin: '0.25rem 0 0.65rem' }}>
            Calibrates Partner, Critique, and Comments to your style, priorities, and orientation —
            never copied for topic content.
          </p>
        </div>
      )}
      <div>
        {tags.map((tag) => (
          <button
            key={tag.id}
            className={`tag-chip${selected.has(tag.id) ? ' selected' : ''}`}
            onClick={() => toggle(tag.id)}
            aria-pressed={selected.has(tag.id)}
          >
            {tag.name}
          </button>
        ))}
        {newTags.map((name) => (
          <span key={name} className="tag-chip selected">
            {name}
            <button aria-label={`Remove new tag ${name}`} onClick={() => removeNewTag(name)}>
              ✕
            </button>
          </span>
        ))}
        {tags.length === 0 && newTags.length === 0 && (
          <p className="hint">No tags yet — add one below. Tags are saved with this note.</p>
        )}
      </div>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          addTag();
        }}
        className="field-row"
        style={{ marginTop: '0.75rem' }}
      >
        <input
          value={newTag}
          onChange={(e) => setNewTag(e.target.value)}
          placeholder="New tag…"
          aria-label="New tag name"
          style={{ flex: 1 }}
        />
        <button type="submit" className="ghost-btn">
          Add
        </button>
      </form>
      {error && <p className="form-error">{error}</p>}
      <div className="form-actions">
        <button className="primary-btn" onClick={() => void save()} disabled={saving}>
          {saving ? 'Saving…' : 'Save tags'}
        </button>
        <button className="ghost-btn" data-close onClick={onClose}>
          Cancel
        </button>
      </div>
    </Dialog>
  );
}
