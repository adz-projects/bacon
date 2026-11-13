import { ipc } from '@/lib/ipc';
import type { Citation } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useRouteStore } from '@/stores/routeStore';
import { useToastStore } from '@/stores/toastStore';

/** Open the note (scrolled to the cited passage) or source a citation points
    at, and show the notes view. Resolves true when something was opened. */
export async function openCitation(citation: Citation): Promise<boolean> {
  const notes = useNotesStore.getState();
  try {
    if (citation.note_id) {
      const text = await ipc.chunkText(citation.chunk_id).catch(() => '');
      if (text) await notes.openNoteAtPassage(citation.note_id, text);
      else await notes.openNote(citation.note_id);
    } else if (citation.source_id) {
      await notes.openSource(citation.source_id);
    } else {
      return false;
    }
    useRouteStore.getState().goto('notes');
    return true;
  } catch (e) {
    useToastStore.getState().show(String(e), 'warn');
    return false;
  }
}
