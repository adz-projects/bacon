/** Deep research in the writing partner pane (`commands/partner.rs`,
 *  `research_with_partner`). The chat keeps the question behind this prefix;
 *  the reply after it is the report, saved as a note of its own. */
export const RESEARCH_PREFIX = 'Research: ';

/** Whether a user message in the partner chat started a research run. */
export function isResearchRequestText(text: string): boolean {
  return text.trimStart().startsWith(RESEARCH_PREFIX);
}
