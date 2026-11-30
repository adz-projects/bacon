import { useEffect, useState } from 'react';
import Dialog from '@/components/shared/Dialog';
import { ipc } from '@/lib/ipc';
import type { TagTarget } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';

/** What a tag is across the chosen items: on all of them, some, or none. */
type Mark = 'all' | 'some' | 'none';

function keyOf(t: TagTarget): string {
  return `${t.kind}:${t.id}`;
}

/** Tags for one or several notes and sources from the notes list (and for a
    source from its viewer). Each tag shows whether every item carries it,
    some do (–), or none; clicking cycles it to on-for-all / off-for-all, and
    a tag left at "some" is not touched. New tags are made only on Save. */
export default function ItemTagsDialog({
  items,
  onClose,
}: {
  items: TagTarget[];
  onClose: () => void;
}) {
  const tags = useNotesStore((s) => s.tags);
  const createTag = useNotesStore((s) => s.createTag);
  const refreshLists = useNotesStore((s) => s.refreshLists);
  const [initial, setInitial] = useState<Map<string, Mark> | null>(null);
  const [marks, setMarks] = useState<Map<string, Mark>>(new Map());
  const [newTags, setNewTags] = useState<string[]>([]);
  const [newTag, setNewTag] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    let live = true;
    ipc
      .tagsForItems(items)
      .then((held) => {
        if (!live) return;
        const counts = new Map<string, number>();
        for (const t of items) {
          for (const id of held[keyOf(t)] ?? []) counts.set(id, (counts.get(id) ?? 0) + 1);
        }
        const m = new Map<string, Mark>();
        for (const [id, n] of counts) m.set(id, n === items.length ? 'all' : 'some');
        setInitial(m);
        setMarks(new Map(m));
      })
      .catch((e: unknown) => live && setError(String(e)));
    return () => {
      live = false;
    };
  }, [items]);

  const markOf = (id: string): Mark => marks.get(id) ?? 'none';
  const toggle = (id: string) =>
    setMarks((prev) => {
      const next = new Map(prev);
      next.set(id, markOf(id) === 'all' ? 'none' : 'all');
      return next;
    });

  const addTag = () => {
    const name = newTag.trim();
    if (!name) return;
    const lower = name.toLowerCase();
    const existing = tags.find((t) => t.name.toLowerCase() === lower);
    if (existing) {
      setMarks((prev) => new Map(prev).set(existing.id, 'all'));
    } else if (!newTags.some((n) => n.toLowerCase() === lower)) {
      setNewTags((prev) => [...prev, name]);
    }
    setNewTag('');
  };

  const save = async () => {
    if (!initial) return;
    setSaving(true);
    setError(null);
    try {
      const add: string[] = [];
      const remove: string[] = [];
      for (const tag of tags) {
        const before = initial.get(tag.id) ?? 'none';
        const after = markOf(tag.id);
        if (after === before) continue;
        if (after === 'all') add.push(tag.id);
        else if (after === 'none') remove.push(tag.id);
      }
      for (const name of newTags) add.push((await createTag(name)).id);
      if (add.length > 0 || remove.length > 0) {
        await ipc.editItemTags(items, add, remove);
        await refreshLists();
      }
      onClose();
    } catch (e) {
      setError(String(e));
      setSaving(false);
    }
  };

  const title = items.length === 1 ? 'Tags' : `Tags for ${items.length} items`;
  return (
    <Dialog title={title} onClose={onClose}>
      {items.length > 1 && (
        <p className="hint" style={{ marginTop: 0 }}>
          A tag marked – is on some of them; it is left as it is unless you click it.
        </p>
      )}
      <div>
        {tags.map((tag) => {
          const m = markOf(tag.id);
          return (
            <button
              key={tag.id}
              className={`tag-chip${m === 'all' ? ' selected' : ''}${m === 'some' ? ' partial' : ''}`}
              onClick={() => toggle(tag.id)}
              aria-pressed={m === 'all' ? true : m === 'some' ? 'mixed' : false}
              disabled={!initial}
            >
              {m === 'some' ? '– ' : ''}
              {tag.name}
            </button>
          );
        })}
        {newTags.map((name) => (
          <span key={name} className="tag-chip selected">
            {name}
            <button
              aria-label={`Remove new tag ${name}`}
              onClick={() => setNewTags((prev) => prev.filter((n) => n !== name))}
            >
              ✕
            </button>
          </span>
        ))}
        {tags.length === 0 && newTags.length === 0 && (
          <p className="hint">No tags yet — add one below.</p>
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
          data-autofocus
        />
        <button type="submit" className="ghost-btn">
          Add
        </button>
      </form>
      {error && <p className="form-error">{error}</p>}
      <div className="form-actions">
        <button className="primary-btn" onClick={() => void save()} disabled={saving || !initial}>
          {saving ? 'Saving…' : 'Save tags'}
        </button>
        <button className="ghost-btn" data-close onClick={onClose}>
          Cancel
        </button>
      </div>
    </Dialog>
  );
}
