import { describe, expect, it } from 'vitest';
import { guessReference, isValidIsbn, plainLine } from './reference';

const guess = (text: string, line = text) => guessReference(text, line);

describe('isValidIsbn', () => {
  it('checks the check digit of ISBN-13 and ISBN-10', () => {
    expect(isValidIsbn('9780140328721')).toBe(true);
    expect(isValidIsbn('978-0-14-032872-1')).toBe(true);
    expect(isValidIsbn('0140328726')).toBe(true);
    expect(isValidIsbn('080442957X')).toBe(true);
    expect(isValidIsbn('9780140328722')).toBe(false);
    expect(isValidIsbn('12345')).toBe(false);
  });
});

describe('guessReference — DOIs and ISBNs', () => {
  it('recognises a DOI however it is written', () => {
    for (const text of [
      '10.1038/nature14539',
      'doi:10.1038/nature14539',
      'DOI: 10.1038/nature14539',
      'https://doi.org/10.1038/nature14539',
      'https://dx.doi.org/10.1038/nature14539.',
    ]) {
      expect(guess(text, `see ${text} for more`)).toEqual({
        kind: 'doi',
        value: '10.1038/nature14539',
      });
    }
  });

  it('recognises an ISBN, with or without its label and hyphens', () => {
    expect(guess('ISBN 978-0-14-032872-1')).toEqual({ kind: 'isbn', value: '978-0-14-032872-1' });
    expect(guess('9780140328721', 'inline 9780140328721 here')?.kind).toBe('isbn');
    expect(guess('ISBN-10: 0-14-032872-6')?.kind).toBe('isbn');
  });

  it('ignores number-like text that is not an ISBN', () => {
    expect(guess('9780140328722')).toBeNull(); // bad check digit
    expect(guess('2020 2021 2022 2023')).toBeNull();
  });
});

describe('guessReference — author and title on its own line', () => {
  it('recognises the common formats', () => {
    for (const line of [
      'Smith, J. (2020). The Study of Things',
      'Smith, John. The Study of Things. Oxford University Press, 2020.',
      'The Study of Things by John Smith',
      'John Smith – The Study of Things',
      'John Smith: The Study of Things',
      'Roald Dahl, Fantastic Mr. Fox',
      'Yann LeCun, Yoshua Bengio, Geoffrey Hinton, Deep Learning, Nature, 2015',
      '- Smith, J. (2020). _The Study of Things_',
      '> **Orwell, George**. *Nineteen Eighty-Four*',
    ]) {
      expect(guess(line), line)?.toMatchObject({ kind: 'text' });
      expect(guess(line)?.kind, line).toBe('text');
    }
  });

  it('needs the selection to be the whole line', () => {
    const line = 'My notes: Smith, J. (2020). The Study of Things and more words here';
    expect(guessReference('Smith, J. (2020). The Study of Things', line)).toBeNull();
  });

  it('does not offer itself on ordinary prose, headings or questions', () => {
    for (const line of [
      'this is just a lowercase sentence about nothing in particular',
      '# Heading Of The Section',
      'What is the meaning of this?',
      'We met on Tuesday. Then we talked. After that we left for lunch.',
      'Short line',
      'https://example.com/some/long/path/here',
      'me@example.com',
    ]) {
      expect(guess(line), line).toBeNull();
    }
  });

  it('is not offered for multi-line selections', () => {
    expect(guessReference('Smith, J. (2020). A Title\nJones, K. (2019). Another', 'x')).toBeNull();
  });
});

describe('plainLine', () => {
  it('drops bullets, numbering, quotes and emphasis', () => {
    expect(plainLine('- *Orwell*, _1984_')).toBe('Orwell, 1984');
    expect(plainLine('3. > Text')).toBe('> Text'.replace('> ', '') || 'Text');
    expect(plainLine('> Quoted')).toBe('Quoted');
  });
});
