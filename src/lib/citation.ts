// Turning a looked-up reference into a bibliography entry in one of three
// common styles. Pure. The result is markdown (titles in `_italics_`, links as
// `[url](url)` so Word export makes them real hyperlinks).
//
// These are the standard shapes for books, journal articles and chapters, built
// from what the bibliographic services return: titles are as published (not
// re-cased) and a book's place of publication is omitted, so check an entry
// against your style guide before submitting it.

import { markdownLink } from './linkify';

export type CitationStyle = 'apa' | 'mla' | 'chicago';

export const CITATION_STYLES: { value: CitationStyle; label: string }[] = [
  { value: 'apa', label: 'APA 7' },
  { value: 'mla', label: 'MLA 9' },
  { value: 'chicago', label: 'Chicago 17' },
];

export interface Person {
  family: string;
  /** Empty for an organisation (its name is in `family`). */
  given: string;
}

export interface Reference {
  kind: 'book' | 'article' | 'chapter' | 'other';
  title: string;
  authors: Person[];
  editors: Person[];
  year: string | null;
  container_title: string | null;
  volume: string | null;
  issue: string | null;
  pages: string | null;
  publisher: string | null;
  edition: string | null;
  doi: string | null;
  url: string | null;
  isbn: string | null;
  source: string;
}

// ------------------------------------------------------------- helpers

const ital = (text: string) => `_${text}_`;

/** Add a full stop unless the text already ends in sentence punctuation. */
function stop(text: string): string {
  const t = text.trim();
  // A closing quote or italic marker after the punctuation still counts; a
  // closing bracket does not ("(3rd ed.)" still needs its full stop).
  return /[.?!]["”'_]*$/.test(t) ? t : `${t}.`;
}

/** "Jean-Paul" → "J.-P."; "J. K." → "J. K."; "Mary Ann" → "M. A.". */
export function initials(given: string): string {
  return given
    .split(/\s+/)
    .filter(Boolean)
    .map((part) =>
      part
        .split('-')
        .map((p) => `${p.replace(/\./g, '').charAt(0).toUpperCase()}.`)
        .join('-')
    )
    .join(' ');
}

/** "521", "436-444", "436--444" → "436–444". */
export function pageRange(pages: string): string {
  return pages.replace(/\s*(?:--|-|–|—)\s*/g, '–').trim();
}

function ordinal(edition: string): string | null {
  if (!/^\d+$/.test(edition)) return edition.trim() || null;
  const n = Number(edition);
  if (n <= 1) return null; // a first edition is not worth saying
  const tens = n % 100;
  const suffix =
    tens >= 11 && tens <= 13
      ? 'th'
      : (({ 1: 'st', 2: 'nd', 3: 'rd' } as Record<number, string>)[n % 10] ?? 'th');
  return `${n}${suffix}`;
}

function doiLink(ref: Reference): string | null {
  const target = ref.doi ? `https://doi.org/${ref.doi}` : ref.url;
  return target ? markdownLink(target, target) : null;
}

const isOrg = (p: Person) => p.given === '';
const given = (p: Person) => p.given.trim();

// ----------------------------------------------------------------- APA

function apaAuthors(people: Person[]): string {
  const one = (p: Person) => (isOrg(p) ? p.family : `${p.family}, ${initials(p.given)}`);
  if (people.length === 0) return '';
  if (people.length === 1) return one(people[0]);
  if (people.length <= 20) {
    return `${people.slice(0, -1).map(one).join(', ')}, & ${one(people[people.length - 1])}`;
  }
  return `${people.slice(0, 19).map(one).join(', ')}, . . . ${one(people[people.length - 1])}`;
}

/** Editors as they appear in "In E. Editor & F. Editor (Eds.)". */
function apaEditors(people: Person[]): string {
  const one = (p: Person) => (isOrg(p) ? p.family : `${initials(p.given)} ${p.family}`);
  const names =
    people.length <= 2
      ? people.map(one).join(' & ')
      : `${people.slice(0, -1).map(one).join(', ')}, & ${one(people[people.length - 1])}`;
  return `${names} (${people.length > 1 ? 'Eds.' : 'Ed.'})`;
}

function formatApa(r: Reference): string {
  const authors = apaAuthors(r.authors);
  const date = `(${r.year ?? 'n.d.'})`;
  const link = doiLink(r);
  const edition = r.edition ? ordinal(r.edition) : null;
  const parts: string[] = [];

  const lead = (title: string) =>
    // With no author, the title leads and the date follows it.
    authors ? [stop(authors), `${date}.`, title] : [title, `${date}.`];

  if (r.kind === 'article') {
    const journal = r.container_title ? ital(r.container_title) : '';
    const vol = r.volume ? `, ${ital(r.volume)}` : '';
    const issue = r.issue ? `(${r.issue})` : '';
    const pages = r.pages ? `, ${pageRange(r.pages)}` : '';
    const container = journal ? `${journal}${vol}${issue}${pages}.` : '';
    parts.push(...lead(stop(r.title)), container);
  } else if (r.kind === 'chapter') {
    const editors = r.editors.length > 0 ? `${apaEditors(r.editors)}, ` : '';
    const book = r.container_title ? ital(r.container_title) : '';
    const pages = r.pages ? ` (pp. ${pageRange(r.pages)})` : '';
    parts.push(
      ...lead(stop(r.title)),
      book ? `In ${editors}${book}${pages}.` : '',
      r.publisher ? stop(r.publisher) : ''
    );
  } else {
    const title = `${ital(r.title)}${edition ? ` (${edition} ed.)` : ''}`;
    parts.push(...lead(stop(title)), r.publisher ? stop(r.publisher) : '');
  }
  parts.push(link ?? '');
  return parts.filter(Boolean).join(' ').trim();
}

// ----------------------------------------------------------------- MLA

function mlaAuthors(people: Person[]): string {
  if (people.length === 0) return '';
  const first = isOrg(people[0]) ? people[0].family : `${people[0].family}, ${given(people[0])}`;
  if (people.length === 1) return first;
  if (people.length === 2) {
    const second = isOrg(people[1]) ? people[1].family : `${given(people[1])} ${people[1].family}`;
    return `${first}, and ${second}`;
  }
  return `${first}, et al.`;
}

function mlaEditors(people: Person[]): string {
  const one = (p: Person) => (isOrg(p) ? p.family : `${given(p)} ${p.family}`);
  if (people.length === 1) return one(people[0]);
  if (people.length === 2) return `${one(people[0])} and ${one(people[1])}`;
  return `${one(people[0])} et al.`;
}

function formatMla(r: Reference): string {
  const authors = mlaAuthors(r.authors);
  const link = doiLink(r);
  const edition = r.edition ? ordinal(r.edition) : null;
  const lead = authors ? [stop(authors)] : [];

  if (r.kind === 'article' || r.kind === 'chapter') {
    const title = `“${stop(r.title)}”`;
    const bits: string[] = [];
    if (r.kind === 'chapter' && r.editors.length > 0)
      bits.push(`edited by ${mlaEditors(r.editors)}`);
    if (r.volume) bits.push(`vol. ${r.volume}`);
    if (r.issue) bits.push(`no. ${r.issue}`);
    if (r.kind === 'chapter' && r.publisher) bits.push(r.publisher);
    if (r.year) bits.push(r.year);
    if (r.pages) bits.push(`${/[–-]/.test(r.pages) ? 'pp.' : 'p.'} ${pageRange(r.pages)}`);
    if (link) bits.push(link);
    const container = r.container_title ? ital(r.container_title) : '';
    const tail = [container, ...bits].filter(Boolean).join(', ');
    return [...lead, title, tail ? `${tail}.` : ''].filter(Boolean).join(' ');
  }
  const title = stop(ital(r.title));
  const bits = [edition ? `${edition} ed.` : '', r.publisher ?? '', r.year ?? ''].filter(Boolean);
  const tail = bits.length > 0 ? `${bits.join(', ')}.` : '';
  return [...lead, title, tail, link ? stop(link) : ''].filter(Boolean).join(' ');
}

// ------------------------------------------------------------- Chicago

function chicagoAuthors(people: Person[]): string {
  const display = people.length > 10 ? people.slice(0, 7) : people;
  const names = display.map((p, i) =>
    isOrg(p) ? p.family : i === 0 ? `${p.family}, ${given(p)}` : `${given(p)} ${p.family}`
  );
  if (people.length > 10) return `${names.join(', ')}, et al.`;
  if (names.length <= 2) return names.join(', and ');
  return `${names.slice(0, -1).join(', ')}, and ${names[names.length - 1]}`;
}

function formatChicago(r: Reference): string {
  const authors = r.authors.length > 0 ? stop(chicagoAuthors(r.authors)) : '';
  const link = doiLink(r);
  const edition = r.edition ? ordinal(r.edition) : null;

  if (r.kind === 'article') {
    const journal = r.container_title ? ital(r.container_title) : '';
    const volume = r.volume ? ` ${r.volume}` : '';
    const issue = r.issue ? `, no. ${r.issue}` : '';
    const year = r.year ? ` (${r.year})` : '';
    const pages = r.pages ? `: ${pageRange(r.pages)}` : '';
    const container = journal ? `${journal}${volume}${issue}${year}${pages}.` : '';
    return [authors, `“${stop(r.title)}”`, container, link ? stop(link) : '']
      .filter(Boolean)
      .join(' ');
  }
  if (r.kind === 'chapter') {
    const editors = r.editors.length > 0 ? `, edited by ${mlaEditors(r.editors)}` : '';
    const book = r.container_title ? `In ${ital(r.container_title)}${editors}` : '';
    const pages = r.pages ? `, ${pageRange(r.pages)}` : '';
    const pub = [r.publisher, r.year].filter(Boolean).join(', ');
    return [
      authors,
      `“${stop(r.title)}”`,
      book ? `${book}${pages}.` : '',
      pub ? `${pub}.` : '',
      link ? stop(link) : '',
    ]
      .filter(Boolean)
      .join(' ');
  }
  const pub = [r.publisher, r.year].filter(Boolean).join(', ');
  return [
    authors,
    stop(ital(r.title)),
    edition ? `${edition} ed.` : '',
    pub ? `${pub}.` : '',
    link ? stop(link) : '',
  ]
    .filter(Boolean)
    .join(' ');
}

/** A bibliography entry for `ref` in the chosen style, as markdown. */
export function formatCitation(ref: Reference, style: CitationStyle): string {
  switch (style) {
    case 'apa':
      return formatApa(ref);
    case 'mla':
      return formatMla(ref);
    case 'chicago':
      return formatChicago(ref);
  }
}
