import type { Overrides, Parameter, Value } from '../host/types.ts';

/** Writes a value as OpenSCAD source. */
export function toSource(value: Value): string {
  if (Array.isArray(value)) return `[${value.map(toSource).join(', ')}]`;
  if (typeof value === 'string') {
    const escapes: Record<string, string> = { '\\': '\\\\', '"': '\\"', '\n': '\\n', '\t': '\\t', '\r': '\\r' };
    return `"${value.replace(/[\\"\n\t\r]/g, (c) => escapes[c]!)}"`;
  }
  return String(value);
}

/** Rounds away what computing with binary numbers adds. */
export const tidy = (value: number) => Number(value.toFixed(6)) + 0;

/** The smallest step that is easy to hit when a pixel is so much, such as 0.5 or 1. */
export function stepFor(perPixel: number) {
  const least = 4 * perPixel;
  const power = 10 ** Math.floor(Math.log10(least));
  return tidy([1, 5, 10].map((factor) => factor * power).find((step) => step >= least * 0.999)!);
}

export const same = (a: Value, b: Value) => JSON.stringify(a) === JSON.stringify(b);

/** The overrides that still fit the parameters of the source and change something. */
export function active(overrides: Overrides, parameters: readonly Parameter[]): [string, string][] {
  return parameters.flatMap((parameter): [string, string][] => {
    const value = overrides[parameter.name];
    const fits = value !== undefined && typeof value === typeof parameter.value && Array.isArray(value) === Array.isArray(parameter.value);
    return fits && !same(value, parameter.value) ? [[parameter.name, toSource(value)]] : [];
  });
}

/** OpenSCAD's file format for parameter sets, which stores every value as text. */
export interface PresetFile {
  parameterSets: Record<string, Record<string, string>>;
  fileFormatVersion: string;
}

export function toPreset(parameters: readonly Parameter[], overrides: Overrides): Record<string, string> {
  return Object.fromEntries(
    parameters.map(({ name, value }) => {
      const current = overrides[name] ?? value;
      return [name, typeof current === 'string' ? current : toSource(current)];
    }),
  );
}

export function fromPreset(parameters: readonly Parameter[], preset: Record<string, unknown>): Overrides {
  const overrides: Overrides = {};
  for (const { name, value: original } of parameters) {
    const stored = preset[name];
    if (stored === undefined) continue;
    if (typeof original === 'string') {
      overrides[name] = String(stored);
      continue;
    }
    try {
      const value: unknown = typeof stored === 'string' ? JSON.parse(stored) : stored;
      if (typeof value === typeof original && Array.isArray(value) === Array.isArray(original)) overrides[name] = value as Value;
    } catch {
      // A value that cannot be read keeps its default.
    }
  }
  return overrides;
}
