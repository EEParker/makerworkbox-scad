import { X } from 'lucide-react';
import { useEffect, useRef, useState, type ComponentType, type PointerEvent, type ReactNode } from 'react';
import { execute, tip } from '../commands.ts';

type Icon = ComponentType<{ size?: number }>;

export function IconButton({
  icon: Icon,
  label,
  active,
  onClick,
  disabled,
}: {
  icon: Icon;
  label: string;
  active?: boolean;
  onClick(): void;
  disabled?: boolean;
}) {
  return (
    <button
      type="button"
      className="icon-button"
      title={label}
      aria-label={label}
      aria-pressed={active}
      onClick={onClick}
      disabled={disabled}
    >
      <Icon size={16} />
    </button>
  );
}

export const CommandButton = ({ id, icon, active }: { id: string; icon: Icon; active?: boolean }) => (
  <IconButton icon={icon} label={tip(id)} active={active} onClick={() => execute(id)} />
);

/** A bar between two panes. Reports how far it was moved; double-click calls `onReset`. */
export function Splitter({
  direction,
  label,
  onMove,
  onReset,
}: {
  direction: 'horizontal' | 'vertical';
  label: string;
  onMove(pixels: number): void;
  onReset(): void;
}) {
  const last = useRef<number>(undefined);
  const position = (event: PointerEvent) => (direction === 'vertical' ? event.clientX : event.clientY);
  const keys = direction === 'vertical' ? ['ArrowLeft', 'ArrowRight'] : ['ArrowUp', 'ArrowDown'];
  return (
    <div
      className={`splitter ${direction}`}
      role="separator"
      aria-label={label}
      aria-orientation={direction}
      tabIndex={0}
      onPointerDown={(event) => {
        event.currentTarget.setPointerCapture(event.pointerId);
        last.current = position(event);
      }}
      onPointerMove={(event) => {
        if (last.current === undefined) return;
        onMove(position(event) - last.current);
        last.current = position(event);
      }}
      onLostPointerCapture={() => (last.current = undefined)}
      onDoubleClick={onReset}
      onKeyDown={(event) => {
        const step = keys.indexOf(event.key);
        if (step >= 0) onMove(step ? 16 : -16);
      }}
    />
  );
}

export function Dialog({ title, wide, onClose, children }: { title: string; wide?: boolean; onClose(): void; children: ReactNode }) {
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    dialog.current!.showModal();
    dialog.current!.querySelector<HTMLInputElement>('input[type=search], .question input, .question .primary')?.focus();
  }, []);
  return (
    <dialog
      ref={dialog}
      className={wide ? 'dialog wide' : 'dialog'}
      aria-label={title}
      onClose={onClose}
      // A press on the backdrop has the dialog itself as its target.
      onPointerDown={(event) => event.target === event.currentTarget && onClose()}
    >
      <div className="dialog-body">
        <header>
          <h2>{title}</h2>
          <IconButton icon={X} label="Close" onClick={onClose} />
        </header>
        {children}
      </div>
    </dialog>
  );
}

export interface MenuEntry {
  label: string;
  hint?: string;
  onSelect(): void;
  danger?: boolean;
}

/** A button that opens a list of actions. */
export function Menu({
  button,
  label,
  entries,
  className,
}: {
  button: ReactNode;
  label: string;
  entries: () => MenuEntry[];
  className?: string;
}) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    root.current!.querySelector<HTMLElement>('[role=menuitem]')?.focus();
    const close = (event: Event) => !root.current?.contains(event.target as Node) && setOpen(false);
    window.addEventListener('pointerdown', close);
    return () => window.removeEventListener('pointerdown', close);
  }, [open]);
  const step = (by: number) => {
    const items = [...root.current!.querySelectorAll<HTMLElement>('[role=menuitem]')];
    items[(items.indexOf(document.activeElement as HTMLElement) + by + items.length) % items.length]?.focus();
  };
  return (
    <div
      className="menu"
      ref={root}
      onKeyDown={(event) => {
        if (!open) return;
        if (event.key === 'Escape') {
          setOpen(false);
          root.current!.querySelector('button')!.focus();
        } else if (event.key === 'ArrowDown') step(1);
        else if (event.key === 'ArrowUp') step(-1);
        else return;
        event.preventDefault();
        event.stopPropagation();
      }}
    >
      <button
        className={className}
        title={label}
        aria-label={label}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        {button}
      </button>
      {open && (
        <div className="menu-list" role="menu">
          {entries().map((entry) => (
            <button
              key={entry.label}
              role="menuitem"
              className={entry.danger ? 'danger' : undefined}
              onClick={() => {
                setOpen(false);
                entry.onSelect();
              }}
            >
              <span>{entry.label}</span>
              {entry.hint && <kbd>{entry.hint}</kbd>}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
