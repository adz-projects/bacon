// @vitest-environment happy-dom
// Find and replace read the note as it looks, not as it is written.
import { describe, expect, it } from 'vitest';
import { EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { SearchQuery, findNext, replaceAll, replaceNext, setSearchQuery } from '@codemirror/search';
import { noteMarkdown } from './language';
import { visibleSearch } from './visibleSearch';
import { keepRunsWhole } from './wholeRuns';

function open(doc: string, search: string, replace = '', more = {}) {
  const view = new EditorView({
    state: EditorState.create({
      doc,
      extensions: [noteMarkdown(), keepRunsWhole, visibleSearch()],
    }),
    parent: document.body,
  });
  view.dispatch({ effects: setSearchQuery.of(new SearchQuery({ search, replace, ...more })) });
  return view;
}
function found(doc: string, search: string, more = {}): string | null {
  const v = open(doc, search, '', more);
  findNext(v);
  const { from, to } = v.state.selection.main;
  v.destroy();
  return from === to ? null : doc.slice(from, to);
}
function replaced(doc: string, search: string, replace: string, more = {}): string {
  const v = open(doc, search, replace, more);
  replaceAll(v);
  const out = v.state.doc.toString();
  v.destroy();
  return out;
}

describe('finding what is on the page', () => {
  it('finds a phrase with formatting inside it', () => {
    expect(found('some un**believ**able words', 'unbelievable words')).toBe(
      'un**believ**able words'
    );
    expect(found('a [big](http://x.com) deal', 'big deal')).toBe('big](http://x.com) deal');
  });
  it('does not find an address behind a link, or a marker', () => {
    expect(found('a [word](http://x.com) b', 'x.com')).toBeNull();
    expect(found('a **word** b', '**')).toBeNull();
    expect(found('# Title', '#')).toBeNull();
  });
  it('takes a straight quote or a hyphen pair for the typographic one', () => {
    expect(found('it’s here', "it's")).toBe('it’s');
    expect(found('one — two', '--')).toBe('—');
  });
  it('finds escaped characters, entities and code as they read', () => {
    expect(found('2\\*3 is 6', '2*3')).toBe('2\\*3');
    expect(found('salt &amp; pepper', 'salt & pepper')).toBe('salt &amp; pepper');
    expect(found('```\n**x**\n```', '**x**')).toBe('**x**');
  });
  it('keeps whole-word and case choices', () => {
    expect(found('**cat**alog', 'cat', { wholeWord: true })).toBeNull();
    expect(found('**Cat**', 'cat', { caseSensitive: true })).toBeNull();
  });
});

describe('replacing', () => {
  it('keeps the formatting around what it replaces', () => {
    expect(replaced('a **bold word** b', 'word', 'thing')).toBe('a **bold thing** b');
    expect(replaced('a [word up](http://x.com) b', 'word', 'new')).toBe(
      'a [new up](http://x.com) b'
    );
    expect(replaced('un**believ**able x', 'unbelievable', 'fine')).toBe('fine x');
  });
  it('puts the replacement in as text, never as markup', () => {
    expect(replaced('a x b', 'x', '*y*')).toBe('a \\*y\\* b');
  });
  it('replaces one at a time too', () => {
    const v = open('one **two** one', 'one', '1');
    findNext(v);
    replaceNext(v);
    expect(v.state.doc.toString()).toBe('1 **two** one');
    v.destroy();
  });
});
