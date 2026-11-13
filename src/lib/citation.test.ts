import { describe, expect, it } from 'vitest';
import { formatCitation, initials, pageRange, type Reference } from './citation';

const base: Reference = {
  kind: 'book',
  title: '',
  authors: [],
  editors: [],
  year: null,
  container_title: null,
  volume: null,
  issue: null,
  pages: null,
  publisher: null,
  edition: null,
  doi: null,
  url: null,
  isbn: null,
  source: 'test',
};

const p = (given: string, family: string) => ({ given, family });

const article: Reference = {
  ...base,
  kind: 'article',
  title: 'Deep learning',
  authors: [p('Yann', 'LeCun'), p('Yoshua', 'Bengio'), p('Geoffrey', 'Hinton')],
  year: '2015',
  container_title: 'Nature',
  volume: '521',
  issue: '7553',
  pages: '436-444',
  doi: '10.1038/nature14539',
};

const link = '[https://doi.org/10.1038/nature14539](https://doi.org/10.1038/nature14539)';

const book: Reference = {
  ...base,
  title: 'Fantastic Mr. Fox',
  authors: [p('Roald', 'Dahl')],
  year: '1988',
  publisher: 'Puffin',
};

const chapter: Reference = {
  ...base,
  kind: 'chapter',
  title: 'On the nature of things',
  authors: [p('Ada', 'Lovelace')],
  editors: [p('Charles', 'Babbage'), p('Mary', 'Somerville')],
  container_title: 'Collected Essays',
  pages: '10-25',
  publisher: 'Oxford University Press',
  year: '2001',
};

describe('helpers', () => {
  it('makes initials and page ranges', () => {
    expect(initials('Yann')).toBe('Y.');
    expect(initials('Jean-Paul')).toBe('J.-P.');
    expect(initials('J. K.')).toBe('J. K.');
    expect(initials('Mary Ann')).toBe('M. A.');
    expect(pageRange('436-444')).toBe('436–444');
    expect(pageRange('436--444')).toBe('436–444');
    expect(pageRange('e1234')).toBe('e1234');
  });
});

describe('APA 7', () => {
  it('formats a journal article', () => {
    expect(formatCitation(article, 'apa')).toBe(
      `LeCun, Y., Bengio, Y., & Hinton, G. (2015). Deep learning. _Nature_, _521_(7553), 436–444. ${link}`
    );
  });

  it('formats a book, with an edition and no DOI', () => {
    expect(formatCitation(book, 'apa')).toBe('Dahl, R. (1988). _Fantastic Mr. Fox_. Puffin.');
    expect(formatCitation({ ...book, edition: '3' }, 'apa')).toBe(
      'Dahl, R. (1988). _Fantastic Mr. Fox_ (3rd ed.). Puffin.'
    );
    // A first edition is not mentioned.
    expect(formatCitation({ ...book, edition: '1' }, 'apa')).not.toContain('ed.');
  });

  it('formats a chapter with editors', () => {
    expect(formatCitation(chapter, 'apa')).toBe(
      'Lovelace, A. (2001). On the nature of things. In C. Babbage & M. Somerville (Eds.), _Collected Essays_ (pp. 10–25). Oxford University Press.'
    );
  });

  it('leads with the title when there is no author, and says n.d. with no year', () => {
    expect(formatCitation({ ...book, authors: [] }, 'apa')).toBe(
      '_Fantastic Mr. Fox_. (1988). Puffin.'
    );
    expect(formatCitation({ ...book, year: null }, 'apa')).toBe(
      'Dahl, R. (n.d.). _Fantastic Mr. Fox_. Puffin.'
    );
  });

  it('keeps an organisation as one name and does not double a final full stop', () => {
    const r = { ...book, authors: [p('', 'World Health Organization')], title: 'Why?' };
    expect(formatCitation(r, 'apa')).toBe('World Health Organization. (1988). _Why?_ Puffin.');
  });

  it('lists up to 20 authors, then the first 19 and the last', () => {
    const many = Array.from({ length: 25 }, (_, i) => p('A', `Author${i + 1}`));
    const text = formatCitation({ ...book, authors: many }, 'apa');
    expect(text).toContain('Author19, A., . . . Author25, A.');
    expect(text).not.toContain('Author20');
  });
});

describe('MLA 9', () => {
  it('formats a journal article', () => {
    expect(formatCitation(article, 'mla')).toBe(
      `LeCun, Yann, et al. “Deep learning.” _Nature_, vol. 521, no. 7553, 2015, pp. 436–444, ${link}.`
    );
  });

  it('formats a book with one or two authors', () => {
    expect(formatCitation(book, 'mla')).toBe('Dahl, Roald. _Fantastic Mr. Fox_. Puffin, 1988.');
    expect(formatCitation({ ...book, authors: [p('Ann', 'One'), p('Bo', 'Two')] }, 'mla')).toBe(
      'One, Ann, and Bo Two. _Fantastic Mr. Fox_. Puffin, 1988.'
    );
  });

  it('formats a chapter', () => {
    expect(formatCitation(chapter, 'mla')).toBe(
      'Lovelace, Ada. “On the nature of things.” _Collected Essays_, edited by Charles Babbage and Mary Somerville, Oxford University Press, 2001, pp. 10–25.'
    );
  });
});

describe('Chicago 17', () => {
  it('formats a journal article', () => {
    expect(formatCitation(article, 'chicago')).toBe(
      `LeCun, Yann, Yoshua Bengio, and Geoffrey Hinton. “Deep learning.” _Nature_ 521, no. 7553 (2015): 436–444. ${link}.`
    );
  });

  it('formats a book and a chapter', () => {
    expect(formatCitation(book, 'chicago')).toBe('Dahl, Roald. _Fantastic Mr. Fox_. Puffin, 1988.');
    expect(formatCitation(chapter, 'chicago')).toBe(
      'Lovelace, Ada. “On the nature of things.” In _Collected Essays_, edited by Charles Babbage and Mary Somerville, 10–25. Oxford University Press, 2001.'
    );
  });

  it('abbreviates more than ten authors', () => {
    const many = Array.from({ length: 12 }, (_, i) => p('A', `Author${i + 1}`));
    const text = formatCitation({ ...book, authors: many }, 'chicago');
    expect(text).toContain('A Author7, et al.');
    expect(text).not.toContain('Author8');
  });
});

describe('web and other works', () => {
  it('uses the URL when there is no DOI', () => {
    const r: Reference = {
      ...base,
      kind: 'other',
      title: 'A dataset',
      authors: [p('Ada', 'Lovelace')],
      year: '2021',
      publisher: 'Zenodo',
      url: 'https://zenodo.org/record/1',
    };
    expect(formatCitation(r, 'apa')).toBe(
      'Lovelace, A. (2021). _A dataset_. Zenodo. [https://zenodo.org/record/1](https://zenodo.org/record/1)'
    );
  });
});
