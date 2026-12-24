import { isolateHistory } from '@codemirror/commands';
import { indentUnit } from '@codemirror/language';
import { Compartment, EditorSelection } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import type { FileEdits, References, TextEdit } from '../host/types.ts';
import { applyEdits, isSource } from '../lib/files.ts';
import { ask, edit, editFiles, notify, openFile, useApp } from '../store.ts';

/** The editor on the screen and the file in it. */
export const visible: { view?: EditorView; path?: string } = {};

export const indentation = new Compartment();

const { getState: get, setState: set } = useApp;

/** Asks the engine about the visible file. The answer is of no use once the text has changed. */
async function askAbout<T>(op: string, more: Record<string, unknown> = {}) {
  const { view, path } = visible;
  if (!view || !path) throw Error('Open a .scad file first.');
  const { doc } = view.state;
  const answer = await get().host.engine.ask<T>({ op, path, ...more });
  if (visible.view !== view || visible.path !== path || view.state.doc !== doc) {
    throw Error('The text has changed in the meantime. Try again.');
  }
  return { answer, view, path };
}

/** Changes the text in one step for undo. The cursor stays at the same token. */
function applyTo(view: EditorView, edits: TextEdit[], isFormatted = false) {
  const { state } = view;
  const changes = state.changes(edits.map(({ from, to, text }) => ({ from, to, insert: text })));
  const move = (offset: number) => changes.mapPos(offset, /^[\p{L}\p{N}_$"]/u.test(state.sliceDoc(offset, offset + 2)) ? 1 : -1);
  const { ranges, mainIndex } = state.selection;
  view.dispatch({
    changes,
    selection: EditorSelection.create(
      ranges.map(({ anchor, head }) => EditorSelection.range(move(anchor), move(head))),
      mainIndex,
    ),
    annotations: isolateHistory.of('full'),
    effects: isFormatted ? indentation.reconfigure(indentUnit.of('    ')) : [],
    scrollIntoView: true,
  });
}

/** Applies a change that belongs to `before`, the text of the file when the engine was asked. */
export async function applyChange({ path, edits }: FileEdits, before: string) {
  if (!get().open[path]) await openFile(path);
  const text = get().open[path]?.text;
  if (text !== before) throw Error('The text has changed in the meantime. Try again.');
  const { view } = visible;
  if (!view || visible.path !== path) return edit(path, applyEdits(text, edits));
  applyTo(view, edits);
  view.dispatch({ effects: EditorView.scrollIntoView(edits[0]!.from, { y: 'center' }) });
}

export async function formatFile() {
  const { answer, view } = await askAbout<{ edits: TextEdit[] }>('format');
  applyTo(view, answer.edits, true);
}

/** The place of the cursor, and the files that a name can occur in. */
const place = () => ({ offset: visible.view?.state.selection.main.head ?? 0, project: get().files.filter(isSource) });

export async function findReferences() {
  const { answer } = await askAbout<References>('references', place());
  set({ references: answer, dialog: 'places' });
}

export async function renameSymbol() {
  const where = place();
  const { answer: found } = await askAbout<References>('references', where);
  const count = found.places.length;
  const text = `New name for '${found.name}' in ${count} ${count === 1 ? 'place' : 'places'}`;
  const name = await ask({ text, action: 'Rename', initial: found.name });
  if (!name || name === found.name) return;
  const { answer: changes, view, path } = await askAbout<FileEdits[]>('rename', { ...where, name });
  await editFiles(changes, found.name, (file) => {
    if (file.path !== path) return false;
    applyTo(view, file.edits);
    return true;
  });
  if (changes.length > 1) notify(`Renamed '${found.name}' in ${changes.length} files`);
  view.focus();
}
