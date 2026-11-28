import { describe, expect, it } from 'vitest';
import type { ImportResult } from './types';
import { summarizeImport } from './importSummary';

const r = (status: ImportResult['status'], title = 'doc', message: string | null = null) =>
  ({ title, status, source_id: status === 'error' ? null : 'src-1', message }) as ImportResult;

describe('summarizeImport', () => {
  it('says nothing for an empty drop', () => {
    expect(summarizeImport([], 'F')).toBeNull();
  });

  it('counts imports and updates together', () => {
    expect(summarizeImport([r('imported'), r('updated')], 'Research')).toEqual({
      message: 'Imported 2 files into Research.',
      kind: 'info',
    });
    expect(summarizeImport([r('imported')], 'Research')?.message).toBe(
      'Imported 1 file into Research.'
    );
  });

  it('reports files that were already imported', () => {
    expect(summarizeImport([r('already')], 'F')).toEqual({
      message: '1 already imported.',
      kind: 'info',
    });
  });

  it('passes on what to know about an import', () => {
    const out = summarizeImport(
      [r('imported', 'Scan', '3 pages of 5 are scans with no text layer'), r('imported')],
      'F'
    );
    expect(out).toEqual({
      message: 'Imported 2 files into F. Scan: 3 pages of 5 are scans with no text layer.',
      kind: 'warn',
    });
  });

  it('warns with the first failure', () => {
    const out = summarizeImport(
      [r('imported'), r('error', 'a.zip', 'unsupported document type: .zip'), r('error', 'b.zip')],
      'F'
    );
    expect(out?.kind).toBe('warn');
    expect(out?.message).toBe(
      'Imported 1 file into F. 2 failed (first: a.zip: unsupported document type: .zip).'
    );
  });
});
