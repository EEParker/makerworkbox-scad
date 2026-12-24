import { ChevronRight } from 'lucide-react';
import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { rowsOf, rowsTo, selectCall, type Row } from '../selection.ts';
import { goTo, isUpToDate, notify, useApp } from '../store.ts';

/** Calls with more others in them are closed at first. */
const MANY = 12;
const DEEP = 4;

const keyOf = ({ nodes }: Row) => nodes.join('.');

/** The operations of the model as a tree. Selecting one shows its code and its handles. */
export function Outline() {
  const report = useApp(({ run }) => run.report);
  const path = useApp(({ run }) => run.path);
  const selected = useApp((state) => state.selected);
  const [isOpen, setOpen] = useState<Record<string, boolean>>({});
  const tree = useRef<HTMLDivElement>(null);
  const rows = rowsOf(report);
  const way = selected ? rowsTo(rows, selected.nodes) : [];
  const current = way.at(-1);
  const around = new Set(way.slice(0, -1));

  const shows = (row: Row) =>
    row.children.length > 0 && (isOpen[keyOf(row)] ?? (around.has(row) || (row.children.length <= MANY && row.depth < DEEP)));
  const visible: Row[] = [];
  const add = (row: Row) => {
    visible.push(row);
    if (shows(row)) row.children.forEach(add);
  };
  rows.forEach(add);
  const open = (row: Row, value: boolean) => {
    setOpen((known) => ({ ...known, [keyOf(row)]: value }));
    if (!value && around.has(row)) selectCall(row.nodes, 'outline');
  };
  const goToCode = (row: Row) => {
    if (!isUpToDate()) notify('The code has changed since the last run. Run it to go to its calls.');
    else if (path) void goTo({ path, offset: row.call.from });
  };

  useEffect(() => {
    // What was closed by hand opens again when something in it is selected elsewhere.
    if (selected && selected.by !== 'outline')
      setOpen((known) =>
        Object.fromEntries(Object.entries(known).filter(([key, value]) => value || !way.some((row) => keyOf(row) === key))),
      );
  }, [selected]);
  useEffect(() => {
    tree.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
  }, [selected, report]);

  if (!rows.length) return null;
  const onKeyDown = (event: KeyboardEvent) => {
    const at = current ? visible.indexOf(current) : -1;
    const select = (row: Row | undefined) => row && selectCall(row.nodes, 'outline');
    if (event.key === 'ArrowDown') select(visible[at + 1]);
    else if (event.key === 'ArrowUp') select(visible[Math.max(0, at - 1)]);
    else if (event.key === 'ArrowRight' && current) shows(current) ? select(current.children[0]) : open(current, true);
    else if (event.key === 'ArrowLeft' && current) shows(current) ? open(current, false) : select(way.at(-2));
    else if (event.key === 'Enter' && current) goToCode(current);
    else return;
    event.preventDefault();
  };
  return (
    <>
      <div className="panel-title">
        <h2>Outline</h2>
      </div>
      <div
        className="calls"
        role="tree"
        aria-label="Outline"
        tabIndex={0}
        ref={tree}
        aria-activedescendant={current && visible.includes(current) ? 'call-' + keyOf(current) : undefined}
        onKeyDown={onKeyDown}
      >
        {visible.map((row) => {
          const { call, depth, children } = row;
          return (
            <div
              key={keyOf(row)}
              id={'call-' + keyOf(row)}
              role="treeitem"
              aria-level={depth + 1}
              aria-selected={row === current}
              aria-expanded={children.length ? shows(row) : undefined}
              title={`${call.name}(${call.arguments}), line ${call.line}`}
              style={{ paddingLeft: 4 + depth * 12 }}
              onClick={() => selectCall(row.nodes, 'outline')}
              onDoubleClick={() => goToCode(row)}
            >
              <ChevronRight
                size={12}
                visibility={children.length ? undefined : 'hidden'}
                onClick={(event) => {
                  event.stopPropagation();
                  open(row, !shows(row));
                }}
              />
              <span>{call.name}</span> <small>{call.arguments}</small>
            </div>
          );
        })}
        {!report!.outline!.complete && <p>There are more. The rest is left out.</p>}
      </div>
    </>
  );
}
