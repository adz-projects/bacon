/** The opening line of an untitled note that can become its title: the first
    non-blank line, when it is a heading or wholly bold. `complete` once the
    writer has moved past it (there is a line after it), so the title is not
    taken from a line still being typed. */
export function openingTitleLine(body: string): { line: string; complete: boolean } | null {
  const lines = body.split('\n');
  const index = lines.findIndex((l) => l.trim() !== '');
  if (index < 0) return null;
  const line = lines[index].trim();
  const heading = /^#{1,6}\s+\S/.test(line);
  const bold = /^(\*\*|__)(?=\S)(.+?)(?<=\S)\1$/.test(line);
  if (!heading && !bold) return null;
  return { line, complete: index < lines.length - 1 };
}
