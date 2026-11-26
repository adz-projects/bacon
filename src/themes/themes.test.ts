// Every theme must keep its text pairs at WCAG AA, and every theme must
// define the same tokens — a new token added to one file and forgotten in
// another would silently fall back. This parses the token files themselves,
// so the guardrail covers future themes too.
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const read = (name: string) => readFileSync(resolve(process.cwd(), 'src/themes', name), 'utf8');
const THEMES: Record<string, string> = {
  'classic dark': read('dark.css'),
  'classic light': read('light.css'),
  'modern dark': read('modern-dark.css'),
  'modern light': read('modern-light.css'),
  'cli dark': read('cli-dark.css'),
  'cli light': read('cli-light.css'),
};

function tokens(css: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const m of css.matchAll(/--([\w-]+):\s*([^;]+);/g)) {
    out[m[1]] = m[2].trim();
  }
  return out;
}

type RGB = [number, number, number];

function hex(v: string): RGB | null {
  const m = /^#([0-9a-f]{6})$/i.exec(v);
  if (!m) return null;
  const n = parseInt(m[1], 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

function rgba(v: string): { rgb: RGB; a: number } | null {
  const m = /^rgba\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*,\s*([\d.]+)\s*\)$/.exec(v);
  if (!m) return null;
  return { rgb: [+m[1], +m[2], +m[3]], a: +m[4] };
}

/** A translucent colour as it lands over a base. */
function over(v: string, base: RGB): RGB {
  const c = rgba(v);
  if (!c) {
    const solid = hex(v);
    if (!solid) throw new Error(`not a colour: ${v}`);
    return solid;
  }
  return c.rgb.map((ch, i) => Math.round(c.a * ch + (1 - c.a) * base[i])) as RGB;
}

function luminance([r, g, b]: RGB): number {
  const f = (v: number) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  };
  return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
}

function ratio(a: RGB, b: RGB): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

describe('theme tokens', () => {
  it('every theme defines the same tokens', () => {
    const sets = Object.entries(THEMES).map(
      ([name, css]) => [name, Object.keys(tokens(css))] as const
    );
    const reference = sets[0][1].slice().sort();
    for (const [name, keys] of sets) {
      expect(keys.slice().sort(), name).toEqual(reference);
    }
  });

  it('the modern styles set the page in Open Sans', () => {
    for (const name of ['modern dark', 'modern light']) {
      expect(tokens(THEMES[name])['font-serif']).toContain('Open Sans');
    }
  });

  it('the cli styles set everything in monospace with sharp corners', () => {
    for (const name of ['cli dark', 'cli light']) {
      const t = tokens(THEMES[name]);
      expect(t['font-serif']).toContain('monospace');
      expect(t['font-family']).toContain('monospace');
      expect(t.radius).toBe('0px');
    }
  });

  for (const [name, css] of Object.entries(THEMES)) {
    it(`${name}: text pairs meet WCAG AA`, () => {
      const t = tokens(css);
      const solid = (key: string): RGB => {
        const c = hex(t[key]);
        if (!c) throw new Error(`${name}: --${key} is not a solid colour`);
        return c;
      };
      const bg = solid('bg');
      const surface = solid('surface');
      // The highlight marker is mixed over the page at up to 55%.
      const hl = solid('highlight');
      const highlight55 = hl.map((ch, i) => Math.round(0.55 * ch + 0.45 * bg[i])) as RGB;
      const pairs: [string, RGB, RGB][] = [
        ['text on bg', solid('text'), bg],
        ['text on surface', solid('text'), surface],
        ['text on surface-2', solid('text'), solid('surface-2')],
        ['muted on bg', solid('text-muted'), bg],
        ['muted on surface', solid('text-muted'), surface],
        ['accent on bg', solid('accent'), bg],
        ['accent on surface', solid('accent'), surface],
        ['accent-text on accent-fill', solid('accent-text'), solid('accent-fill')],
        ['ok on bg', solid('ok'), bg],
        ['warn on bg', solid('warn-text'), bg],
        ['danger on bg', solid('danger-text'), bg],
        // The status tints sit over the surface.
        ['ok on ok-bg', solid('ok'), over(t['ok-bg'], surface)],
        ['warn on warn-bg', solid('warn-text'), over(t['warn-bg'], surface)],
        ['danger on danger-bg', solid('danger-text'), over(t['danger-bg'], surface)],
        ['text on highlight', solid('text'), highlight55],
      ];
      for (const [label, a, b] of pairs) {
        expect(ratio(a, b), `${name}: ${label}`).toBeGreaterThanOrEqual(4.5);
      }
    });
  }
});
