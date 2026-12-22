// The note's markdown as the editor reads it: the same grammar as everywhere
// else in the app (`@/lib/footnotes`), without lang-markdown's extras — no
// tags closed as they are typed, no `~sub~`, `^sup^` or `:emoji:` that the
// rest of the app would show as text.

import { Prec, type Extension } from '@codemirror/state';
import { keymap } from '@codemirror/view';
import { Language, LanguageSupport } from '@codemirror/language';
import { markdownKeymap, markdownLanguage } from '@codemirror/lang-markdown';
import type { MarkdownParser } from '@lezer/markdown';
import { Footnotes, Lenient } from '@/lib/footnotes';

const language = new Language(
  markdownLanguage.data,
  (markdownLanguage.parser as MarkdownParser).configure([
    { remove: ['Subscript', 'Superscript', 'Emoji'] },
    Footnotes,
    Lenient,
  ]),
  [],
  'markdown'
);

export function noteMarkdown(): Extension {
  return new LanguageSupport(language, [Prec.high(keymap.of(markdownKeymap))]);
}
