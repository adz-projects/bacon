// Pictures in notes. The page can read no file and fetches nothing: Rust
// hands every picture over as a data URL (`images.rs`). Bacon's own pictures
// (`bacon-image:…`) show by themselves; one on the web is fetched only when
// the user asks for it, so opening a note never calls out to a site.

import { ipc } from './ipc';

export type ImageKind = 'own' | 'inline' | 'web' | 'other';

export function imageKind(src: string): ImageKind {
  if (/^bacon-image:/.test(src)) return 'own';
  if (/^data:image\/(png|jpe?g|gif|webp);base64,/i.test(src)) return 'inline';
  if (/^https?:\/\//i.test(src)) return 'web';
  return 'other';
}

const KEEP = 40;
const loaded = new Map<string, string>();
const loading = new Map<string, Promise<string>>();

/** The picture as a data URL, if it is at hand already. */
export function knownImage(src: string): string | null {
  return imageKind(src) === 'inline' ? src : (loaded.get(src) ?? null);
}

export function loadImage(src: string): Promise<string> {
  const known = knownImage(src);
  if (known) return Promise.resolve(known);
  let wait = loading.get(src);
  if (!wait) {
    wait = ipc
      .loadImage(src)
      .then((url) => {
        loaded.set(src, url);
        const oldest = loaded.keys().next().value;
        if (loaded.size > KEEP && oldest !== undefined) loaded.delete(oldest);
        return url;
      })
      .finally(() => loading.delete(src));
    loading.set(src, wait);
  }
  return wait;
}

/** What stands in for a picture that is not showing. */
export function imageLabel(alt: string, src: string): string {
  const name = alt.trim();
  if (imageKind(src) !== 'web') return name ? `Picture: ${name}` : 'Picture';
  let site = '';
  try {
    site = new URL(src).hostname.replace(/^www\./, '');
  } catch {
    // Not an address after all: the words alone.
  }
  return `Show picture${name ? `: ${name}` : ''}${site ? ` (${site})` : ''}`;
}

const readBase64 = (blob: Blob): Promise<string> =>
  new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).replace(/^data:[^,]*,/, ''));
    reader.onerror = () => reject(new Error('Could not read that picture'));
    reader.readAsDataURL(blob);
  });

/** Word can only take PNG, JPEG and GIF, so anything else is kept as PNG. */
async function asKept(blob: Blob): Promise<Blob> {
  if (/^image\/(png|jpeg|gif)$/.test(blob.type)) return blob;
  const bitmap = await createImageBitmap(blob);
  const canvas = document.createElement('canvas');
  canvas.width = bitmap.width;
  canvas.height = bitmap.height;
  canvas.getContext('2d')?.drawImage(bitmap, 0, 0);
  bitmap.close();
  const png = await new Promise<Blob | null>((done) => canvas.toBlob(done, 'image/png'));
  if (!png) throw new Error('Could not read that picture');
  return png;
}

/** Keep a pasted picture for a note; the address to write in the note. */
export async function keepImage(noteId: string, blob: Blob): Promise<string> {
  return ipc.saveImage(noteId, await readBase64(await asKept(blob)));
}
