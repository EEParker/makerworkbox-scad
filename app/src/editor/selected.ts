import { StateEffect, StateField } from '@codemirror/state';
import { Decoration, EditorView } from '@codemirror/view';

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
