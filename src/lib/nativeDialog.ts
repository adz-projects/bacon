// The native file dialogs (tauri-plugin-dialog), with a breadcrumb in
// bacon.log before and after each one. The dialog runs Windows shell code
// (and any shell extensions) inside Bacon, and plugin commands bypass the
// app's own IPC breadcrumbs, so this is the only record that one was open.
import {
  open as openDialog,
  save as saveDialog,
  type OpenDialogOptions,
  type SaveDialogOptions,
} from '@tauri-apps/plugin-dialog';

import { ipc } from '@/lib/ipc';

/** Never lets a failed log line stop the dialog. */
async function note(event: string): Promise<void> {
  try {
    await ipc.logBreadcrumb(event);
  } catch {
    // Logging is best effort.
  }
}

function picked(result: unknown): string {
  if (result == null) return 'cancelled';
  return Array.isArray(result) ? `${result.length} picked` : '1 picked';
}

export async function open<T extends OpenDialogOptions>(options?: T) {
  const kind = options?.directory ? 'folder' : 'file';
  await note(`open ${kind} dialog shown`);
  try {
    const result = await openDialog(options);
    await note(`open ${kind} dialog closed (${picked(result)})`);
    return result;
  } catch (e) {
    await note(`open ${kind} dialog failed`);
    throw e;
  }
}

export async function save(options?: SaveDialogOptions) {
  await note('save dialog shown');
  try {
    const result = await saveDialog(options);
    await note(`save dialog closed (${picked(result)})`);
    return result;
  } catch (e) {
    await note('save dialog failed');
    throw e;
  }
}
