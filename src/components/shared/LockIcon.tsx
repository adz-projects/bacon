/** The vault's icon: a closed padlock when the vault is encrypted, an open one
    when it is not. */
export default function LockIcon({ closed, size = 14 }: { closed: boolean; size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      aria-hidden="true"
      className="lock-icon"
    >
      <rect x="3" y="7" width="10" height="7" rx="1.6" stroke="currentColor" strokeWidth="1.3" />
      <path
        d={closed ? 'M5.2 7V5a2.8 2.8 0 0 1 5.6 0v2' : 'M5.2 7V5a2.8 2.8 0 0 1 5.4-1'}
        stroke="currentColor"
        strokeWidth="1.3"
        strokeLinecap="round"
      />
      <circle cx="8" cy="10.5" r="0.9" fill="currentColor" />
    </svg>
  );
}
