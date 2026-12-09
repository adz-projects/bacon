import { describe, expect, it } from 'vitest';
import {
  claimsNoteWritten,
  critiqueFindingCount,
  splitCommentEdits,
  splitDrafts,
  streamingAskFenceStatus,
  streamingCommentFenceStatus,
  streamingCommentProse,
  streamingPartnerFenceStatus,
  streamingProse,
} from './draft';

describe('splitDrafts', () => {
  it('returns plain prose as one segment', () => {
    expect(splitDrafts('Just a plan.')).toEqual([{ kind: 'prose', text: 'Just a plan.' }]);
    expect(splitDrafts('')).toEqual([]);
    expect(splitDrafts('   \n  ')).toEqual([]);
  });

  it('splits prose around a draft fence', () => {
    const text = 'Here is the draft:\n```draft\n# Title\n\nBody.\n```\nWhat I did.';
    expect(splitDrafts(text)).toEqual([
      { kind: 'prose', text: 'Here is the draft:\n' },
      { kind: 'draft', text: '# Title\n\nBody.' },
      { kind: 'prose', text: '\nWhat I did.' },
    ]);
  });

  it('takes the label case-insensitively and trims trailing newlines only', () => {
    expect(splitDrafts('```DRAFT\na\nb\n\n```')).toEqual([{ kind: 'draft', text: 'a\nb' }]);
  });

  it('keeps other fences in the prose', () => {
    const text = 'Look:\n```rust\nfn a() {}\n```\n```draft\nthe body\n```';
    expect(splitDrafts(text)).toEqual([
      { kind: 'prose', text: 'Look:\n```rust\nfn a() {}\n```\n' },
      { kind: 'draft', text: 'the body' },
    ]);
  });

  it('leaves an unclosed draft fence as prose while it streams', () => {
    const text = 'Writing it now:\n```draft\n# Title\n\nHalf a para';
    expect(splitDrafts(text)).toEqual([{ kind: 'prose', text }]);
  });

  it('drops an empty draft but keeps the prose', () => {
    expect(splitDrafts('Before\n```draft\n\n```\nAfter')).toEqual([
      { kind: 'prose', text: 'Before\n' },
      { kind: 'prose', text: '\nAfter' },
    ]);
  });

  it('handles several drafts in one reply', () => {
    const text = '```draft\none\n```\nmid\n```draft\ntwo\n```';
    expect(splitDrafts(text)).toEqual([
      { kind: 'draft', text: 'one' },
      { kind: 'prose', text: '\nmid\n' },
      { kind: 'draft', text: 'two' },
    ]);
  });

  it('keeps nested code blocks and CRLF intact inside a draft', () => {
    const nested = 'Intro\n```draft\n# Guide\n\n```rust\nfn main() {}\n```\n\nDone.\n```\nOutro';
    expect(splitDrafts(nested)).toEqual([
      { kind: 'prose', text: 'Intro\n' },
      { kind: 'draft', text: '# Guide\n\n```rust\nfn main() {}\n```\n\nDone.' },
      { kind: 'prose', text: '\nOutro' },
    ]);

    const fourTicks = '````draft\n```\nplain\n```\n````';
    expect(splitDrafts(fourTicks)).toEqual([{ kind: 'draft', text: '```\nplain\n```' }]);

    const crlf = '```draft\r\nLine 1\r\nLine 2\r\n```\r\n';
    expect(splitDrafts(crlf)).toEqual([{ kind: 'draft', text: 'Line 1\r\nLine 2' }]);
  });

  it('ignores inline triple backticks inside prose', () => {
    const text = 'Mentioning ```draft inline is not a block.\n```draft\nReal\n```';
    expect(splitDrafts(text)).toEqual([
      { kind: 'prose', text: 'Mentioning ```draft inline is not a block.\n' },
      { kind: 'draft', text: 'Real' },
    ]);
  });
});

describe('new-note blocks', () => {
  it('are their own kind, apart from drafts written into the note', () => {
    const segs = splitDrafts('Here.\n```newnote\n# Plan\nBody\n```\nDone.');
    expect(segs.map((s) => s.kind)).toEqual(['prose', 'newnote', 'prose']);
  });
});

describe('a critique run', () => {
  const run =
    '```critique-notes\nP1 | map\n```\n# Editorial memo: Essay\n\nStrong.\n\n' +
    '```bacon-critique\n{"findings":[{"bucket":"fix"},{"bucket":"nice"}]}\n```\n';

  it('splits into hidden working, the memo, and the findings', () => {
    const segs = splitDrafts(run);
    expect(segs.map((s) => s.kind)).toEqual(['notes', 'prose', 'critique']);
    expect(segs[1].text).toContain('# Editorial memo: Essay');
    expect(critiqueFindingCount(segs[2].text)).toBe(2);
    expect(critiqueFindingCount('[{"a":1}]')).toBe(1);
    expect(critiqueFindingCount('{oops')).toBe(0);
  });

  it('streams as prose only: working, findings and half-written fences hidden', () => {
    expect(streamingProse('```critique-notes\nP1 | map, still')).toBe('');
    expect(streamingProse(run)).toBe('# Editorial memo: Essay\n\nStrong.\n\n');
    expect(streamingProse('Memo text.\n```bacon-crit')).toBe('Memo text.\n');
    expect(streamingProse('Memo.\n```bacon-critique\n{"findings":')).toBe('Memo.\n');
    // A draft still streaming is hidden too, as before.
    expect(streamingProse('Plan.\n```draft\n# Title')).toBe('Plan.\n');
    expect(streamingProse('Plain prose.')).toBe('Plain prose.');
  });
});

describe('a revision', () => {
  const edits = '<<<<<<< SEARCH\nOne.\n=======\nUno.\n>>>>>>> REPLACE\n';

  it('shows its edits block as a line, like a draft', () => {
    const segs = splitDrafts(`Changed one line.\n\`\`\`edits\n${edits}\`\`\`\nNothing else.`);
    expect(segs.map((s) => s.kind)).toEqual(['prose', 'draft', 'prose']);
  });

  it('hides its edits while they stream, fenced or bare', () => {
    expect(streamingProse('Changing it.\n```edits\n<<<<<<< SEARCH\nOn')).toBe('Changing it.\n');
    expect(streamingProse(`Changing it.\n${edits}`)).toBe('Changing it.\n');
  });
});

describe('comment edit blocks', () => {
  it('strips single and labelled edit fences while keeping prose and normal code fences', () => {
    const reply =
      'Here are two options.\n```edit Tighter\nShort line.\n```\n```edit: Softer\nGentle line.\n```\n```rust\nfn ok() {}\n```\nDone.';
    const res = splitCommentEdits(reply);
    expect(res.editCount).toBe(2);
    expect(res.prose).toContain('Here are two options.');
    expect(res.prose).toContain('```rust\nfn ok() {}\n```');
    expect(res.prose).toContain('Done.');
    expect(res.prose).not.toContain('Short line.');
    expect(res.prose).not.toContain('Gentle line.');
  });

  it('hides an in-progress edit fence while streaming', () => {
    expect(streamingCommentProse('Why:\n```edit Tighter\nHalf')).toBe('Why:');
    expect(streamingCommentProse('Why:\n```ed')).toBe('Why:');
  });

  it('reports live status labels for streaming partner, comment, and ask fences', () => {
    expect(streamingPartnerFenceStatus('```draft\n# Hi')).toBe('Writing your note…');
    expect(streamingPartnerFenceStatus('Plan\n<<<<<<< SEARCH\nA')).toBe('Writing revisions…');
    expect(streamingPartnerFenceStatus('```critique-notes\nP1')).toBe(
      'Mapping structure and lenses…'
    );
    expect(streamingPartnerFenceStatus('Memo\n```bacon-critique\n{"findings":')).toBe(
      'Preparing margin comments and edit sketches…'
    );
    expect(streamingCommentFenceStatus('Why:\n```edit Tighter\nHalf')).toBe(
      'Drafting “Tighter” edit…'
    );
    expect(streamingCommentFenceStatus('Why:\n```edit Tight')).toBe('Drafting proposed edit…');
    expect(streamingAskFenceStatus('Done.\n```bacon-actions\n[{"op":')).toBe(
      'Organizing your library…'
    );
    expect(streamingAskFenceStatus('Done.\n````bacon-actions\n```json\n[]\n```\n[{"op":')).toBe(
      'Organizing your library…'
    );
    expect(streamingAskFenceStatus('Done.\n```bacon-actions\n[]\n```\nAfter.')).toBeNull();
  });
});

describe('claimsNoteWritten', () => {
  it('catches a chat reply that says the note was changed', () => {
    expect(claimsNoteWritten("I've updated the opening paragraph to lead with the claim.")).toBe(
      true
    );
    expect(claimsNoteWritten('I have added a conclusion that ties it back.')).toBe(true);
    expect(claimsNoteWritten('I rewrote the second section of the note.')).toBe(true);
    expect(claimsNoteWritten('Done — the note now opens with the anecdote.')).toBe(true);
    expect(claimsNoteWritten('The changes have been applied.')).toBe(true);
  });

  it('leaves planning talk and proposals alone', () => {
    expect(claimsNoteWritten('Want me to update the note? Press Revise.')).toBe(false);
    expect(claimsNoteWritten('> I have updated my will.\n\nThat line is strong.')).toBe(false);
  });

  it('ignores replies that carry a written block', () => {
    expect(claimsNoteWritten("I've updated it.\n\n```draft\nNew text\n```")).toBe(false);
  });
});
