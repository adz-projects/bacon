/** The critique brief's options, as the Critique card offers them. They go
    to the editor as the leading words of the message (`genre=memo
    stage=polish factcheck sketches=off`), the form kitty-critique's
    `parse_options` reads - it stops at the first word it does not know, so
    the options always come first and what the user typed after them. */

export type Genre = 'auto' | 'op-ed' | 'essay' | 'academic' | 'memo' | 'proposal' | 'other';
export type Stage = 'auto' | 'early' | 'revising' | 'polish';

export interface CritiqueOptions {
  genre: Genre;
  stage: Stage;
  factCheck: boolean;
  sketches: boolean;
}

export const DEFAULT_CRITIQUE_OPTIONS: CritiqueOptions = {
  genre: 'auto',
  stage: 'auto',
  factCheck: false,
  sketches: true,
};

export const GENRES: { value: Genre; label: string }[] = [
  { value: 'auto', label: 'Let the editor decide' },
  { value: 'op-ed', label: 'Op-ed' },
  { value: 'essay', label: 'Essay' },
  { value: 'academic', label: 'Academic' },
  { value: 'memo', label: 'Memo or email' },
  { value: 'proposal', label: 'Proposal or grant' },
  { value: 'other', label: 'Something else' },
];

export const STAGES: { value: Stage; label: string }[] = [
  { value: 'auto', label: 'Let the editor judge' },
  { value: 'early', label: 'Early draft (structure and argument)' },
  { value: 'revising', label: 'Revising (adds reader and altitude)' },
  { value: 'polish', label: 'Polish (everything, prose included)' },
];

/** The message a Critique click sends: the options, then what was typed. */
export function critiqueMessage(options: CritiqueOptions, typed: string): string {
  const words: string[] = [];
  if (options.genre !== 'auto') words.push(`genre=${options.genre}`);
  if (options.stage !== 'auto') words.push(`stage=${options.stage}`);
  if (options.factCheck) words.push('factcheck');
  if (!options.sketches) words.push('sketches=off');
  const rest = typed.trim();
  return [...words, rest].filter(Boolean).join(' ');
}
