import { completionKeymap, closeBracketsKeymap, acceptCompletion } from '@codemirror/autocomplete';
import { defaultKeymap, history, historyKeymap, indentLess, indentMore, toggleComment } from '@codemirror/commands';
import { bracketMatching, codeFolding, foldGutter, foldKeymap, indentOnInput, indentUnit } from '@codemirror/language';
import { lintGutter, setDiagnostics, type Diagnostic } from '@codemirror/lint';
import { highlightSelectionMatches, search, searchKeymap } from '@codemirror/search';
import { Annotation, Compartment, EditorState, type Extension, type StateEffect } from '@codemirror/state';
import {
  EditorView,
  crosshairCursor,
  drawSelection,
  dropCursor,
  highlightActiveLine,
  highlightActiveLineGutter,
  highlightSpecialChars,
  keymap,
  lineNumbers,
  rectangularSelection,
} from '@codemirror/view';
import { useEffect, useRef } from 'react';
import { isSource } from '../lib/files.ts';
import { edit, goTo, isUpToDate, mainFile, useApp } from '../store.ts';
import { rowsOf, rowsTo, selectAt, stayHere } from '../selection.ts';
import { assistance, closeSignature, goToDefinition, setFolds } from './assist.ts';
import { indentation, visible } from './changes.ts';
import { openscad } from './language.ts';
import { markCall, selectedCall, liveEdits, previewEdits } from './selected.ts';

const wrapping = new Compartment();
/** Marks changes that come from outside the editor. */
const external = Annotation.define<boolean>();

/** The indentation that the file uses already. */
const indentationOf = (text: string) => /^(\t| {2,8})\S/m.exec(text)?.[1] ?? '    ';

function extensions(path: string, text: string, wrap: boolean): Extension[] {
  const { engine } = useApp.getState().host;
  const assistant = { engine, path, goTo: (path: string, offset: number) => void goTo({ path, offset }) };
  const language = isSource(path) ? [openscad(), assistance(assistant), lintGutter()] : [];
  return [
    lineNumbers(),
    highlightActiveLineGutter(),
    highlightSpecialChars(),
    history(),
    codeFolding({ placeholderText: '…' }),
    foldGutter({ openText: '⌄', closedText: '›' }),
    drawSelection(),
    dropCursor(),
    EditorState.allowMultipleSelections.of(true),
    indentOnInput(),
    indentation.of(indentUnit.of(indentationOf(text))),
    EditorState.tabSize.of(4),
    bracketMatching(),
    rectangularSelection(),
    crosshairCursor(),
    highlightActiveLine(),
    highlightSelectionMatches(),
    search({ top: true }),
    selectedCall,
    liveEdits,
    language,
    wrapping.of(wrap ? EditorView.lineWrapping : []),
    keymap.of([
      { key: 'Tab', run: acceptCompletion },
      { key: 'Tab', run: indentMore, shift: indentLess },
      { key: 'Escape', run: closeSignature },
      { key: 'F12', run: goToDefinition(assistant) },
      { key: 'Mod-/', run: toggleComment },
      ...closeBracketsKeymap,
      ...searchKeymap,
      ...historyKeymap,
      ...foldKeymap,
      ...completionKeymap,
      ...defaultKeymap,
    ]),
    EditorView.contentAttributes.of({ 'aria-label': `Source of ${path}` }),
    EditorView.updateListener.of((update) => {
      if (update.docChanged && !update.transactions.some((t) => t.annotation(external))) edit(path, update.state.doc.toString());
      if (update.docChanged) stayHere();
      if (update.selectionSet || update.docChanged) {
        const { head, empty } = update.state.selection.main;
        const isMoved = !update.docChanged && empty && update.transactions.some((transaction) => transaction.isUserEvent('select'));
        if (isMoved && useApp.getState().settings.followCode) selectAt(path, head);
        const line = update.state.doc.lineAt(head);
        cursor.show?.(line.number, head - line.from + 1);
      }
    }),
  ];
}

/** The status bar shows the cursor without rendering the app on every key. */
export const cursor: { show?: (line: number, column: number) => void } = {};

/** Inserts text at the cursor of the visible editor. */
export const inserter: { insert?: (text: string) => void } = {};

export function Editor({ path }: { path: string }) {
  const holder = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView>(undefined);
  const states = useRef(new Map<string, EditorState>());
  const shown = useRef<string>(undefined);
  const text = useApp((state) => state.open[path]?.text);
  const tabs = useApp((state) => state.tabs);
  const wrapLines = useApp((state) => state.settings.wrapLines);
  const analysis = useApp((state) => state.analysis[path]);
  const report = useApp((state) => state.run.report);
  const target = useApp((state) => state.target);
  const selected = useApp((state) => state.selected);

  useEffect(() => {
    const editor = new EditorView({ parent: holder.current! });
    view.current = editor;
    visible.view = editor;
    inserter.insert = (text) => {
      editor.dispatch(editor.state.replaceSelection(text));
      editor.focus();
    };
    return () => {
      inserter.insert = undefined;
      visible.view = undefined;
      shown.current = undefined;
      editor.destroy();
    };
  }, []);

  // Each file keeps its own history, selection and folds.
  useEffect(() => {
    const editor = view.current!;
    if (text === undefined) return;
    if (shown.current !== path) {
      if (shown.current) {
        if (editor.state.field(liveEdits).size) editor.dispatch({ effects: previewEdits.of([]) });
        states.current.set(shown.current, editor.state);
      }
      const known = states.current.get(path);
      editor.setState(known ?? EditorState.create({ doc: text, extensions: extensions(path, text, wrapLines) }));
      shown.current = path;
      visible.path = path;
      const line = editor.state.doc.lineAt(editor.state.selection.main.head);
      cursor.show?.(line.number, editor.state.selection.main.head - line.from + 1);
    }
    if (editor.state.doc.toString() !== text) {
      editor.dispatch({ changes: difference(editor.state.doc.toString(), text), annotations: external.of(true) });
    }
  }, [path, text, wrapLines]);

  useEffect(() => {
    for (const known of states.current.keys()) if (!tabs.includes(known)) states.current.delete(known);
  }, [tabs]);

  useEffect(() => {
    view.current!.dispatch({ effects: wrapping.reconfigure(wrapLines ? EditorView.lineWrapping : []) });
  }, [wrapLines, path]);

  useEffect(() => {
    const editor = view.current!;
    if (!analysis || shown.current !== path) return;
    const { doc } = editor.state;
    const inside = (offset: number) => Math.min(offset, doc.length);
    const diagnostics: Diagnostic[] = analysis.diagnostics.map((d) => ({
      from: inside(d.from),
      to: inside(d.to),
      severity: d.severity,
      message: d.message,
    }));
    const lines = new Set(diagnostics.map((d) => doc.lineAt(d.from).number));
    for (const { kind, text, path: file, line } of report?.log ?? []) {
      if (file !== path || !line || line > doc.lines || kind === 'echo' || kind === 'trace' || lines.has(line)) continue;
      const { from, to, text: source } = doc.line(line);
      const message = text.replace(/^(ERROR|WARNING|DEPRECATED): /, '').replace(/ in file .*, line \d+$/, '');
      diagnostics.push({ from: from + source.search(/\S|$/), to, severity: kind === 'error' ? 'error' : 'warning', message });
    }
    editor.dispatch(setDiagnostics(editor.state, diagnostics));
    editor.dispatch({ effects: setFolds.of(analysis.folds.filter((fold) => fold.to <= doc.length)) });
  }, [analysis, report, path]);

  const scrolledTo = useRef<unknown>(undefined);
  useEffect(() => {
    const editor = view.current!;
    if (shown.current !== path) return;
    const isKnown = selected && path === mainFile() && isUpToDate();
    const call = isKnown ? rowsTo(rowsOf(report), selected.nodes).at(-1)?.call : undefined;
    const effects: StateEffect<unknown>[] = [markCall.of(call)];
    if (call && selected!.by !== 'code' && scrolledTo.current !== selected)
      effects.push(EditorView.scrollIntoView(call.from, { y: 'nearest', yMargin: 60 }));
    scrolledTo.current = selected;
    editor.dispatch({ effects });
  }, [selected, report, path]);

  useEffect(() => {
    const editor = view.current!;
    if (!target || target.path !== path || shown.current !== path) return;
    const { doc } = editor.state;
    const line = doc.line(Math.min(target.line ?? 1, doc.lines));
    const anchor = Math.min(target.offset ?? line.from + (target.column ?? 0), doc.length);
    editor.dispatch({ selection: { anchor }, effects: EditorView.scrollIntoView(anchor, { y: 'center' }) });
    editor.focus();
  }, [target, path]);

  return <div className="editor" ref={holder} />;
}

/** The smallest replacement that turns one text into another, so that the cursor stays in place. */
function difference(before: string, after: string) {
  let from = 0;
  const shorter = Math.min(before.length, after.length);
  while (from < shorter && before[from] === after[from]) from++;
  let end = 0;
  while (end < shorter - from && before.at(-1 - end) === after.at(-1 - end)) end++;
  return { from, to: before.length - end, insert: after.slice(from, after.length - end) };
}
