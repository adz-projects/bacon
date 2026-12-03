import { describe, expect, it } from 'vitest';
import type { Folder } from './types';
import { ROOT_DROP, canDrop, canDropTaxonomy, isInside, validParents, type DragItem } from './dnd';

// General (ordinary, protected), A > B > C, and an unrelated D.
const folders: Folder[] = [
  { id: 'general', parent_id: null, name: 'General', is_system: false },
  { id: 'a', parent_id: null, name: 'A', is_system: false },
  { id: 'b', parent_id: 'a', name: 'B', is_system: false },
  { id: 'c', parent_id: 'b', name: 'C', is_system: false },
  { id: 'd', parent_id: null, name: 'D', is_system: false },
];

const folder = (id: string): DragItem => {
  const f = folders.find((x) => x.id === id)!;
  return { kind: 'folder', id, label: f.name, fromId: f.parent_id };
};

describe('isInside', () => {
  it('is true for the folder itself and its descendants', () => {
    expect(isInside(folders, 'a', 'a')).toBe(true);
    expect(isInside(folders, 'c', 'a')).toBe(true);
    expect(isInside(folders, 'a', 'c')).toBe(false);
    expect(isInside(folders, 'd', 'a')).toBe(false);
  });

  it('terminates on a cycle', () => {
    const cyclic: Folder[] = [
      { id: 'x', parent_id: 'y', name: 'X', is_system: false },
      { id: 'y', parent_id: 'x', name: 'Y', is_system: false },
    ];
    expect(isInside(cyclic, 'x', 'z')).toBe(false);
  });
});

describe('canDrop — folders', () => {
  it('allows moving into an unrelated folder', () => {
    expect(canDrop(folder('b'), 'd', folders)).toBe(true);
    expect(canDrop(folder('d'), 'a', folders)).toBe(true);
  });

  it('refuses itself, its own subtree and its current parent', () => {
    expect(canDrop(folder('a'), 'a', folders)).toBe(false);
    expect(canDrop(folder('a'), 'c', folders)).toBe(false);
    expect(canDrop(folder('b'), 'a', folders)).toBe(false);
  });

  it('allows the top level only for nested folders', () => {
    expect(canDrop(folder('b'), ROOT_DROP, folders)).toBe(true);
    expect(canDrop(folder('a'), ROOT_DROP, folders)).toBe(false);
  });

  it('refuses an unknown target', () => {
    expect(canDrop(folder('a'), 'nope', folders)).toBe(false);
  });

  it('lists the valid parents for the keyboard path', () => {
    expect(
      validParents(
        folders.find((f) => f.id === 'b')!,
        folders
      ).map((f) => f.id)
    ).toEqual(['general', 'd']);
  });
});

describe('canDrop — notes and sources', () => {
  const note: DragItem = { kind: 'note', id: 'n1', label: 'Note', fromId: 'a' };

  it('allows any other folder', () => {
    expect(canDrop(note, 'b', folders)).toBe(true);
    expect(canDrop(note, 'general', folders)).toBe(true);
  });

  it('refuses its own folder and the top-level zone', () => {
    expect(canDrop(note, 'a', folders)).toBe(false);
    expect(canDrop(note, ROOT_DROP, folders)).toBe(false);
  });

  it('applies the same rules to sources', () => {
    const source: DragItem = { kind: 'source', id: 's1', label: 'Paper', fromId: 'd' };
    expect(canDrop(source, 'a', folders)).toBe(true);
    expect(canDrop(source, 'd', folders)).toBe(false);
  });

  it('allows taxonomy drops for non-vault notes and sources, never folders or vault', () => {
    const source: DragItem = { kind: 'source', id: 's1', label: 'Paper', fromId: 'd' };
    const vaulted: DragItem = { kind: 'note', id: 'nv', label: 'Secret', fromId: 'vault' };
    expect(canDropTaxonomy(note)).toBe(true);
    expect(canDropTaxonomy(source)).toBe(true);
    expect(canDropTaxonomy(folder('a'))).toBe(false);
    expect(canDropTaxonomy(vaulted)).toBe(false);
  });
});

describe('canDrop — the vault', () => {
  const withVault: Folder[] = [
    ...folders,
    { id: 'vault', parent_id: null, name: 'Vault', is_system: true },
  ];

  it('takes notes, and nothing else', () => {
    const note: DragItem = { kind: 'note', id: 'n1', label: 'Note', fromId: 'a' };
    const source: DragItem = { kind: 'source', id: 's1', label: 'Paper', fromId: 'a' };
    expect(canDrop(note, 'vault', withVault)).toBe(true);
    expect(canDrop(source, 'vault', withVault)).toBe(false);
    expect(canDrop(folder('a'), 'vault', withVault)).toBe(false);
  });

  it('is not offered as a parent for a folder', () => {
    const b = withVault.find((f) => f.id === 'b')!;
    expect(validParents(b, withVault).some((f) => f.id === 'vault')).toBe(false);
  });
});
