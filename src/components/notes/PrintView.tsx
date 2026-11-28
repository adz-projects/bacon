import { createPortal } from 'react-dom';
import Markdown from '@/components/shared/Markdown';

/** The note laid out for print: its title and text, drawn with the shared
    markdown renderer into an element only print media shows (base.css,
    `@media print`). Mounted while a PDF is written, then removed. */
export default function PrintView({ title, body }: { title: string; body: string }) {
  return createPortal(
    <div className="print-root" aria-hidden="true">
      {title.trim() && <h1 className="print-title">{title.trim()}</h1>}
      <Markdown text={body} className="print-body" headingShift={0} />
    </div>,
    document.body
  );
}

/** Wait until the print layout is drawn with its fonts. */
export async function printLayoutReady(): Promise<void> {
  try {
    await document.fonts.ready;
  } catch {
    // Fonts that never load still print in a fallback face.
  }
  await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
  await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
}

/** Letter where it is the norm (US, Canada, Mexico, the Philippines), else A4. */
export function defaultPageSize(locale: string = navigator.language): 'letter' | 'a4' {
  return /-(US|CA|MX|PH)\b/i.test(locale) ? 'letter' : 'a4';
}
