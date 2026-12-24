import type { Call, RunReport } from './host/types.ts';
import { isUpToDate, mainFile, useApp } from './store.ts';

/** A call in the outline of the model. */
export interface Row {
  call: Call;
  /** The way to it from the root of the model. The engine finds it with that. */
  nodes: number[];
  depth: number;
  children: Row[];
}

const known = new WeakMap<RunReport, Row[]>();

/** The calls that made a model. The same report gives the same rows. */
export function rowsOf(report: RunReport | undefined): Row[] {
  if (!report?.outline) return [];
  const build = (calls: Call[], way: number[], depth: number): Row[] =>
    calls.map((call) => {
      const nodes = [...way, ...call.nodes];
      return { call, nodes, depth, children: build(call.children, nodes, depth + 1) };
    });
  if (!known.has(report)) known.set(report, build(report.outline.calls, [], 0));
  return known.get(report)!;
}

/** The rows from the outermost to the one at the end of a way. */
export function rowsTo(rows: Row[], nodes: number[]): Row[] {
  const row = rows.find((row) => row.nodes.every((index, i) => index === nodes[i]));
  return row ? [row, ...rowsTo(row.children, nodes)] : [];
}

/** The innermost call around a place in the code. If it was made several times, the first one counts. */
function rowAt(rows: Row[], offset: number): Row | undefined {
  const around: Row[] = [];
  const search = (row: Row) => {
    if (row.call.from <= offset && offset <= row.call.to) around.push(row);
    row.children.forEach(search);
  };
  rows.forEach(search);
  // Between two calls, the one that starts there counts.
  const starting = around.filter(({ call }) => call.from === offset);
  const size = ({ call }: Row) => call.to - call.from;
  return (starting.length ? starting : around).reduce<Row | undefined>(
    (best, row) => (best && size(best) <= size(row) ? best : row),
    undefined,
  );
}

/** Selects a call in the outline, the code and the view. */
export function selectCall(nodes: number[], by: 'code' | 'outline') {
  stayHere();
  useApp.setState({ selected: { nodes, by }, wanted: { nodes, by } });
}

let cursor: { path: string; offset: number } | undefined;
let timer: ReturnType<typeof setTimeout> | undefined;

/** Selects the call at the cursor when it was moved there, or once the code has run. */
export function selectAt(path: string, offset: number) {
  cursor = { path, offset };
  clearTimeout(timer);
  timer = setTimeout(follow, 200);
}

/** Something newer than the last move of the cursor says what is selected. */
export function stayHere() {
  cursor = undefined;
}

function follow() {
  const { run, selected, settings } = useApp.getState();
  if (!cursor || !isUpToDate() || !settings.followCode) return;
  const { path, offset } = cursor;
  cursor = undefined;
  const row = path === mainFile() ? rowAt(rowsOf(run.report), offset) : undefined;
  if (row && row.nodes.join() !== selected?.nodes.join()) selectCall(row.nodes, 'code');
}
useApp.subscribe(({ run, project }, before) => {
  if (project !== before.project) stayHere();
  if (run.report !== before.run.report) follow();
});
