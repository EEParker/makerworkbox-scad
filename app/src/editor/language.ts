import {
  HighlightStyle,
  LanguageSupport,
  StreamLanguage,
  indentService,
  syntaxHighlighting,
  type StringStream,
} from '@codemirror/language';
import { tags } from '@lezer/highlight';

const keywords = new Set([
  'module',
  'function',
  'if',
  'else',
  'let',
  'for',
  'each',
  'include',
  'use',
  'intersection_for',
  'assert',
  'echo',
]);
const constants = new Set(['true', 'false', 'undef', 'PI']);

interface TokenState {
  comment: boolean;
  string: boolean;
  /** Inside the path of `include` or `use`. */
  path: boolean;
  /** The word before, when it defines the next one. */
  defines: boolean;
}

function token(stream: StringStream, state: TokenState): string | null {
  if (state.comment) {
    state.comment = !stream.match(/^.*?\*\//);
    if (state.comment) stream.skipToEnd();
    return 'comment';
  }
  if (state.string) {
    while (!stream.eol()) {
      const c = stream.next();
      if (c === '\\') stream.next();
      else if (c === '"') {
        state.string = false;
        break;
      }
    }
    return 'string';
  }
  if (stream.eatSpace()) return null;
  if (state.path) {
    state.path = false;
    if (stream.match(/^<[^>]*>?/)) return 'string';
  }
  if (stream.match('//')) {
    const isRegion = stream.match(/^\s*#?(end)?region\b/i, false);
    stream.skipToEnd();
    return isRegion ? 'meta' : 'comment';
  }
  if (stream.match('/*')) {
    state.comment = true;
    return token(stream, state);
  }
  if (stream.eat('"')) {
    state.string = true;
    return token(stream, state);
  }
  if (stream.match(/^(0x[\da-f]+|(\d+\.?\d*|\.\d+)(e[+-]?\d+)?)/i)) return 'number';
  const word = stream.match(/^\$?[\p{L}_][\p{L}\p{N}_]*/u) as RegExpMatchArray | null;
  if (word) {
    const [name] = word;
    if (state.defines) {
      state.defines = false;
      return 'def';
    }
    if (keywords.has(name)) {
      state.defines = (name === 'module' || name === 'function') && stream.match(/^\s+[\p{L}_$]/u, false) !== null;
      state.path = name === 'include' || name === 'use';
      return 'keyword';
    }
    if (constants.has(name)) return 'atom';
    if (name.startsWith('$')) return 'special';
    return stream.match(/^\s*\(/, false) ? 'call' : 'variable';
  }
  if (stream.match(/^[!#%*](?=\s*[\p{L}_{])/u)) return 'operator';
  if (stream.eat(/[[\](){}]/)) return 'bracket';
  stream.next();
  return 'operator';
}

/** One step more after a line that ends with an open bracket, one less before a closing bracket. */
const indentation = indentService.of((context, pos) => {
  const { doc } = context.state;
  const { from } = context.lineAt(pos);
  let before = doc.lineAt(from);
  let text = before.text.slice(0, from - before.from);
  while (!text.trim() && before.number > 1) {
    before = doc.line(before.number - 1);
    text = before.text;
  }
  if (!text.trim()) return 0;
  const opens = /[{([]$/.test(text.replace(/\/\/.*$/, '').trimEnd());
  const closes = /^\s*[})\]]/.test(context.textAfterPos(pos));
  return Math.max(0, context.lineIndent(before.from) + (opens ? context.unit : 0) - (closes ? context.unit : 0));
});

const scad = StreamLanguage.define<TokenState>({
  name: 'openscad',
  startState: () => ({ comment: false, string: false, path: false, defines: false }),
  copyState: (state) => ({ ...state }),
  token,
  tokenTable: {
    def: tags.definition(tags.variableName),
    call: tags.function(tags.variableName),
    special: tags.special(tags.variableName),
    variable: tags.variableName,
  },
  languageData: {
    commentTokens: { line: '//', block: { open: '/*', close: '*/' } },
    closeBrackets: { brackets: ['(', '[', '{', '"'] },
    indentOnInput: /^\s*[})\]]$/,
    wordChars: '$',
  },
});

const highlight = HighlightStyle.define([
  { tag: tags.keyword, color: 'var(--code-keyword)', fontWeight: '600' },
  { tag: tags.definition(tags.variableName), color: 'var(--code-definition)', fontWeight: '600' },
  { tag: tags.function(tags.variableName), color: 'var(--code-call)' },
  { tag: tags.special(tags.variableName), color: 'var(--code-special)' },
  { tag: tags.number, color: 'var(--code-number)' },
  { tag: tags.atom, color: 'var(--code-number)' },
  { tag: tags.string, color: 'var(--code-string)' },
  { tag: tags.comment, color: 'var(--code-comment)' },
  { tag: tags.meta, color: 'var(--code-region)', fontWeight: '600' },
  { tag: tags.operator, color: 'var(--code-operator)' },
]);

export const openscad = () => new LanguageSupport(scad, [syntaxHighlighting(highlight), indentation]);
