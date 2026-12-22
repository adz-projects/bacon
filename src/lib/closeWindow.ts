// Closing a window saves the open note first. The page takes over the close
// request, saves, and then destroys the window itself; when the note cannot be
// saved the window stays and says why.

import { getCurrentWindow } from '@tauri-apps/api/window';
import type { UnlistenFn } from '@tauri-apps/api/event';
import { ipc } from '@/lib/ipc';
import { isAndroid } from '@/lib/platform';
import { useNotesStore } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';

/** The longest a close waits for the save before it asks. */
const CLOSE_SAVE_MS = 10_000;

/** Save the open note, and a version of it, before the window goes. */
export async function saveBeforeClose(): Promise<void> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error('saving is taking too long')), CLOSE_SAVE_MS);
  });
  try {
    await Promise.race([useNotesStore.getState().flushEditor(), late]);
    const { currentNote, dirty } = useNotesStore.getState();
    if (currentNote && dirty) {
      await Promise.race([ipc.snapshotNote(currentNote.id), late]).catch(() => {});
    }
  } finally {
    clearTimeout(timer);
  }
}

export async function installCloseGuard(): Promise<UnlistenFn> {
  if (isAndroid()) return () => {};
  const win = getCurrentWindow();
  return win.onCloseRequested(async (event) => {
    void ipc.ackClose().catch(() => {});
    try {
      await saveBeforeClose();
    } catch (e) {
      event.preventDefault();
      useToastStore
        .getState()
        .show(`This note could not be saved, so the window stays open: ${String(e)}`, 'warn', {
          label: 'Close without saving',
          run: () => void win.destroy(),
        });
    }
  });
}
