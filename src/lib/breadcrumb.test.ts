import { describe, expect, it } from 'vitest';
import type { Folder } from './types';
import { breadcrumbFor } from './breadcrumb';

const f = (id: string, name: string, parent_id: string | null = null): Folder => ({
  id,
  name,
  parent_id,
  is_system: false,
});

const folders = [f('a', 'Research'), f('b', 'Papers', 'a'), f('c', 'Drafts', 'b'), f('z', 'Other')];

describe('breadcrumbFor', () => {
  it('runs from the top folder down to the note', () => {
    expect(breadcrumbFor(folders, 'c', 'My note')).toEqual([
      { folderId: 'a', label: 'Research' },
      { folderId: 'b', label: 'Papers' },
      { folderId: 'c', label: 'Drafts' },
      { folderId: null, label: 'My note' },
    ]);
  });

  it('is just the title for a note in a top-level folder with the folder before it', () => {
    expect(breadcrumbFor(folders, 'z', 'Hello')).toEqual([
      { folderId: 'z', label: 'Other' },
      { folderId: null, label: 'Hello' },
    ]);
  });

  it('calls an empty title Untitled, and leaves it out for a folder listing', () => {
    expect(breadcrumbFor(folders, 'a', '  ').slice(-1)[0]?.label).toBe('Untitled');
    expect(breadcrumbFor(folders, 'b', null)).toEqual([
      { folderId: 'a', label: 'Research' },
      { folderId: 'b', label: 'Papers' },
    ]);
  });

  it('copes with an unknown folder and with a cycle', () => {
    expect(breadcrumbFor(folders, 'nope', 'T')).toEqual([{ folderId: null, label: 'T' }]);
    expect(breadcrumbFor(folders, null, null)).toEqual([]);
    const loop = [f('x', 'X', 'y'), f('y', 'Y', 'x')];
    expect(breadcrumbFor(loop, 'x', 'T').length).toBeLessThanOrEqual(3);
  });
});
