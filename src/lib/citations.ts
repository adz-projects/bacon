import { ipc } from '@/lib/ipc';
import type { Citation } from '@/lib/types';
import { useNavStore, type Place } from '@/stores/navStore';
import { useNotesStore } from '@/stores/notesStore';
import { useRouteStore } from '@/stores/routeStore';
import { useToastStore } from '@/stores/toastStore';

/** Where the user is reading now, if it is a note or a source. */
function currentPlace(): Place | null {
  const { currentNote, currentSource } = useNotesStore.getState();
  if (currentNote) return { kind: 'note', id: currentNote.id, title: currentNote.title };
  if (currentSource) return { kind: 'source', id: currentSource.id, title: currentSource.title };
  return null;
}

/** Open the note (scrolled to the cited passage) or source a citation points
    at, and show the notes view. Where the user was goes on the back stack
    (the title bar's Back). Resolves true when something was opened. */
export async function openCitation(citation: Citation): Promise<boolean> {
  const notes = useNotesStore.getState();
  const from = currentPlace();
  const targetId = citation.note_id ?? citation.source_id;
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
    if (from && from.id !== targetId) useNavStore.getState().push(from);
    useRouteStore.getState().goto('notes');
    return true;
  } catch (e) {
    useToastStore.getState().show(String(e), 'warn');
    return false;
  }
}

/** Open a cited note in a window of its own (sources open here). */
export async function openCitationInNewWindow(citation: Citation): Promise<void> {
  if (!citation.note_id) {
    await openCitation(citation);
    return;
  }
  try {
    await ipc.newWindow(citation.note_id);
  } catch (e) {
    useToastStore.getState().show(String(e), 'warn');
  }
}

/** Back: return to the last place a citation took the user from. */
export async function goBack(): Promise<void> {
  const nav = useNavStore.getState();
  const place = nav.pop();
  if (!place) return;
  const notes = useNotesStore.getState();
  try {
    if (place.kind === 'note') await notes.openNote(place.id);
    else await notes.openSource(place.id);
    useRouteStore.getState().goto('notes');
  } catch {
    nav.forget(place.id);
    useToastStore
      .getState()
      .show(`“${place.title || 'Untitled'}” can no longer be opened.`, 'warn');
  }
}

/** A cited passage's text, fetched once per chunk for the hover card. */
const passages = new Map<string, Promise<string>>();
export function citedPassage(chunkId: string): Promise<string> {
  let found = passages.get(chunkId);
  if (!found) {
    found = ipc.chunkText(chunkId).catch(() => {
      passages.delete(chunkId);
      return '';
    });
    passages.set(chunkId, found);
  }
  return found;
}
