import type { ReactNode } from 'react';

function Svg({ children }: { children: ReactNode }) {
  return (
    <svg
      width="16"
      height="16"
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.4"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {children}
    </svg>
  );
}

export const LinkIcon = () => (
  <Svg>
    <path d="M6.8 9.2a3 3 0 0 0 4.2 0l2-2a3 3 0 0 0-4.2-4.2l-.8.8M9.2 6.8a3 3 0 0 0-4.2 0l-2 2a3 3 0 0 0 4.2 4.2l.8-.8" />
  </Svg>
);

export const BulletListIcon = () => (
  <Svg>
    <circle cx="3" cy="4" r="0.9" fill="currentColor" stroke="none" />
    <circle cx="3" cy="8" r="0.9" fill="currentColor" stroke="none" />
    <circle cx="3" cy="12" r="0.9" fill="currentColor" stroke="none" />
    <path d="M6.5 4h7M6.5 8h7M6.5 12h7" />
  </Svg>
);

export const NumberedListIcon = () => (
  <Svg>
    <text x="1" y="5.6" fontSize="5" fill="currentColor" stroke="none">
      1
    </text>
    <text x="1" y="9.6" fontSize="5" fill="currentColor" stroke="none">
      2
    </text>
    <text x="1" y="13.6" fontSize="5" fill="currentColor" stroke="none">
      3
    </text>
    <path d="M6.5 4h7M6.5 8h7M6.5 12h7" />
  </Svg>
);

export const QuoteIcon = () => (
  <Svg>
    <path d="M3 3v10" strokeWidth="2" />
    <path d="M6.5 5h7M6.5 8h7M6.5 11h5" />
  </Svg>
);

export const CodeIcon = () => (
  <Svg>
    <path d="M6 4 2 8l4 4M10 4l4 4-4 4" />
  </Svg>
);

export const CodeBlockIcon = () => (
  <Svg>
    <rect x="1.5" y="2.5" width="13" height="11" rx="1.5" />
    <path d="M6 6 4.5 8 6 10M10 6l1.5 2-1.5 2" />
  </Svg>
);

export const TableIcon = () => (
  <Svg>
    <rect x="2" y="3" width="12" height="10" rx="1" />
    <path d="M2 6.4h12M2 9.7h12M6.2 3v10M9.8 3v10" />
  </Svg>
);

export const CommentIcon = () => (
  <Svg>
    <path d="M2 3.5A1.5 1.5 0 0 1 3.5 2h9A1.5 1.5 0 0 1 14 3.5v6a1.5 1.5 0 0 1-1.5 1.5H6l-3 2.5V11H3.5A1.5 1.5 0 0 1 2 9.5v-6Z" />
  </Svg>
);

export const TagIcon = () => (
  <Svg>
    <path d="M2.5 2.5h5l6 6-5 5-6-6v-5Z" />
    <circle cx="5.3" cy="5.3" r="0.9" />
  </Svg>
);

export const FolderIcon = () => (
  <Svg>
    <path d="M1.8 4.2a1 1 0 0 1 1-1h3.3l1.5 1.6h5.6a1 1 0 0 1 1 1v6.4a1 1 0 0 1-1 1H2.8a1 1 0 0 1-1-1V4.2Z" />
  </Svg>
);

export const NewNoteIcon = () => (
  <Svg>
    <path d="M9 2.2H4a1 1 0 0 0-1 1v9.6a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1V6.2" />
    <path d="M12.2 1.4v4M10.2 3.4h4" />
  </Svg>
);
