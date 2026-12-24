import { CircleAlert, Info, Settings2, TriangleAlert, X } from 'lucide-react';
import { useState } from 'react';
import { execute, viewportActions } from '../commands.ts';
import type { Finding, Vec3 } from '../host/types.ts';
import { changePrinter, changeSettings, stopRun, useApp } from '../store.ts';
import { IconButton } from './controls.tsx';
import { NumberField } from './parameters.tsx';

const severities = {
  error: { icon: CircleAlert, one: 'error', many: 'errors' },
  warning: { icon: TriangleAlert, one: 'warning', many: 'warnings' },
  note: { icon: Info, one: 'note', many: 'notes' },
} as const;

/** Such as "2 errors, 1 note". */
const count = (findings: Finding[]) =>
  (['error', 'warning', 'note'] as const)
    .map((severity) => {
      const number = findings.filter((finding) => finding.severity === severity).length;
      return number && `${number} ${severities[severity][number === 1 ? 'one' : 'many']}`;
    })
    .filter(Boolean)
    .join(', ');

const short = (value: number) => String(Number(value.toFixed(1)));

function PrinterFields() {
  const { nozzle, wall, angle, bed } = useApp((state) => state.settings.printer);
  return (
    <div className="printer">
      <label>
        Nozzle in mm
        <NumberField label="Nozzle in mm" value={nozzle} min={0.1} step={0.1} onChange={(nozzle) => changePrinter({ nozzle })} />
      </label>
      <label>
        Thinnest wall in mm
        <NumberField label="Thinnest wall in mm" value={wall} min={0.1} step={0.1} onChange={(wall) => changePrinter({ wall })} />
      </label>
      <label>
        Steepest overhang in °
        <NumberField label="Steepest overhang in °" value={angle} min={0} max={89} onChange={(angle) => changePrinter({ angle })} />
      </label>
      <div>
        Bed and height in mm
        <span>
          {(['Width', 'Depth', 'Height'] as const).map((name, axis) => (
            <NumberField
              key={name}
              label={`${name} of the printer in mm`}
              value={bed[axis]!}
              min={1}
              onChange={(size) => changePrinter({ bed: bed.map((old, i) => (i === axis ? size : old)) as Vec3 })}
            />
          ))}
        </span>
      </div>
    </div>
  );
}

function Findings({ findings, selected }: { findings: Finding[]; selected: number | undefined }) {
  const show = (index: number) => {
    const { check } = useApp.getState();
    if (check) useApp.setState({ check: { ...check, selected: index } });
    viewportActions.show?.(findings[index]!);
  };
  return (
    <ul className="findings">
      {findings.map(({ severity, message, position, min, max }, index) => {
        const { icon: Icon, one } = severities[severity];
        return (
          <li key={index}>
            <button aria-pressed={index === selected} onClick={() => show(index)}>
              <span className={severity} role="img" aria-label={one} title={one}>
                <Icon size={16} />
              </span>
              <span>
                {message}
                <small>
                  At {position.map(short).join(', ')}. Size {max.map((high, axis) => short(high - min[axis]!)).join(' × ')} mm.
                </small>
              </span>
            </button>
          </li>
        );
      })}
    </ul>
  );
}

/** What makes the model hard to print, and the printer that this depends on. */
export function CheckPane() {
  const check = useApp((state) => state.check);
  const isRunning = useApp((state) => state.run.status === 'running') || check?.status === 'running';
  const [showPrinter, setShowPrinter] = useState(false);
  const { findings = [], omitted = 0 } = check ?? {};
  const text = isRunning
    ? 'Checking…'
    : !check
      ? 'Press Check to look for thin walls, overhangs, floating parts and holes in the surface.'
      : (check.problem ?? (findings.length ? count(findings) : 'Nothing found that makes the model hard to print.'));
  return (
    <section className="check-pane" aria-label="Print check">
      <div className="panel-title">
        <h2>Print check</h2>
        {isRunning ? (
          <button className="quiet" onClick={stopRun}>
            Stop
          </button>
        ) : (
          <button className="quiet" onClick={() => execute('check')}>
            {check ? 'Check again' : 'Check'}
          </button>
        )}
        <IconButton icon={Settings2} label="Printer" active={showPrinter} onClick={() => setShowPrinter(!showPrinter)} />
        <IconButton icon={X} label="Hide the print check" onClick={() => changeSettings({ showCheck: false })} />
      </div>
      <div className="check-body">
        {showPrinter && <PrinterFields />}
        <p role="status">
          {text}
          {check?.outdated && !isRunning && ' The model or the printer has changed since. Check again.'}
        </p>
        {!isRunning && check && <Findings findings={findings} selected={check.selected} />}
        {omitted > 0 && <p>{omitted} more like these are not listed.</p>}
      </div>
    </section>
  );
}
