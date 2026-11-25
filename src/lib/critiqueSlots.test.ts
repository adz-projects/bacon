import { describe, expect, it } from 'vitest';
import { extractFindingSlots, findHumanSlotRange, hasHumanSlot } from './critiqueSlots';

describe('hasHumanSlot & findHumanSlotRange', () => {
  it('detects and locates the [YOUR TURN: …] span inside inserted text', () => {
    const inserted = 'Before, [YOUR TURN: where you stood], after.';
    const doc = `Intro.\n\n${inserted}\n\nOutro.`;
    expect(hasHumanSlot(inserted)).toBe(true);
    expect(hasHumanSlot('Plain rewrite.')).toBe(false);
    const range = findHumanSlotRange(doc, 8, inserted);
    expect(range).not.toBeNull();
    expect(doc.slice(range!.from, range!.to)).toBe('[YOUR TURN: where you stood]');
  });

  it('finds the nearest occurrence when the hint shifted', () => {
    const inserted = '[YOUR TURN: detail]';
    const doc = 'First [YOUR TURN: detail] and second [YOUR TURN: detail].';
    const range = findHumanSlotRange(doc, 35, inserted);
    expect(range).toEqual({ from: 37, to: 56 });
  });
});

describe('extractFindingSlots', () => {
  it('extracts labelled blockquoted slots and ignores non-slot quotes', () => {
    const finding = [
      '**Critique · Fix 2: Say where you stood**',
      '',
      'Needs your own experience.',
      '',
      '_This one needs something only you can supply._',
      '',
      '**Voice - slot**',
      '',
      '> Line one [YOUR TURN: where you stood]',
      '> Line two.',
      '',
      '> Just a regular quote without a turn.',
    ].join('\n');

    expect(extractFindingSlots(finding)).toEqual([
      {
        label: 'Voice - slot',
        text: 'Line one [YOUR TURN: where you stood]\nLine two.',
      },
    ]);
  });
});
