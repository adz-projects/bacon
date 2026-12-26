import type { Conversation } from './types';

/** How a conversation is listed: by its first question. `unnamed` is the title
    it is made with, before it has one. */
export function conversationLabel(c: Conversation, unnamed: string): string {
  const title = c.title.trim();
  if (title && title !== unnamed.trim()) return title;
  return c.session_id ? 'Earlier chat' : 'New chat';
}

/** Whether a message in the transcript is a compile's request rather than a
    question (`commands/ask.rs::compile_request`, and its wording before). */
export function isCompileRequest(text: string): boolean {
  return /^Compile (“|the \d+ selected note)/.test(text.trim());
}
