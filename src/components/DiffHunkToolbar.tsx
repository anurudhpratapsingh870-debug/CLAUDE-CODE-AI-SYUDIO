import { useEffect, useMemo, useState } from 'react';
import {
  Check,
  CheckCheck,
  ChevronDown,
  ChevronUp,
  RotateCcw,
  X,
} from 'lucide-react';
import type { ProjectFile } from '../types/platform';
import {
  acceptDiffHunk,
  computeDiffHunks,
  rejectDiffHunk,
} from '../engine/diffHunks';

interface DiffHunkToolbarProps {
  file: ProjectFile;
  onApplyHunkDecision: (nextOriginalContent: string, nextContent: string, label: string) => void;
  onAcceptAll: () => void;
  onRevertFile: () => void;
}

export function DiffHunkToolbar({
  file,
  onApplyHunkDecision,
  onAcceptAll,
  onRevertFile,
}: DiffHunkToolbarProps) {
  const hunks = useMemo(
    () => computeDiffHunks(file.originalContent, file.content),
    [file.originalContent, file.content]
  );

  const [activeIndex, setActiveIndex] = useState(0);

  useEffect(() => {
    if (activeIndex >= hunks.length) {
      setActiveIndex(Math.max(0, hunks.length - 1));
    }
  }, [hunks.length, activeIndex]);

  const currentHunk = hunks[activeIndex];

  const handleAcceptCurrent = () => {
    if (!currentHunk) return;
    const next = acceptDiffHunk(file.originalContent, file.content, currentHunk.id);
    onApplyHunkDecision(
      next.originalContent,
      next.modifiedContent,
      `Accepted hunk #${activeIndex + 1} (L${currentHunk.modifiedStart + 1}) in ${file.path}`
    );
  };

  const handleRejectCurrent = () => {
    if (!currentHunk) return;
    const next = rejectDiffHunk(file.originalContent, file.content, currentHunk.id);
    onApplyHunkDecision(
      next.originalContent,
      next.modifiedContent,
      `Rejected hunk #${activeIndex + 1} (L${currentHunk.modifiedStart + 1}) in ${file.path}`
    );
  };

  return (
    <div
      data-testid="diff-hunk-toolbar"
      className="h-9 px-3 bg-[#0D1017] border-b border-[#1E2430] flex items-center justify-between gap-3 shrink-0 overflow-x-auto no-scrollbar"
    >
      {hunks.length === 0 ? (
        <div className="flex items-center gap-2 text-[11.5px] font-mono text-[#6B7485]">
          <span>Working copy matches base commit — 0 pending diff hunks</span>
        </div>
      ) : (
        <>
          <div className="flex items-center gap-2 text-[11.5px] font-mono shrink-0">
            <span className="text-[#E6E9EF] tabular-nums">
              Hunk {activeIndex + 1} of {hunks.length}
            </span>
            <span className="text-[#4B5568]">·</span>
            <span className="text-[#9AA3B2] tabular-nums">
              L{currentHunk.modifiedStart + 1}
              {currentHunk.modifiedCount > 1
                ? `–${currentHunk.modifiedStart + currentHunk.modifiedCount}`
                : ''}
            </span>
            <span className="text-[#4ADE80] tabular-nums">+{currentHunk.addedCount}</span>
            <span className="text-[#F87171] tabular-nums">-{currentHunk.removedCount}</span>

            <div className="flex items-center gap-0.5 ml-1">
              <button
                type="button"
                aria-label="Previous diff hunk"
                disabled={hunks.length <= 1}
                onClick={() => setActiveIndex((i) => (i - 1 + hunks.length) % hunks.length)}
                className="p-1 rounded text-[#9AA3B2] hover:text-white hover:bg-[#1B2232] disabled:opacity-40"
              >
                <ChevronUp className="w-3.5 h-3.5" aria-hidden="true" />
              </button>
              <button
                type="button"
                aria-label="Next diff hunk"
                disabled={hunks.length <= 1}
                onClick={() => setActiveIndex((i) => (i + 1) % hunks.length)}
                className="p-1 rounded text-[#9AA3B2] hover:text-white hover:bg-[#1B2232] disabled:opacity-40"
              >
                <ChevronDown className="w-3.5 h-3.5" aria-hidden="true" />
              </button>
            </div>
          </div>

          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              data-testid="accept-hunk-btn"
              onClick={handleAcceptCurrent}
              className="inline-flex items-center gap-1 px-2.5 py-1 text-[11.5px] font-medium text-[#BBF7D0] bg-[#102619] hover:bg-[#163823] border border-[#22C55E]/40 rounded transition-colors whitespace-nowrap"
            >
              <Check className="w-3 h-3 text-[#4ADE80]" aria-hidden="true" />
              Accept Hunk
            </button>
            <button
              type="button"
              data-testid="reject-hunk-btn"
              onClick={handleRejectCurrent}
              className="inline-flex items-center gap-1 px-2.5 py-1 text-[11.5px] font-medium text-[#FECACA] bg-[#2A1419] hover:bg-[#3A1B22] border border-[#EF4444]/40 rounded transition-colors whitespace-nowrap"
            >
              <X className="w-3 h-3 text-[#F87171]" aria-hidden="true" />
              Reject Hunk
            </button>
            <span className="h-4 w-px bg-[#1E2430] mx-0.5" aria-hidden="true" />
            <button
              type="button"
              onClick={onAcceptAll}
              className="inline-flex items-center gap-1 px-2 py-1 text-[11px] font-medium text-[#D8DEE9] bg-[#141A26] hover:bg-[#1D2638] border border-[#283244] rounded transition-colors whitespace-nowrap"
            >
              <CheckCheck className="w-3 h-3 text-[#60A5FA]" aria-hidden="true" />
              Accept All
            </button>
            <button
              type="button"
              onClick={onRevertFile}
              className="inline-flex items-center gap-1 px-2 py-1 text-[11px] font-medium text-[#9AA3B2] hover:text-white bg-[#141A26] hover:bg-[#1D2638] border border-[#283244] rounded transition-colors whitespace-nowrap"
            >
              <RotateCcw className="w-3 h-3" aria-hidden="true" />
              Revert File
            </button>
          </div>
        </>
      )}
    </div>
  );
}
