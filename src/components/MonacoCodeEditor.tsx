import { useEffect, useRef } from 'react';
import Editor, { DiffEditor, loader } from '@monaco-editor/react';
import * as monaco from 'monaco-editor';
import editorWorker from 'monaco-editor/editor/editor.worker.js?worker';
import jsonWorker from 'monaco-editor/language/json/json.worker.js?worker';
import cssWorker from 'monaco-editor/language/css/css.worker.js?worker';
import htmlWorker from 'monaco-editor/language/html/html.worker.js?worker';
import tsWorker from 'monaco-editor/language/typescript/ts.worker.js?worker';
import type { DiagnosticItem, ProjectFile } from '../types/platform';

// Configure local Vite workers so Monaco runs 100% offline with zero CDN dependency
if (typeof window !== 'undefined') {
  (window as unknown as { MonacoEnvironment?: { getWorker: (_: string, label: string) => Worker } }).MonacoEnvironment = {
    getWorker(_moduleId: string, label: string) {
      if (label === 'json') return new jsonWorker();
      if (label === 'css' || label === 'scss' || label === 'less') return new cssWorker();
      if (label === 'html' || label === 'handlebars' || label === 'razor') return new htmlWorker();
      if (label === 'typescript' || label === 'javascript') return new tsWorker();
      return new editorWorker();
    },
  };
}

loader.config({ monaco });

let themeRegistered = false;

function ensureCastforgeTheme(m: typeof monaco) {
  if (themeRegistered) return;
  m.editor.defineTheme('castforge-dark', {
    base: 'vs-dark',
    inherit: true,
    rules: [
      { token: 'comment', foreground: '5C677D', fontStyle: 'italic' },
      { token: 'keyword', foreground: 'C792EA' },
      { token: 'string', foreground: 'A5D6A7' },
      { token: 'number', foreground: 'F78C6C' },
      { token: 'type', foreground: 'FFCB6B' },
      { token: 'type.identifier', foreground: 'FFCB6B' },
      { token: 'identifier', foreground: 'E2E8F0' },
      { token: 'delimiter', foreground: '89DDFF' },
      { token: 'tag', foreground: '7AA2F7' },
      { token: 'attribute.name', foreground: 'BB9AF7' },
      { token: 'attribute.value', foreground: '9ECE6A' },
    ],
    colors: {
      'editor.background': '#0E1117',
      'editor.foreground': '#E6E9EF',
      'editorLineNumber.foreground': '#475166',
      'editorLineNumber.activeForeground': '#9AA3B2',
      'editor.lineHighlightBackground': '#141923',
      'editor.selectionBackground': '#264F78',
      'editor.inactiveSelectionBackground': '#1D2C3F',
      'editorCursor.foreground': '#60A5FA',
      'editorIndentGuide.background1': '#1C222E',
      'editorIndentGuide.activeBackground1': '#2F394D',
      'editorWidget.background': '#131720',
      'editorWidget.border': '#242A36',
      'minimap.background': '#0C0E12',
      'diffEditor.insertedTextBackground': '#14332280',
      'diffEditor.removedTextBackground': '#3B161B80',
      'diffEditor.insertedLineBackground': '#0F261A66',
      'diffEditor.removedLineBackground': '#2D121666',
    },
  });
  themeRegistered = true;
}

function mapLanguage(lang: ProjectFile['language']): string {
  switch (lang) {
    case 'tsx':
    case 'typescript':
      return 'typescript';
    case 'css':
      return 'css';
    case 'json':
      return 'json';
    case 'html':
      return 'html';
    case 'markdown':
      return 'markdown';
    default:
      return 'typescript';
  }
}

export interface EditorSelectionRange {
  startLine: number;
  endLine: number;
  selectedText: string;
}

export interface EditorJumpTarget {
  filePath: string;
  line: number;
  column?: number;
  nonce: number;
}

interface MonacoCodeEditorProps {
  file: ProjectFile;
  diagnostics?: DiagnosticItem[];
  jumpTarget?: EditorJumpTarget | null;
  onChange: (nextValue: string) => void;
  onCursorChange?: (line: number, column: number) => void;
  onSelectionChange?: (selection: EditorSelectionRange) => void;
  onSaveShortcut?: () => void;
  onTriggerInlineEdit?: (selection: EditorSelectionRange) => void;
}

export function MonacoCodeEditor({
  file,
  diagnostics = [],
  jumpTarget,
  onChange,
  onCursorChange,
  onSelectionChange,
  onSaveShortcut,
  onTriggerInlineEdit,
}: MonacoCodeEditorProps) {
  const editorRef = useRef<monaco.editor.IStandaloneCodeEditor | null>(null);
  const saveRef = useRef(onSaveShortcut);
  saveRef.current = onSaveShortcut;
  const inlineEditRef = useRef(onTriggerInlineEdit);
  inlineEditRef.current = onTriggerInlineEdit;
  const selectionRef = useRef(onSelectionChange);
  selectionRef.current = onSelectionChange;

  useEffect(() => {
    ensureCastforgeTheme(monaco);
  }, []);

  // Push real TypeScript compiler & static security diagnostics as Monaco squiggle markers
  useEffect(() => {
    const editor = editorRef.current;
    if (!editor) return;
    const model = editor.getModel();
    if (!model) return;

    const fileDiagnostics = diagnostics.filter((d) => d.filePath === file.path);
    const markers: monaco.editor.IMarkerData[] = fileDiagnostics.map((d) => {
      const startLineNumber = Math.max(1, Math.min(d.line || 1, model.getLineCount()));
      const startColumn = Math.max(1, d.column ?? 1);
      const endLineNumber = Math.max(
        startLineNumber,
        Math.min(d.endLine ?? startLineNumber, model.getLineCount())
      );
      const lineMaxCol = model.getLineMaxColumn(endLineNumber);
      const endColumn = Math.max(
        startColumn + 1,
        Math.min(d.endColumn ?? lineMaxCol, lineMaxCol)
      );

      return {
        severity:
          d.severity === 'error'
            ? monaco.MarkerSeverity.Error
            : d.severity === 'warning'
            ? monaco.MarkerSeverity.Warning
            : monaco.MarkerSeverity.Info,
        message: d.code ? `[${d.code}] ${d.message}` : d.message,
        source: d.source,
        startLineNumber,
        startColumn,
        endLineNumber,
        endColumn,
      };
    });

    monaco.editor.setModelMarkers(model, 'castforge-diagnostics', markers);
  }, [diagnostics, file.path, file.content]);

  // Jump cleanly to exact line & column when user clicks a Problems item or trace file link
  useEffect(() => {
    if (!jumpTarget || jumpTarget.filePath !== file.path) return;
    const editor = editorRef.current;
    if (!editor) return;
    const model = editor.getModel();
    if (!model) return;
    const safeLine = Math.max(1, Math.min(jumpTarget.line, model.getLineCount()));
    const safeCol = Math.max(1, jumpTarget.column ?? 1);
    editor.revealLineInCenter(safeLine);
    editor.setPosition({ lineNumber: safeLine, column: safeCol });
    editor.focus();
  }, [jumpTarget, file.path]);

  return (
    <div className="h-full w-full" data-testid="monaco-code-editor">
      <Editor
        height="100%"
        width="100%"
        path={file.path}
        language={mapLanguage(file.language)}
        value={file.content}
        theme="castforge-dark"
        beforeMount={(m) => ensureCastforgeTheme(m)}
        onMount={(editor, m) => {
          editorRef.current = editor;
          ensureCastforgeTheme(m);
          m.editor.setTheme('castforge-dark');

          const emitSelection = () => {
            const sel = editor.getSelection();
            const model = editor.getModel();
            if (!sel || !model) return;
            const startLine = sel.startLineNumber;
            const endLine = sel.endLineNumber;
            const selectedText = model.getValueInRange(
              new m.Range(startLine, 1, endLine, model.getLineMaxColumn(endLine))
            );
            selectionRef.current?.({ startLine, endLine, selectedText });
          };

          editor.onDidChangeCursorPosition((e) => {
            onCursorChange?.(e.position.lineNumber, e.position.column);
            emitSelection();
          });

          editor.onDidChangeCursorSelection(() => {
            emitSelection();
          });

          editor.addCommand(m.KeyMod.CtrlCmd | m.KeyCode.KeyS, () => {
            saveRef.current?.();
          });

          editor.addCommand(m.KeyMod.CtrlCmd | m.KeyCode.KeyK, () => {
            const sel = editor.getSelection();
            const model = editor.getModel();
            if (!model) return;
            const startLine = sel ? sel.startLineNumber : 1;
            const endLine = sel ? sel.endLineNumber : startLine;
            const selectedText = model.getValueInRange(
              new m.Range(startLine, 1, endLine, model.getLineMaxColumn(endLine))
            );
            inlineEditRef.current?.({ startLine, endLine, selectedText });
          });

          if (jumpTarget && jumpTarget.filePath === file.path) {
            const model = editor.getModel();
            if (model) {
              const safeLine = Math.max(1, Math.min(jumpTarget.line, model.getLineCount()));
              editor.revealLineInCenter(safeLine);
              editor.setPosition({ lineNumber: safeLine, column: jumpTarget.column ?? 1 });
            }
          }
        }}
        onChange={(value) => {
          if (typeof value === 'string') {
            onChange(value);
          }
        }}
        options={{
          fontFamily: '"JetBrains Mono", ui-monospace, SFMono-Regular, Menlo, monospace',
          fontSize: 13,
          lineHeight: 21,
          fontLigatures: true,
          minimap: { enabled: true, scale: 1 },
          scrollBeyondLastLine: false,
          smoothScrolling: true,
          cursorBlinking: 'smooth',
          cursorSmoothCaretAnimation: 'on',
          bracketPairColorization: { enabled: true },
          guides: { indentation: true, bracketPairs: true },
          padding: { top: 12, bottom: 16 },
          automaticLayout: true,
          tabSize: 2,
          renderWhitespace: 'selection',
          wordWrap: 'off',
        }}
      />
    </div>
  );
}

interface MonacoDiffViewProps {
  file: ProjectFile;
}

export function MonacoDiffView({ file }: MonacoDiffViewProps) {
  const diffEditorRef = useRef<monaco.editor.IStandaloneDiffEditor | null>(null);

  useEffect(() => {
    ensureCastforgeTheme(monaco);
    return () => {
      try {
        diffEditorRef.current?.setModel(null);
      } catch {
        // Ignore if already disposed
      }
    };
  }, []);

  return (
    <div className="h-full w-full" data-testid="monaco-diff-editor">
      <DiffEditor
        height="100%"
        width="100%"
        original={file.originalContent}
        modified={file.content}
        language={mapLanguage(file.language)}
        theme="castforge-dark"
        keepCurrentOriginalModel
        keepCurrentModifiedModel
        beforeMount={(m) => ensureCastforgeTheme(m)}
        onMount={(editor) => {
          diffEditorRef.current = editor;
        }}
        options={{
          readOnly: true,
          renderSideBySide: true,
          renderSideBySideInlineBreakpoint: 0,
          fontFamily: '"JetBrains Mono", ui-monospace, SFMono-Regular, Menlo, monospace',
          fontSize: 12.5,
          lineHeight: 20,
          minimap: { enabled: false },
          scrollBeyondLastLine: false,
          automaticLayout: true,
          padding: { top: 10, bottom: 10 },
        }}
      />
    </div>
  );
}
