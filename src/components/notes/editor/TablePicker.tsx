import { useEffect, useRef, useState, type RefObject } from 'react';
import FloatingPanel from './FloatingPanel';

const GRID = 8;
const MAX = 30;

interface TablePickerProps {
  /** Rows count the header row. */
  onPick: (rows: number, cols: number) => void;
  onClose: () => void;
  /** Open downward (ribbon at the top) instead of upward. */
  below?: boolean;
  anchorRef: RefObject<HTMLElement>;
  panelRef: RefObject<HTMLDivElement>;
}

/** Choose a table's size: point at the grid (or use the arrow keys) and
    click, or type exact numbers for anything larger. */
export default function TablePicker({
  onPick,
  onClose,
  below,
  anchorRef,
  panelRef,
}: TablePickerProps) {
  const [rows, setRows] = useState(3);
  const [cols, setCols] = useState(3);
  const gridRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    gridRef.current?.focus();
  }, []);

  const clamp = (n: number) => Math.min(MAX, Math.max(1, Math.floor(n) || 1));
  const pick = () => onPick(Math.max(2, rows), cols);

  return (
    <FloatingPanel
      anchorRef={anchorRef}
      panelRef={panelRef}
      below={below}
      centered
      className="table-picker"
      role="dialog"
      ariaLabel="Insert table"
    >
      <div
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.preventDefault();
            onClose();
          }
        }}
      >
        <div
          ref={gridRef}
          className="table-picker-grid"
          role="grid"
          tabIndex={0}
          aria-label={`${rows} rows by ${cols} columns. Arrow keys change the size, Enter inserts.`}
          style={{ gridTemplateColumns: `repeat(${GRID}, 1fr)` }}
          onKeyDown={(e) => {
            const moves: Record<string, [number, number]> = {
              ArrowRight: [0, 1],
              ArrowLeft: [0, -1],
              ArrowDown: [1, 0],
              ArrowUp: [-1, 0],
            };
            const move = moves[e.key];
            if (move) {
              e.preventDefault();
              setRows((r) => Math.min(GRID, Math.max(2, r + move[0])));
              setCols((c) => Math.min(GRID, Math.max(1, c + move[1])));
            } else if (e.key === 'Enter') {
              e.preventDefault();
              pick();
            }
          }}
        >
          {Array.from({ length: GRID * GRID }, (_, i) => {
            const r = Math.floor(i / GRID) + 1;
            const c = (i % GRID) + 1;
            return (
              <span
                key={i}
                className={`table-picker-cell${r <= rows && c <= cols ? ' on' : ''}${r === 1 ? ' header' : ''}`}
                onMouseEnter={() => {
                  setRows(Math.max(2, r));
                  setCols(c);
                }}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => onPick(Math.max(2, r), c)}
              />
            );
          })}
        </div>
        <div className="table-picker-size">
          <label>
            Rows
            <input
              type="number"
              min={2}
              max={MAX}
              value={rows}
              onChange={(e) => setRows(Math.max(2, clamp(Number(e.target.value))))}
              onKeyDown={(e) => {
                if (e.key === 'Enter') pick();
              }}
            />
          </label>
          <span aria-hidden="true">×</span>
          <label>
            Columns
            <input
              type="number"
              min={1}
              max={MAX}
              value={cols}
              onChange={(e) => setCols(clamp(Number(e.target.value)))}
              onKeyDown={(e) => {
                if (e.key === 'Enter') pick();
              }}
            />
          </label>
          <button type="button" className="primary-btn" onClick={pick}>
            Insert
          </button>
        </div>
        <p className="table-picker-hint">The first row is the header.</p>
      </div>
    </FloatingPanel>
  );
}
