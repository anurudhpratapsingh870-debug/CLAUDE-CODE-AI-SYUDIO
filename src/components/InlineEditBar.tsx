import { useEffect, useRef, useState } from 'react';
import {
  AlertTriangle,
  Check,
  Loader2,
  Sparkles,
  X,
} from 'lucide-react';
import type { DiagnosticItem, ProjectFile } from '../types/platform';
import type { EditorSelectionRange } from './MonacoCodeEditor';

export interface InlineEditProposal {
  updatedContent: string;
  summary: string;
  modelUsed: string;
  providerUsed: string;
  diagnostics: DiagnosticItem[];
}

interface InlineEditBarProps {
  open: boolean;
  file: ProjectFile;
  selection: EditorSelectionRange;
  isSubmitting: boolean;
  error: string | null;
  proposal: InlineEditProposal | null;
  onSubmit: (instruction: string, preferredModel: string) => Promise<void>;
  onAcceptProposal: () => void;
  onDiscardProposal: () => void;
  onClose: () => void;
}

const MODEL_CHOICES = [
  { id: 'gemini-4-hydrogen', label: 'Gemini 2.5 (Default)' },
  { id: 'claude-sonnet-4-5', label: 'Claude Sonnet' },
  { id: 'gpt-4o', label: 'OpenAI GPT-4o' },
  { id: 'deepseek-r1', label: 'DeepSeek' },
  { id: 'ollama-qwen', label: 'Ollama Local' },
];

export function InlineEditBar({
  open,
  file,
  selection,
  isSubmitting,
  error,
  proposal,
  onSubmit,
  onAcceptProposal,
  onDiscardProposal,
  onClose,
}: InlineEditBarProps) {
  const [instruction, setInstruction] = useState('');
  const [preferredModel, setPreferredModel] = useState('gemini-4-hydrogen');
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (open) {
      window.setTimeout(() => inputRef.current?.focus(), 20);
    } else {
      setInstruction('');
    }
  }, [open]);

  if (!open) return null;

  const handleFormSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (instruction.trim().length < 3 || isSubmitting) return;
    await onSubmit(instruction.trim(), preferredModel);
  };

  const tsErrors = proposal
    ? proposal.diagnostics.filter((d) => d.severity === 'error').length
    : 0;

  return (
    <div
      role="dialog"
      aria-label="Inline AI Code Edit (Ctrl+K)"
      data-testid="inline-edit-bar"
      className="absolute top-3 left-1/2 -translate-x-1/2 z-30 w-[min(640px,calc(100%-24px))] bg-[#11151E] border border-[#3B82F6]/60 rounded-lg shadow-2xl overflow-hidden"
    >
      {/* Header strip */}
      <div className="px-3 py-1.5 bg-[#0D1017] border-b border-[#1E2430] flex items-center justify-between gap-2 text-[11px]">
        <div className="flex items-center gap-2 min-w-0 font-mono">
          <Sparkles className="w-3.5 h-3.5 text-[#60A5FA] shrink-0" aria-hidden="true" />
          <span className="text-white font-medium truncate">{file.path}</span>
          <span className="text-[#6B7485] shrink-0 tabular-nums">
            Lines {selection.startLine}–{selection.endLine}
          </span>
        </div>
        <div className="flex items-center gap-2 shrink-0">
          <select
            aria-label="Inline edit model"
            value={preferredModel}
            onChange={(e) => setPreferredModel(e.target.value)}
            disabled={isSubmitting}
            className="bg-[#151B28] border border-[#283145] rounded px-2 py-0.5 text-[11px] font-mono text-[#C8CFD9] focus:outline-none focus:border-[#3B82F6]"
          >
            {MODEL_CHOICES.map((m) => (
              <option key={m.id} value={m.id}>
                {m.label}
              </option>
            ))}
          </select>
          <button
            type="button"
            aria-label="Close inline edit bar"
            onClick={onClose}
            className="p-0.5 text-[#6B7485] hover:text-white rounded"
          >
            <X className="w-3.5 h-3.5" aria-hidden="true" />
          </button>
        </div>
      </div>

      {/* Prompt Input */}
      <form onSubmit={handleFormSubmit} className="p-2.5 flex items-center gap-2">
        <input
          ref={inputRef}
          type="text"
          aria-label="Inline edit instruction"
          data-testid="inline-edit-input"
          value={instruction}
          onChange={(e) => setInstruction(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Escape') {
              e.preventDefault();
              onClose();
            }
          }}
          placeholder="Describe edit for selected lines (e.g. Add input validation & JSDoc)..."
          className="flex-1 bg-[#0B0E14] border border-[#242B3A] rounded px-3 py-1.5 text-[12.5px] text-white placeholder-[#5C6678] focus:outline-none focus:border-[#3B82F6]"
        />
        <button
          type="submit"
          data-testid="inline-edit-submit"
          disabled={isSubmitting || instruction.trim().length < 3}
          className="inline-flex items-center gap-1.5 px-3 py-1.5 text-[12px] font-medium text-white bg-[#2563EB] hover:bg-[#1D4ED8] disabled:opacity-40 rounded transition-colors whitespace-nowrap shrink-0"
        >
          {isSubmitting ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin" aria-hidden="true" />
          ) : (
            <Sparkles className="w-3.5 h-3.5" aria-hidden="true" />
          )}
          Generate
        </button>
      </form>

      {error && (
        <div className="mx-2.5 mb-2.5 px-3 py-2 rounded bg-[#2A1419] border border-[#EF4444]/40 text-[11.5px] text-[#FCA5A5]">
          {error}
        </div>
      )}

      {/* Live Proposal Preview + Accept / Discard */}
      {proposal && (
        <div
          data-testid="inline-edit-proposal"
          className="px-3 py-2.5 border-t border-[#1E2430] bg-[#0C1018] space-y-2"
        >
          <div className="flex items-center justify-between gap-2 text-[11.5px]">
            <span className="text-[#E6E9EF] font-medium truncate">{proposal.summary}</span>
            <span className="font-mono text-[10.5px] text-[#8C95A6] shrink-0">
              {proposal.modelUsed}
            </span>
          </div>
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-1.5 text-[11px] font-mono">
              {tsErrors === 0 ? (
                <span className="text-[#4ADE80]">TypeScript check: 0 errors</span>
              ) : (
                <span className="inline-flex items-center gap-1 text-[#FBBF24]">
                  <AlertTriangle className="w-3 h-3" aria-hidden="true" />
                  {tsErrors} compiler warning(s)
                </span>
              )}
            </div>
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={onDiscardProposal}
                className="px-2.5 py-1 text-[11.5px] font-medium text-[#FCA5A5] bg-[#2A1419] hover:bg-[#3A1B22] rounded transition-colors whitespace-nowrap"
              >
                Discard
              </button>
              <button
                type="button"
                data-testid="inline-edit-accept"
                onClick={onAcceptProposal}
                className="inline-flex items-center gap-1 px-3 py-1 text-[11.5px] font-medium text-white bg-[#16A34A] hover:bg-[#15803D] rounded transition-colors whitespace-nowrap"
              >
                <Check className="w-3.5 h-3.5" aria-hidden="true" />
                Accept Edit
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
