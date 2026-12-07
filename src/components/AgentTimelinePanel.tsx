import { useState } from 'react';
import {
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Clock,
  FileCode2,
  History,
  Loader2,
  RotateCcw,
  Save,
  Wrench,
  XCircle,
} from 'lucide-react';
import type { AgentTraceStep, CheckpointRecord } from '../types/platform';

interface AgentTimelineProps {
  steps: AgentTraceStep[];
  onOpenFileAtLine: (filePath: string, line?: number) => void;
}

export function AgentToolTimeline({ steps, onOpenFileAtLine }: AgentTimelineProps) {
  const [expandedIds, setExpandedIds] = useState<Record<string, boolean>>({});

  if (steps.length === 0) return null;

  const toggle = (id: string) => {
    setExpandedIds((prev) => ({ ...prev, [id]: !prev[id] }));
  };

  return (
    <div className="space-y-1.5" data-testid="agent-tool-timeline">
      <div className="text-[10.5px] font-semibold uppercase tracking-wider text-[#8C95A6] flex items-center justify-between">
        <span>Live Agent Tool Calls ({steps.length})</span>
      </div>
      <div className="space-y-1">
        {steps.map((step) => {
          const isOpen = !!expandedIds[step.id];
          const hasDetails = Boolean(step.detail);
          return (
            <div
              key={step.id}
              className="rounded bg-[#10141D] border border-[#1E2534] overflow-hidden"
            >
              <div className="px-2.5 py-1.5 flex items-center justify-between gap-2 text-[11.5px]">
                <button
                  type="button"
                  onClick={() => hasDetails && toggle(step.id)}
                  className="flex items-center gap-1.5 min-w-0 text-left flex-1"
                  aria-expanded={hasDetails ? isOpen : undefined}
                >
                  {step.status === 'running' ? (
                    <Loader2 className="w-3.5 h-3.5 text-[#60A5FA] animate-spin shrink-0" />
                  ) : step.status === 'error' ? (
                    <XCircle className="w-3.5 h-3.5 text-[#F87171] shrink-0" />
                  ) : step.tool === 'complete' ? (
                    <CheckCircle2 className="w-3.5 h-3.5 text-[#4ADE80] shrink-0" />
                  ) : (
                    <Wrench className="w-3.5 h-3.5 text-[#60A5FA] shrink-0" />
                  )}
                  <span className="text-[#E6E9EF] truncate font-medium">{step.summary}</span>
                  {hasDetails && (
                    <span className="text-[#6B7485] shrink-0">
                      {isOpen ? (
                        <ChevronDown className="w-3 h-3" />
                      ) : (
                        <ChevronRight className="w-3 h-3" />
                      )}
                    </span>
                  )}
                </button>
                <span className="font-mono text-[10px] text-[#6B7485] shrink-0 tabular-nums">
                  {step.durationMs !== undefined ? `${step.durationMs}ms` : step.timestamp}
                </span>
              </div>

              {step.touchedFiles && step.touchedFiles.length > 0 && (
                <div className="px-2.5 pb-1.5 flex flex-wrap items-center gap-1.5">
                  {step.touchedFiles.map((fp) => (
                    <button
                      key={fp}
                      type="button"
                      onClick={() => onOpenFileAtLine(fp, 1)}
                      className="inline-flex items-center gap-1 px-1.5 py-0.5 text-[10.5px] font-mono text-[#93C5FD] bg-[#0B0E14] hover:bg-[#172033] border border-[#1F2A3F] rounded transition-colors"
                    >
                      <FileCode2 className="w-3 h-3" aria-hidden="true" />
                      {fp}
                    </button>
                  ))}
                </div>
              )}

              {isOpen && step.detail && (
                <pre className="px-2.5 py-2 border-t border-[#1B2230] bg-[#0B0E14] text-[10.5px] font-mono text-[#9AA3B2] whitespace-pre-wrap break-all max-h-36 overflow-y-auto">
                  {step.detail}
                </pre>
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}

interface CheckpointsPanelProps {
  checkpoints: CheckpointRecord[];
  onCreateManualCheckpoint: () => void;
  onRestoreCheckpoint: (checkpointId: string) => void;
}

export function CheckpointsPanel({
  checkpoints,
  onCreateManualCheckpoint,
  onRestoreCheckpoint,
}: CheckpointsPanelProps) {
  return (
    <div className="space-y-3" data-testid="checkpoints-panel">
      <div className="flex items-center justify-between gap-2">
        <span className="text-[11px] font-semibold uppercase tracking-wider text-[#8C95A6] flex items-center gap-1.5">
          <History className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
          Workspace Snapshots ({checkpoints.length})
        </span>
        <button
          type="button"
          data-testid="save-checkpoint-btn"
          onClick={onCreateManualCheckpoint}
          className="inline-flex items-center gap-1 px-2.5 py-1 text-[11px] font-medium text-white bg-[#2563EB] hover:bg-[#1D4ED8] rounded transition-colors whitespace-nowrap"
        >
          <Save className="w-3 h-3" aria-hidden="true" />
          Save Checkpoint
        </button>
      </div>

      {checkpoints.length === 0 ? (
        <div className="p-3 rounded bg-[#11151E] border border-[#1E2430] text-[12px] text-[#8C95A6] leading-relaxed">
          Checkpoints are captured automatically before every autonomous mission and Ctrl+K inline edit, or manually at any time for instant full-workspace rollback.
        </div>
      ) : (
        <div className="space-y-2">
          {checkpoints.map((cp) => (
            <div
              key={cp.id}
              data-testid="checkpoint-item"
              className="p-2.5 rounded bg-[#11151E] border border-[#1E2430] space-y-2"
            >
              <div className="flex items-start justify-between gap-2">
                <div className="min-w-0">
                  <div className="text-[12px] font-medium text-white leading-snug">
                    {cp.label}
                  </div>
                  <div className="mt-0.5 flex items-center gap-2 text-[10.5px] font-mono text-[#6B7485] tabular-nums">
                    <span className="inline-flex items-center gap-1">
                      <Clock className="w-3 h-3" aria-hidden="true" />
                      {cp.createdAt}
                    </span>
                    <span>·</span>
                    <span>{cp.files.length} files</span>
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() => onRestoreCheckpoint(cp.id)}
                  className="inline-flex items-center gap-1 px-2 py-1 text-[11px] font-medium text-[#D8DEE9] bg-[#171E2E] hover:bg-[#22304C] border border-[#2A354B] rounded transition-colors whitespace-nowrap shrink-0"
                >
                  <RotateCcw className="w-3 h-3 text-[#60A5FA]" aria-hidden="true" />
                  Restore
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
