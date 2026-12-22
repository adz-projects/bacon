// "Paste as plain text" (Ctrl+Shift+V, or the right-click menu). The paste
// event that follows says nothing about which paste it is, and an ordinary
// paste of plain text reads markdown in it, so the request is noted here.

let until = 0;

/** The next paste, if it comes at once, is a plain one. */
export function expectPlainPaste(): void {
  until = Date.now() + 1000;
}

/** Whether this paste was asked for as plain text (asked once per paste). */
export function takePlainPaste(): boolean {
  const plain = Date.now() < until;
  until = 0;
  return plain;
}

export const plainPasteExpected = (): boolean => Date.now() < until;

export function isPlainPasteKey(e: KeyboardEvent): boolean {
  return (e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && e.key.toLowerCase() === 'v';
}
