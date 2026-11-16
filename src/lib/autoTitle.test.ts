import { describe, expect, it } from 'vitest';
import { openingTitleLine } from './autoTitle';

describe('openingTitleLine', () => {
  it('takes a heading or a bold line at the top of the note', () => {
    expect(openingTitleLine('# Trip plans\nday one')).toEqual({
      line: '# Trip plans',
      complete: true,
    });
    expect(openingTitleLine('\n**Budget**\n')).toEqual({ line: '**Budget**', complete: true });
  });

  it('waits until the writer has moved past the line', () => {
    expect(openingTitleLine('# Trip pl')).toEqual({ line: '# Trip pl', complete: false });
  });

  it('ignores an opening line that is plain text or only partly bold', () => {
    expect(openingTitleLine('Just text\n')).toBeNull();
    expect(openingTitleLine('**Bold** and not\n')).toBeNull();
    expect(openingTitleLine('')).toBeNull();
  });
});
