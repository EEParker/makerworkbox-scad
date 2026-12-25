import { StateEffect, StateField } from '@codemirror/state';
import { Decoration, EditorView, WidgetType } from '@codemirror/view';

import type { TextEdit } from '../host/types.ts';

/** Show exactly the proposed source without adding intermediate edits to undo or autosave. */
export const previewEdits = StateEffect.define<TextEdit[]>();
class PreviewText extends WidgetType {
  constructor(readonly text: string) {
    super();
  }
  toDOM() {
    const span = document.createElement('span');
    span.className = 'cm-preview-edit';
    span.textContent = this.text;
    return span;
  }
}

export const liveEdits = StateField.define({
  create: () => Decoration.none,
  update(current, transaction) {
    if (transaction.docChanged) return Decoration.none;
    for (const effect of transaction.effects) {
      if (!effect.is(previewEdits)) continue;
      return Decoration.set(
        effect.value.map(({ from, to, text }) => {
          const widget = new PreviewText(text);
          return from === to ? Decoration.widget({ widget, side: -1 }).range(from) : Decoration.replace({ widget }).range(from, to);
        }),
        true,
      );
    }
    return current;
  },
  provide: (field) => EditorView.decorations.from(field),
});

/** Marks the call that is selected in the view or in the outline. */
export const markCall = StateEffect.define<{ from: number; to: number } | undefined>();

const mark = Decoration.mark({ class: 'cm-selected-call' });

export const selectedCall = StateField.define({
  create: () => Decoration.none,
  update(marks, transaction) {
    for (const effect of transaction.effects)
      if (effect.is(markCall)) return effect.value ? Decoration.set(mark.range(effect.value.from, effect.value.to)) : Decoration.none;
    return marks.map(transaction.changes);
  },
  provide: (field) => EditorView.decorations.from(field),
});
