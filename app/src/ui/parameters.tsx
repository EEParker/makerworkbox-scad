import { RotateCcw } from 'lucide-react';
import { useEffect, useState } from 'react';
import type { Overrides, Parameter, Value } from '../host/types.ts';
import { decode, encode } from '../lib/files.ts';
import { active, fromPreset, same, toPreset, toSource, type PresetFile } from '../lib/values.ts';
import { addFiles, ask, attempt, confirmed, edit, mainFile, notify, setOverrides, useApp } from '../store.ts';
import { IconButton, Menu } from './controls.tsx';

const readable = (name: string) => {
  const words = name
    .replaceAll('_', ' ')
    .replace(/([a-z\d])([A-Z])/g, '$1 $2')
    .trim()
    .toLowerCase();
  return words.charAt(0).toUpperCase() + words.slice(1);
};

/** A field that reports a number once it is one, and shows what is typed until then. */
export function NumberField({
  value,
  onChange,
  label,
  min,
  max,
  step,
}: {
  value: number;
  onChange(value: number): void;
  label: string;
  min?: number;
  max?: number;
  step?: number | null;
}) {
  const [text, setText] = useState(String(value));
  useEffect(() => setText((text) => (Number(text) === value && text.trim() ? text : String(value))), [value]);
  return (
    <input
      type="number"
      aria-label={label}
      value={text}
      min={min}
      max={max}
      step={step ?? 'any'}
      onChange={(event) => {
        setText(event.target.value);
        const number = event.target.valueAsNumber;
        if (Number.isFinite(number)) onChange(number);
      }}
      onBlur={() => setText(String(value))}
    />
  );
}

function Control({ parameter, value, onChange }: { parameter: Parameter; value: Value; onChange(value: Value): void }) {
  const { widget, name } = parameter;
  const label = readable(name);
  if (widget.type === 'options') {
    const index = widget.options.findIndex((option) => same(option.value, value));
    return (
      <select aria-label={label} value={index} onChange={(event) => onChange(widget.options[Number(event.target.value)]!.value)}>
        {index < 0 && <option value={-1}>{toSource(value)}</option>}
        {widget.options.map((option, i) => (
          <option key={i} value={i}>
            {option.label}
          </option>
        ))}
      </select>
    );
  }
  if (typeof value === 'boolean') {
    return <input type="checkbox" aria-label={label} checked={value} onChange={(event) => onChange(event.target.checked)} />;
  }
  if (typeof value === 'string') {
    const maxLength = widget.type === 'text' ? widget.maxLength : undefined;
    return <input type="text" aria-label={label} value={value} maxLength={maxLength} onChange={(event) => onChange(event.target.value)} />;
  }
  const range = widget.type === 'range' ? { min: widget.min ?? 0, max: widget.max, step: widget.step } : undefined;
  const step = widget.type === 'step' ? widget.step : range?.step;
  if (Array.isArray(value)) {
    return (
      <div className="vector">
        {value.map((item, i) => (
          <NumberField
            key={i}
            label={`${label} ${i + 1}`}
            value={item}
            {...range}
            step={step}
            onChange={(changed) => onChange(value.map((old, k) => (k === i ? changed : old)))}
          />
        ))}
      </div>
    );
  }
  return (
    <>
      {range && (
        <input
          type="range"
          aria-label={`${label} slider`}
          min={range.min}
          max={range.max}
          step={
            range.step ??
            (Number.isInteger(value) && Number.isInteger(range.min) && range.max - range.min >= 5 ? 1 : (range.max - range.min) / 200)
          }
          value={value}
          onChange={(event) => onChange(event.target.valueAsNumber)}
        />
      )}
      <NumberField label={label} value={value} {...range} step={step} onChange={onChange} />
    </>
  );
}

const presetPath = (path: string) => path.replace(/\.scad$/i, '.json');

function Presets({ path, parameters, overrides }: { path: string; parameters: Parameter[]; overrides: Overrides }) {
  const { files, project } = useApp();
  const [presets, setPresets] = useState<PresetFile['parameterSets']>({});
  const file = presetPath(path);
  const exists = files.includes(file);
  useEffect(() => {
    let current = true;
    setPresets({});
    if (exists) {
      project!
        .read(file)
        .then((data) => current && setPresets((JSON.parse(decode(data)) as PresetFile).parameterSets ?? {}))
        // Another program may use a file with this name for something else.
        .catch(() => {});
    }
    return () => void (current = false);
  }, [file, exists, project]);

  const store = (sets: PresetFile['parameterSets']) =>
    attempt(async () => {
      if (exists && !Object.keys(presets).length) {
        const content = JSON.parse(decode(await project!.read(file))) as Partial<PresetFile>;
        if (!content.parameterSets) throw Error(`${file} is not a file of presets.`);
      }
      const content: PresetFile = { parameterSets: sets, fileFormatVersion: '1' };
      await addFiles({ [file]: encode(JSON.stringify(content, null, 4) + '\n') });
      setPresets(sets);
    });

  return (
    <Menu
      label="Presets"
      className="quiet"
      button="Presets"
      entries={() => [
        ...Object.entries(presets).map(([name, values]) => ({
          label: name,
          onSelect: () => setOverrides(path, fromPreset(parameters, values)),
        })),
        {
          label: 'Save as preset…',
          onSelect: async () => {
            const name = await ask({ text: 'Name of the preset', action: 'Save', initial: '' });
            if (name && (!(name in presets) || (await confirmed(`Replace the preset ${name}?`, 'Replace')))) {
              void store({ ...presets, [name]: toPreset(parameters, overrides) });
            }
          },
        },
        ...(Object.keys(presets).length
          ? [
              {
                label: 'Delete a preset…',
                onSelect: async () => {
                  const name = await ask({
                    text: 'Which preset do you want to delete?',
                    action: 'Delete',
                    danger: true,
                    options: Object.keys(presets),
                  });
                  if (!name) return;
                  const { [name]: _, ...rest } = presets;
                  void store(rest);
                },
              },
            ]
          : []),
      ]}
    />
  );
}

export function Parameters() {
  const path = useApp((state) => mainFile(state));
  const parameters = useApp((state) => (path ? state.analysis[path]?.parameters : undefined)) ?? [];
  const overrides = useApp((state) => (path ? state.overrides[path] : undefined)) ?? {};
  if (!path || !parameters.length) {
    return (
      <section className="parameters" aria-label="Parameters">
        <div className="panel-title">
          <h2>Parameters</h2>
        </div>
        <p className="empty">
          Variables at the top of the file appear here. Add a comment to choose the control:
          <code>width = 20; // [10:100]</code>
        </p>
      </section>
    );
  }
  const changed = active(overrides, parameters);
  const set = (name: string, value: Value) => setOverrides(path, { ...overrides, [name]: value });
  const reset = (name: string) => {
    const { [name]: _, ...rest } = overrides;
    setOverrides(path, rest);
  };
  const writeToFile = () => {
    const file = useApp.getState().open[path];
    if (!file) return notify('Open the file first.', 'error');
    // From the end, so that earlier positions stay valid.
    const text = [...parameters].reverse().reduce((text, { name, from, to }) => {
      const source = changed.find(([changedName]) => changedName === name)?.[1];
      return source === undefined ? text : text.slice(0, from) + source + text.slice(to);
    }, file.text);
    edit(path, text);
    setOverrides(path, {});
  };
  const groups = Map.groupBy(parameters, (parameter) => parameter.group);
  return (
    <section className="parameters" aria-label="Parameters">
      <div className="panel-title">
        <h2>Parameters</h2>
        <Presets path={path} parameters={parameters} overrides={overrides} />
      </div>
      <div className="parameter-list">
        {[...groups].map(([group, members]) => (
          <details key={group} open>
            <summary>{group}</summary>
            {members.map((parameter) => {
              const value = changed.some(([name]) => name === parameter.name) ? overrides[parameter.name]! : parameter.value;
              const isChanged = value !== parameter.value;
              return (
                <div key={parameter.name} className={isChanged ? 'parameter changed' : 'parameter'}>
                  <div className="parameter-name" title={parameter.name}>
                    {readable(parameter.name)}
                    {isChanged && (
                      <IconButton icon={RotateCcw} label={`Reset to ${toSource(parameter.value)}`} onClick={() => reset(parameter.name)} />
                    )}
                  </div>
                  <div className="parameter-control">
                    <Control parameter={parameter} value={value} onChange={(value) => set(parameter.name, value)} />
                  </div>
                  {parameter.description && <p>{parameter.description}</p>}
                </div>
              );
            })}
          </details>
        ))}
      </div>
      {changed.length > 0 && (
        <div className="parameter-actions">
          <button className="quiet" onClick={() => setOverrides(path, {})}>
            Reset all
          </button>
          <button className="quiet" onClick={writeToFile}>
            Write to file
          </button>
        </div>
      )}
    </section>
  );
}
