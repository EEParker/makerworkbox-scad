import {
  autocompletion,
  closeBrackets,
  snippetCompletion,
  startCompletion,
  type Completion,
  type CompletionContext,
} from '@codemirror/autocomplete';
import { foldService } from '@codemirror/language';
import { StateEffect, StateField, type Extension } from '@codemirror/state';
import { EditorView, ViewPlugin, hoverTooltip, showTooltip, type Tooltip, type ViewUpdate } from '@codemirror/view';
import type { Completions, EngineHost, Hover, ParameterInfo, Signature } from '../host/types.ts';

/** What the editor needs to ask the engine about its text. */
export interface Assistant {
  engine: EngineHost;
  path: string;
  goTo(path: string, offset: number): void;
}

const kinds: Record<string, string> = {
  module: 'class',
  function: 'function',
  variable: 'variable',
  parameter: 'property',
  keyword: 'keyword',
  color: 'color',
};

/** Numbers the fields, because CodeMirror links fields that have the same name. */
const numbered = (snippet: string) => {
  let field = 0;
  return snippet.replace(/\$\{([^}]*)\}/g, (_, text: string) => `\${${++field}:${text}}`);
};

function element(tag: string, className: string, text = '') {
  const node = document.createElement(tag);
  node.className = className;
  node.textContent = text;
  return node;
}

function parameterList(parameters: ParameterInfo[]) {
  const list = element('dl', 'doc-parameters');
  for (const parameter of parameters.filter((p) => p.description)) {
    list.append(element('dt', '', parameter.name), element('dd', '', parameter.description));
  }
  return list;
}

function completionSource({ engine, path }: Assistant) {
  return async (context: CompletionContext) => {
    if (!context.explicit && !context.matchBefore(/[\p{L}\p{N}_$"(,]\s?$/u)) return null;
    const request = { op: 'complete', path, offset: context.pos, explicit: context.explicit };
    const { from, items } = await engine.ask<Completions>(request);
    if (context.aborted || !items.length) return null;
    const options = items.map((item): Completion => {
      const completion: Completion = {
        label: item.label,
        type: kinds[item.kind]!,
        detail: item.kind === 'color' ? item.detail : '',
        boost: Math.min(item.rank, 99),
        info: () => {
          const info = element('div', 'doc');
          info.append(element('code', 'doc-signature', item.detail || item.label));
          if (item.description) info.append(element('p', '', item.description));
          return info;
        },
      };
      if (item.kind === 'parameter') completion.apply = `${item.label} = `;
      if (item.kind === 'color') delete completion.info;
      return item.snippet && item.kind !== 'parameter' ? snippetCompletion(numbered(item.snippet), completion) : completion;
    });
    return { from, options, validFor: /^[\p{L}\p{N}_$]*$/u };
  };
}

/** Shows a small square in the colour that a completion stands for. */
const colorSquare = {
  position: 15,
  render: (completion: Completion) => {
    if (completion.type !== 'color') return null;
    const square = element('span', 'color-square');
    square.style.background = completion.label;
    return square;
  },
};

function hover({ engine, path, goTo }: Assistant) {
  const source = async (view: EditorView, offset: number): Promise<Tooltip | null> => {
    const { doc } = view.state;
    const found = await engine.ask<Hover | null>({ op: 'hover', path, offset });
    // A pointer that just rests in the text should not cover what is being typed.
    if (!found || view.state.doc !== doc) return null;
    return {
      pos: found.from,
      end: found.to,
      above: true,
      create: () => {
        const dom = element('div', 'doc doc-hover');
        dom.append(element('code', 'doc-signature', found.signature));
        if (found.description) dom.append(element('p', '', found.description));
        dom.append(parameterList(found.parameters));
        const { definition } = found;
        if (found.example) dom.append(element('code', 'doc-example', found.example));
        if (definition) {
          const link = element('button', 'link', `Go to ${definition.path === path ? '' : definition.path + ' '}line ${definition.line}`);
          link.onclick = () => goTo(definition.path, definition.offset);
          dom.append(link);
        }
        return { dom };
      },
    };
  };
  return hoverTooltip(source, { hideOnChange: true });
}

const setSignature = StateEffect.define<{ position: number; help: Signature } | null>();
const signatureField = StateField.define<Tooltip | null>({
  create: () => null,
  update(tooltip, transaction) {
    for (const effect of transaction.effects) {
      if (!effect.is(setSignature)) continue;
      if (!effect.value) return null;
      const { position, help } = effect.value;
      return {
        pos: position,
        above: true,
        create: () => {
          const dom = element('div', 'doc doc-hover');
          const line = element('code', 'doc-signature', help.name + '(');
          help.parameters.forEach(({ name, default: value }, index) => {
            const text = (index ? ', ' : '') + name + (value && ` = ${value}`);
            line.append(element('span', index === help.active ? 'active' : '', text));
          });
          line.append(')');
          dom.append(line);
          const description = help.parameters[help.active ?? -1]?.description;
          if (description) dom.append(element('p', '', description));
          return { dom };
        },
      };
    }
    return tooltip && transaction.docChanged ? { ...tooltip, pos: transaction.changes.mapPos(tooltip.pos) } : tooltip;
  },
  provide: (field) => showTooltip.from(field),
});

const signatureHelp = ({ engine, path }: Assistant) =>
  ViewPlugin.fromClass(
    class {
      timer: ReturnType<typeof setTimeout> | undefined;
      asked = 0;

      update({ view, docChanged, selectionSet, state }: ViewUpdate) {
        if (!docChanged && !selectionSet) return;
        clearTimeout(this.timer);
        const shown = state.field(signatureField) !== null;
        const position = state.selection.main.head;
        // Appears while typing and stays while the cursor moves inside the call.
        if (!shown && !(docChanged && /[(,=]\s*$/.test(state.sliceDoc(Math.max(0, position - 3), position)))) return;
        this.timer = setTimeout(() => void this.ask(view, position), 60);
      }

      async ask(view: EditorView, position: number) {
        const asked = ++this.asked;
        const help = await engine.ask<Signature | null>({ op: 'signature', path, offset: position }).catch(() => null);
        if (asked === this.asked && view.dom.isConnected) {
          view.dispatch({ effects: setSignature.of(help && { position, help }) });
        }
      }

      destroy() {
        clearTimeout(this.timer);
        this.asked = -1;
      }
    },
  );

export const closeSignature = (view: EditorView) => {
  if (!view.state.field(signatureField, false)) return false;
  view.dispatch({ effects: setSignature.of(null) });
  return true;
};

/** Ranges that can be folded, as the engine found them. */
export const setFolds = StateEffect.define<{ from: number; to: number }[]>();
const foldsField = StateField.define<{ from: number; to: number }[]>({
  create: () => [],
  update(folds, transaction) {
    for (const effect of transaction.effects) if (effect.is(setFolds)) return effect.value;
    if (!transaction.docChanged) return folds;
    const { changes } = transaction;
    return folds.map(({ from, to }) => ({ from: changes.mapPos(from, 1), to: changes.mapPos(to, -1) }));
  },
});
const folding = foldService.of((state, start, end) => {
  const fold = state.field(foldsField).find(({ from, to }) => from >= start && from <= end && to > end);
  return fold ?? null;
});

export const goToDefinition = (assistant: Assistant) => (view: EditorView) => {
  const { path, engine, goTo } = assistant;
  void engine
    .ask<Hover | null>({ op: 'hover', path, offset: view.state.selection.main.head })
    .then((found) => found?.definition && goTo(found.definition.path, found.definition.offset));
  return true;
};

export const assistance = (assistant: Assistant): Extension => [
  autocompletion({ override: [completionSource(assistant)], addToOptions: [colorSquare], icons: true, activateOnTypingDelay: 60 }),
  closeBrackets(),
  hover(assistant),
  signatureField,
  signatureHelp(assistant),
  foldsField,
  folding,
  // Offers the colour names as soon as the quote is typed.
  EditorView.updateListener.of(({ view, transactions, state }) => {
    const typed = transactions.some((transaction) => transaction.isUserEvent('input.type'));
    const { head } = state.selection.main;
    if (typed && /\bcolor\(\s*"$/.test(state.sliceDoc(Math.max(0, head - 12), head))) startCompletion(view);
  }),
];
