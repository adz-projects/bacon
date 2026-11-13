// CodeMirror positions are UTF-16 code units; Bacon stores byte offsets
// end to end. These convert at the boundary so anchors survive Unicode.

const encoder = new TextEncoder();
const decoder = new TextDecoder();

export function toByteOffset(doc: string, pos: number): number {
  return encoder.encode(doc.slice(0, pos)).length;
}

export function fromByteOffset(doc: string, byteOffset: number): number {
  const bytes = encoder.encode(doc);
  return decoder.decode(bytes.slice(0, byteOffset)).length;
}
