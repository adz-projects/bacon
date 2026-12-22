/** Options for the one-shot Critique card in the writing partner pane.
 *  When `factCheck` is checked (or the user asks to verify sources, fact-check,
 *  or check dates/figures/citations in their own words), the engine runs the
 *  `factcheck` variant with web search. Otherwise it runs the one-shot
 *  developmental critique. */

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

/** Build the conversational message sent to the `critique` cartridge. */
export function critiqueMessage(options: CritiqueOptions, typed: string): string {
  const rest = typed.trim();
  if (options.factCheck) {
    return rest
      ? `${rest} (Please also verify sources and fact-check.)`
      : 'Fact-check and verify sources.';
  }
  return rest;
}

/** Whether a user message in the partner chat kicked off a critique run. */
export function isCritiqueRequestText(text: string): boolean {
  const t = text.trim();
  return t === 'Critique this note.' || t.startsWith('Critique:');
}
