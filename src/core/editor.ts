// CodeMirror 6 editor. The core loads no grammar; the active pack supplies one via a compartment,
// so switching packs swaps highlighting and completions without recreating the editor.

import { EditorState, Compartment, Text, type Extension } from "@codemirror/state";
import { EditorView, keymap, lineNumbers, highlightActiveLine, drawSelection, highlightSpecialChars, rectangularSelection, crosshairCursor } from "@codemirror/view";
import { defaultKeymap, history, historyKeymap, indentWithTab, toggleComment, moveLineUp, moveLineDown, copyLineDown, deleteLine, indentMore, indentLess, selectAll, undo, redo } from "@codemirror/commands";
import { autocompletion, completionKeymap, closeBrackets, closeBracketsKeymap, type CompletionSource } from "@codemirror/autocomplete";
import { bracketMatching, indentOnInput, syntaxHighlighting, HighlightStyle, indentUnit, foldGutter, foldKeymap, foldAll, unfoldAll } from "@codemirror/language";
import { tags as t } from "@lezer/highlight";
import { searchKeymap, highlightSelectionMatches, selectNextOccurrence, openSearchPanel, selectSelectionMatches } from "@codemirror/search";
import { linter, lintGutter, diagnosticCount, nextDiagnostic, type Diagnostic } from "@codemirror/lint";
import { indentationMarkers } from "@replit/codemirror-indentation-markers";
import type { LanguageSlot, SyntaxIssue } from "./types";
import { signal } from "./store";

// Syntax colours come from CSS tokens, so the palette follows the appearance without a second theme.
const highlightStyle = HighlightStyle.define([
  { tag: [t.keyword, t.definitionKeyword, t.moduleKeyword, t.modifier], color: "var(--syn-keyword)" },
  { tag: [t.controlKeyword, t.operatorKeyword], color: "var(--syn-control)" },
  { tag: [t.string, t.special(t.string), t.character, t.docString], color: "var(--syn-string)" },
  { tag: [t.escape, t.regexp], color: "var(--syn-escape)" },
  { tag: [t.number, t.bool, t.null, t.atom, t.unit], color: "var(--syn-number)" },
  { tag: [t.comment, t.lineComment, t.blockComment, t.docComment], color: "var(--syn-comment)", fontStyle: "italic" },
  { tag: [t.function(t.variableName), t.function(t.propertyName), t.function(t.definition(t.variableName))], color: "var(--syn-function)" },
  { tag: [t.className, t.definition(t.className), t.typeName, t.namespace], color: "var(--syn-type)" },
  { tag: [t.propertyName, t.attributeName], color: "var(--syn-property)" },
  { tag: [t.definition(t.variableName), t.definition(t.propertyName)], color: "var(--syn-variable)" },
  { tag: [t.self, t.special(t.variableName)], color: "var(--syn-self)", fontStyle: "italic" },
  { tag: [t.meta, t.annotation, t.processingInstruction], color: "var(--syn-meta)" },
  { tag: [t.operator, t.derefOperator, t.arithmeticOperator, t.logicOperator, t.compareOperator, t.updateOperator, t.definitionOperator], color: "var(--syn-operator)" },
  { tag: [t.punctuation, t.separator, t.bracket, t.paren, t.squareBracket, t.brace, t.angleBracket], color: "var(--syn-punct)" },
  { tag: [t.heading], color: "var(--syn-keyword)", fontWeight: "650" },
  { tag: [t.link, t.url], color: "var(--syn-escape)", textDecoration: "underline" },
  { tag: [t.emphasis], fontStyle: "italic" },
  { tag: [t.strong], fontWeight: "700" },
  { tag: t.invalid, color: "var(--err)" },
]);

/** A small chevron for fold markers, drawn to match the icon set. */
function foldMarker(open: boolean): HTMLElement {
  const el = document.createElement("span");
  el.innerHTML = `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" style="display:block;transform:rotate(${open ? 90 : 0}deg)"><path d="m9 18 6-6-6-6"/></svg>`;
  el.title = open ? "Fold" : "Unfold";
  return el;
}

export type SyntaxChecker = (code: string) => Promise<SyntaxIssue[]>;

export class Editor {
  readonly view: EditorView;
  readonly dirty = signal(false);
  private language = new Compartment();
  private lint = new Compartment();
  private languageExt: Extension = [];
  private lintExt: Extension = [];
  private checker: SyntaxChecker | null = null;
  /**
   * The on-disk revision as a document. Whenever the editor's text equals what was written this is
   * the editor's own document object, so later edits share most of its tree and the comparison on
   * each keystroke only looks at what changed instead of flattening the whole file.
   */
  private baselineDoc: Text = Text.empty;
  private cursorListener: ((line: number, col: number) => void) | null = null;
  private problemsListener: ((count: number) => void) | null = null;
  private lastProblems = -1;
  private changeListener: (() => void) | null = null;

  private baseExtensions: Extension[] = [];

  constructor(parent: HTMLElement, onSave: () => void, onRun: () => void) {
    this.baseExtensions = [
        lineNumbers(),
        highlightActiveLine(),
        highlightSpecialChars(),
        drawSelection(),
        history(),
        foldGutter({ markerDOM: foldMarker }),
        indentationMarkers({
          highlightActiveBlock: true,
          hideFirstIndent: true,
          markerType: "codeOnly",
          thickness: 1,
          activeThickness: 1,
          colors: { light: "var(--indent-guide)", dark: "var(--indent-guide)", activeLight: "var(--indent-guide-active)", activeDark: "var(--indent-guide-active)" },
        }),
        rectangularSelection(),
        crosshairCursor(),
        bracketMatching(),
        closeBrackets(),
        indentOnInput(),
        indentUnit.of("    "),
        autocompletion({ activateOnTyping: true }),
        highlightSelectionMatches(),
        syntaxHighlighting(highlightStyle),
        lintGutter(),
        keymap.of([
          { key: "Mod-s", run: () => (onSave(), true) },
          { key: "Mod-Enter", run: () => (onRun(), true) },
          { key: "Mod-/", run: toggleComment },
          { key: "Alt-ArrowUp", run: moveLineUp },
          { key: "Alt-ArrowDown", run: moveLineDown },
          { key: "Shift-Alt-ArrowDown", run: copyLineDown },
          { key: "Mod-Shift-k", run: deleteLine },
          { key: "Mod-d", run: selectNextOccurrence },
          { key: "Mod-Shift-l", run: selectSelectionMatches },
          { key: "Mod-]", run: indentMore },
          { key: "Mod-[", run: indentLess },
          ...foldKeymap,
          indentWithTab,
          ...closeBracketsKeymap,
          ...defaultKeymap,
          ...historyKeymap,
          ...searchKeymap,
          ...completionKeymap,
        ]),
        EditorView.updateListener.of((u) => {
          if (u.docChanged) {
            this.dirty.set(!u.state.doc.eq(this.baselineDoc));
            this.changeListener?.();
          }
          if ((u.selectionSet || u.docChanged) && this.cursorListener) {
            const head = u.state.selection.main.head;
            const line = u.state.doc.lineAt(head);
            this.cursorListener(line.number, head - line.from + 1);
          }
          const problems = diagnosticCount(u.state);
          if (problems !== this.lastProblems) {
            this.lastProblems = problems;
            this.problemsListener?.(problems);
          }
        }),
        // Layout lives in src/styles/editor.css; this only sets what CSS cannot reach first.
        EditorView.theme({ "&": { height: "100%" }, "&.cm-focused": { outline: "none" } }),
    ];
    this.view = new EditorView({ state: this.freshState(""), parent });
  }

  /** A new EditorState for a document: its own undo history, selection and scroll position. */
  freshState(doc: string): EditorState {
    return EditorState.create({ doc, extensions: [...this.baseExtensions, this.language.of(this.languageExt), this.lint.of(this.lintExt), this.extraExt.of(this.extra)] });
  }

  /** Current state, to be stored on the document being left. */
  captureState(): EditorState {
    return this.view.state;
  }

  /** Swap in another document's state; language/lint compartments are re-applied for the new doc. */
  swapState(state: EditorState, baseline: string): void {
    this.view.setState(state);
    this.lastProblems = -1;
    this.view.dispatch({ effects: [this.language.reconfigure(this.languageExt), this.lint.reconfigure(this.lintExt), this.extraExt.reconfigure(this.extra)] });
    this.setBaseline(baseline);
    const head = this.view.state.selection.main.head;
    const line = this.view.state.doc.lineAt(head);
    this.cursorListener?.(line.number, head - line.from + 1);
  }

  onProblems(fn: (count: number) => void): void {
    this.problemsListener = fn;
  }

  /** Moves the cursor to the next diagnostic, wrapping to the first. */
  nextProblem(): void {
    nextDiagnostic(this.view);
    this.view.focus();
  }

  onChange(fn: () => void): void {
    this.changeListener = fn;
  }

  onCursor(fn: (line: number, col: number) => void): void {
    this.cursorListener = fn;
  }

  getCode(): string {
    return this.view.state.doc.toString();
  }

  /** Replace the document. `asBaseline` means the file is now clean (freshly loaded or saved). */
  setCode(code: string, asBaseline = true): void {
    this.view.dispatch({ changes: { from: 0, to: this.view.state.doc.length, insert: code } });
    if (asBaseline) this.markClean();
  }

  /** Marks `written` as the on-disk revision. If the editor moved on since, it stays dirty. */
  markClean(written?: string): void {
    if (written === undefined) {
      this.baselineDoc = this.view.state.doc;
      this.dirty.set(false);
    } else this.setBaseline(written);
  }

  private setBaseline(written: string): void {
    const doc = this.view.state.doc;
    const same = doc.length === written.length && doc.toString() === written;
    this.baselineDoc = same ? doc : Text.of(written.split("\n"));
    this.dirty.set(!same);
  }

  /** Replace the whole document as one undoable edit (formatter output, reloads). */
  replaceAll(text: string): void {
    if (text === this.getCode()) return;
    this.view.dispatch({ changes: { from: 0, to: this.view.state.doc.length, insert: text }, userEvent: "input" });
  }

  focus(): void {
    this.view.focus();
  }

  /** Swap in a pack's language slot. Passing null removes highlighting and checks. */
  setLanguage(lang: LanguageSlot | null, checker: SyntaxChecker | null, before: CompletionSource[] = []): void {
    this.checker = checker;
    const exts: Extension[] = [];
    if (lang) {
      exts.push(lang.grammar());
      // Language-server completions come first; the pack's static words are the fallback.
      exts.push(autocompletion({ override: [...before, lang.completions], activateOnTyping: true }));
    }
    this.languageExt = exts;
    this.lintExt = checker ? linter((v) => this.runCheck(v.state.doc.toString()), { delay: 400 }) : [];
    this.view.dispatch({ effects: [this.language.reconfigure(this.languageExt), this.lint.reconfigure(this.lintExt)] });
  }

  private async runCheck(code: string): Promise<Diagnostic[]> {
    if (!this.checker) return [];
    try {
      const issues = await this.checker(code);
      return issues.map((i) => this.toDiagnostic(i));
    } catch {
      return [];
    }
  }

  private toDiagnostic(i: SyntaxIssue): Diagnostic {
    const doc = this.view.state.doc;
    const lineNo = Math.min(Math.max(i.line, 1), doc.lines);
    const line = doc.line(lineNo);
    const from = Math.min(line.from + Math.max(i.col - 1, 0), line.to);
    return { from, to: line.to, severity: "error", message: `${i.kind}: ${i.message}` };
  }

  lineText(lineNo: number): string | null {
    const doc = this.view.state.doc;
    return lineNo >= 1 && lineNo <= doc.lines ? doc.line(lineNo).text : null;
  }

  /** Extra extensions appended to every document state (language-server features, debug gutter). */
  private extraExt = new Compartment();
  private extra: Extension = [];

  /** Installs extensions that apply to every document; replaces the previous set. */
  setExtraExtensions(ext: Extension): void {
    this.extra = ext;
    this.view.dispatch({ effects: this.extraExt.reconfigure(ext) });
  }

  /** Editor actions exposed to the palette; each returns whether it did something. */
  readonly actions = {
    toggleComment: () => toggleComment(this.view),
    moveLineUp: () => moveLineUp(this.view),
    moveLineDown: () => moveLineDown(this.view),
    duplicateLine: () => copyLineDown(this.view),
    deleteLine: () => deleteLine(this.view),
    selectNext: () => selectNextOccurrence(this.view),
    selectAllMatches: () => selectSelectionMatches(this.view),
    selectAll: () => selectAll(this.view),
    indent: () => indentMore(this.view),
    outdent: () => indentLess(this.view),
    find: () => openSearchPanel(this.view),
    foldAll: () => foldAll(this.view),
    unfoldAll: () => unfoldAll(this.view),
    undo: () => undo(this.view),
    redo: () => redo(this.view),
  };

  /** Move the cursor to a line and scroll it into view; used when an error names a line. */
  goToLine(lineNo: number, col = 1): void {
    const doc = this.view.state.doc;
    if (lineNo < 1 || lineNo > doc.lines) return;
    const line = doc.line(lineNo);
    const anchor = Math.min(line.to, line.from + Math.max(0, col - 1));
    this.view.dispatch({ selection: { anchor }, scrollIntoView: true });
    this.view.focus();
  }
}
