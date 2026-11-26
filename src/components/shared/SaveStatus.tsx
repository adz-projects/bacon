import { useEffect } from 'react';
import { useNotesStore } from '@/stores/notesStore';

/** How the open note's last save went, at the right of the title bar:
    quiet when all is well, visible when it is not. "Saved" fades back to
    nothing after a moment; an error stays until the next save succeeds. */
export default function SaveStatus() {
  const note = useNotesStore((s) => s.currentNote);
  const saveState = useNotesStore((s) => s.saveState);
  const saveError = useNotesStore((s) => s.saveError);

  useEffect(() => {
    if (saveState !== 'saved') return;
    const timer = setTimeout(() => {
      if (useNotesStore.getState().saveState === 'saved') {
        useNotesStore.setState({ saveState: 'idle' });
      }
    }, 2000);
    return () => clearTimeout(timer);
  }, [saveState]);

  if (!note) return null;
  const text =
    saveState === 'saving'
      ? 'Saving…'
      : saveState === 'saved'
        ? 'Saved'
        : saveState === 'error'
          ? `Not saved — ${saveError ?? 'the save failed'}`
          : '';
  return (
    <span
      className={`save-status${saveState === 'error' ? ' save-error' : ''}`}
      aria-live="polite"
      title={text || undefined}
    >
      {text}
    </span>
  );
}
