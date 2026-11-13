import type { Heading } from '@/lib/markdown';

interface SectionJumpProps {
  headings: Heading[];
  /** The section the page is currently showing, or -1. */
  activeIndex: number;
  onJump: (heading: Heading) => void;
}

/** A column of faint lines down the edge of the page, one per heading (longer
    for higher levels). Hover or tab to it and the headings' names appear;
    pick one to jump there. Quiet until wanted. */
export default function SectionJump({ headings, activeIndex, onJump }: SectionJumpProps) {
  if (headings.length < 2) return null;
  return (
    <nav className="section-jump" aria-label="Jump to section">
      <ul>
        {headings.map((h, i) => (
          <li key={`${h.from}-${i}`}>
            <button
              className={`sj-item level-${Math.min(h.level, 4)}${i === activeIndex ? ' active' : ''}`}
              onClick={() => onJump(h)}
              aria-label={h.text}
              aria-current={i === activeIndex ? 'location' : undefined}
              title={h.text}
            >
              <span className="sj-label" style={{ paddingLeft: `${(h.level - 1) * 0.6}rem` }}>
                {h.text}
              </span>
              <span className="sj-line" aria-hidden="true" />
            </button>
          </li>
        ))}
      </ul>
    </nav>
  );
}
