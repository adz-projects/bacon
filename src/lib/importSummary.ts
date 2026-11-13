import type { ImportResult } from '@/lib/types';

/** One toast line for a batch of imports: what landed, what was already
    there, and the first failure (so a partly-bad drop is never silent). */
export function summarizeImport(
  results: ImportResult[],
  folderName: string
): { message: string; kind: 'info' | 'warn' } | null {
  if (results.length === 0) return null;
  const added = results.filter((r) => r.status === 'imported' || r.status === 'updated').length;
  const already = results.filter((r) => r.status === 'already').length;
  const failed = results.filter((r) => r.status === 'error');

  const parts: string[] = [];
  if (added > 0) parts.push(`Imported ${added} file${added === 1 ? '' : 's'} into ${folderName}`);
  if (already > 0) parts.push(`${already} already imported`);
  if (failed.length > 0) {
    const first = failed[0];
    const why = first.message ? `: ${first.message}` : '';
    parts.push(
      failed.length === 1
        ? `${first.title} failed${why}`
        : `${failed.length} failed (first: ${first.title}${why})`
    );
  }
  return { message: parts.join('. ') + '.', kind: failed.length > 0 ? 'warn' : 'info' };
}
