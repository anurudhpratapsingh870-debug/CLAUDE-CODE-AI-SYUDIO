import { useEffect, useMemo, useRef, useState } from 'react';
import {
  FileCode2,
  FolderGit2,
  Layers,
  Monitor,
  Play,
  Search,
  Shield,
  Sliders,
  Sparkles,
  Terminal,
} from 'lucide-react';
import type { ProjectFile, ViewSection } from '../types/platform';

interface CommandItem {
  id: string;
  group: string;
  label: string;
  detail?: string;
  icon: 'file' | 'view' | 'action' | 'agent' | 'desktop';
  run: () => void;
}

interface CommandPaletteProps {
  open: boolean;
  files: ProjectFile[];
  onClose: () => void;
  onOpenFile: (path: string) => void;
  onSelectView: (view: ViewSection) => void;
  onRunAllTests: () => void;
  onOpenTauriModal: () => void;
  onRunAutonomousPreset: (prompt: string) => void;
  onOpenDiffTab: () => void;
  onOpenPreviewTab: () => void;
  onOpenInlineEdit?: () => void;
  onCreateCheckpoint?: () => void;
}

export function CommandPalette({
  open,
  files,
  onClose,
  onOpenFile,
  onSelectView,
  onRunAllTests,
  onOpenTauriModal,
  onRunAutonomousPreset,
  onOpenDiffTab,
  onOpenPreviewTab,
  onOpenInlineEdit,
  onCreateCheckpoint,
}: CommandPaletteProps) {
  const [query, setQuery] = useState('');
  const [selectedIndex, setSelectedIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (open) {
      setQuery('');
      setSelectedIndex(0);
      window.setTimeout(() => inputRef.current?.focus(), 20);
    }
  }, [open]);

  const items = useMemo<CommandItem[]>(() => {
    const fileItems: CommandItem[] = files.map((f) => ({
      id: `file:${f.path}`,
      group: 'Workspace Files',
      label: f.path,
      detail: f.content !== f.originalContent ? 'Modified' : f.language,
      icon: 'file',
      run: () => {
        onOpenFile(f.path);
        onSelectView('workspace');
      },
    }));

    const commands: CommandItem[] = [
      {
        id: 'cmd:workspace',
        group: 'IDE Views',
        label: 'Open Coding Workspace (Monaco Editor)',
        detail: 'IDE',
        icon: 'view',
        run: () => onSelectView('workspace'),
      },
      {
        id: 'cmd:agents',
        group: 'IDE Views',
        label: 'Open Multi-Agent Canvas (Workflow DAG)',
        detail: 'Agents',
        icon: 'agent',
        run: () => onSelectView('agents'),
      },
      {
        id: 'cmd:models',
        group: 'IDE Views',
        label: 'Open Model Gateway & Routing Rules',
        detail: 'LiteLLM',
        icon: 'view',
        run: () => onSelectView('models'),
      },
      {
        id: 'cmd:security',
        group: 'IDE Views',
        label: 'Open Security, Sandbox & Memory Policies',
        detail: 'Governance',
        icon: 'view',
        run: () => onSelectView('security'),
      },
      {
        id: 'cmd:projects',
        group: 'IDE Views',
        label: 'Switch or Create Project Workspace',
        detail: 'Workspaces',
        icon: 'view',
        run: () => onSelectView('projects'),
      },
      {
        id: 'cmd:tests',
        group: 'Execution',
        label: 'Run Isolated Sandbox Test Suite',
        detail: 'Verify',
        icon: 'action',
        run: () => {
          onSelectView('workspace');
          onRunAllTests();
        },
      },
      {
        id: 'cmd:diff',
        group: 'Execution',
        label: 'Inspect Side-by-Side Monaco Diff',
        detail: 'Git Diff',
        icon: 'action',
        run: () => {
          onSelectView('workspace');
          onOpenDiffTab();
        },
      },
      {
        id: 'cmd:preview',
        group: 'Execution',
        label: 'Open Live Interactive App Preview',
        detail: 'Browser',
        icon: 'action',
        run: () => {
          onSelectView('workspace');
          onOpenPreviewTab();
        },
      },
      {
        id: 'cmd:preset-vip',
        group: 'Autonomous Missions',
        label: 'Autonomous Mission: Add VIP30 flash-sale coupon & live banner',
        detail: 'Gemini Autonomous',
        icon: 'agent',
        run: () => {
          onSelectView('workspace');
          onRunAutonomousPreset(
            'Add a VIP30 (30% off) flash-sale coupon to checkout pricing logic and display a live VIP30 Flash Sale banner and coupon selector in public/preview.html.'
          );
        },
      },
      {
        id: 'cmd:inline-edit',
        group: 'AI Editing',
        label: 'Open Floating Inline AI Code Edit (Ctrl+K)',
        detail: 'Ctrl+K',
        icon: 'agent',
        run: () => {
          onSelectView('workspace');
          onOpenInlineEdit?.();
        },
      },
      {
        id: 'cmd:checkpoint',
        group: 'Workspace Safety',
        label: 'Save Full Workspace Checkpoint Snapshot',
        detail: 'Rollback',
        icon: 'action',
        run: () => {
          onCreateCheckpoint?.();
        },
      },
      {
        id: 'cmd:tauri',
        group: 'Windows Desktop',
        label: 'Open Pure Rust Windows 11 Studio (.exe / .msi / Auto Bridge)',
        detail: 'Rust Native',
        icon: 'desktop',
        run: onOpenTauriModal,
      },
    ];

    return [...commands, ...fileItems];
  }, [
    files,
    onOpenFile,
    onSelectView,
    onRunAllTests,
    onOpenTauriModal,
    onRunAutonomousPreset,
    onOpenDiffTab,
    onOpenPreviewTab,
    onOpenInlineEdit,
    onCreateCheckpoint,
  ]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return items.slice(0, 14);
    return items
      .filter(
        (item) =>
          item.label.toLowerCase().includes(q) ||
          item.group.toLowerCase().includes(q) ||
          (item.detail?.toLowerCase().includes(q) ?? false)
      )
      .slice(0, 14);
  }, [items, query]);

  useEffect(() => {
    setSelectedIndex(0);
  }, [query]);

  if (!open) return null;

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      onClose();
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      setSelectedIndex((i) => Math.min(filtered.length - 1, i + 1));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setSelectedIndex((i) => Math.max(0, i - 1));
    } else if (e.key === 'Enter' && filtered[selectedIndex]) {
      e.preventDefault();
      const target = filtered[selectedIndex];
      onClose();
      target.run();
    }
  };

  const renderIcon = (item: CommandItem) => {
    if (item.icon === 'file') return <FileCode2 className="w-3.5 h-3.5 text-[#60A5FA]" />;
    if (item.icon === 'agent') return <Sparkles className="w-3.5 h-3.5 text-[#A78BFA]" />;
    if (item.icon === 'desktop') return <Monitor className="w-3.5 h-3.5 text-[#38BDF8]" />;
    if (item.id === 'cmd:models') return <Sliders className="w-3.5 h-3.5 text-[#9AA3B2]" />;
    if (item.id === 'cmd:security') return <Shield className="w-3.5 h-3.5 text-[#9AA3B2]" />;
    if (item.id === 'cmd:projects') return <FolderGit2 className="w-3.5 h-3.5 text-[#9AA3B2]" />;
    if (item.id === 'cmd:tests') return <Terminal className="w-3.5 h-3.5 text-[#22C55E]" />;
    if (item.icon === 'action') return <Play className="w-3.5 h-3.5 text-[#22C55E]" />;
    return <Layers className="w-3.5 h-3.5 text-[#9AA3B2]" />;
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Command Palette"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      className="fixed inset-0 z-50 bg-black/60 flex items-start justify-center pt-[12vh] px-4"
    >
      <div className="w-full max-w-[600px] bg-[#11151E] border border-[#2C3547] rounded-lg shadow-2xl overflow-hidden">
        <div className="px-3.5 py-2.5 border-b border-[#222938] flex items-center gap-2.5">
          <Search className="w-4 h-4 text-[#6B7485] shrink-0" aria-hidden="true" />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={handleKeyDown}
            placeholder="Type a file path, IDE command, or autonomous mission..."
            className="flex-1 bg-transparent text-[13.5px] text-white placeholder-[#5C6678] focus:outline-none"
          />
          <span className="text-[10.5px] font-mono text-[#6B7485] px-1.5 py-0.5 rounded bg-[#181E2B]">
            ESC
          </span>
        </div>

        <div className="max-h-[380px] overflow-y-auto py-1.5">
          {filtered.length === 0 ? (
            <p className="px-4 py-6 text-center text-[12.5px] text-[#6B7485]">
              No matching files or commands.
            </p>
          ) : (
            filtered.map((item, idx) => {
              const active = idx === selectedIndex;
              return (
                <button
                  key={item.id}
                  type="button"
                  onMouseEnter={() => setSelectedIndex(idx)}
                  onClick={() => {
                    onClose();
                    item.run();
                  }}
                  className={`w-full px-3.5 py-2 flex items-center justify-between gap-3 text-left transition-colors ${
                    active ? 'bg-[#1E2C47] text-white' : 'text-[#C8CFD9] hover:bg-[#171C28]'
                  }`}
                >
                  <span className="flex items-center gap-2.5 min-w-0">
                    {renderIcon(item)}
                    <span className="truncate text-[13px]">{item.label}</span>
                  </span>
                  <span className="text-[11px] font-mono text-[#6B7485] shrink-0">
                    {item.detail ?? item.group}
                  </span>
                </button>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
}
