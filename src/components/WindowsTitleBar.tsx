import { useEffect, useRef, useState } from 'react';
import {
  Command,
  Cpu,
  Monitor,
  PanelBottom,
  PanelLeft,
  PanelRight,
  Search,
} from 'lucide-react';
import type { ViewSection } from '../types/platform';

interface WindowsTitleBarProps {
  projectName: string;
  activeBranch: string;
  activeView: ViewSection;
  showSidebar: boolean;
  showBottomPanel: boolean;
  showRightPanel: boolean;
  bridgeConnected?: boolean;
  onToggleSidebar: () => void;
  onToggleBottomPanel: () => void;
  onToggleRightPanel: () => void;
  onOpenCommandPalette: () => void;
  onOpenTauriModal: () => void;
  onSelectView: (view: ViewSection) => void;
  onTriggerNewFile: () => void;
  onRunAllTests: () => void;
  onNewMission: () => void;
  onStepOrchestrator: () => void;
  onSwitchToMissionControl?: () => void;
}

type MenuKey = 'file' | 'view' | 'agents' | 'terminal' | 'desktop';

export function WindowsTitleBar({
  projectName,
  activeBranch,
  activeView,
  showSidebar,
  showBottomPanel,
  showRightPanel,
  bridgeConnected = false,
  onToggleSidebar,
  onToggleBottomPanel,
  onToggleRightPanel,
  onOpenCommandPalette,
  onOpenTauriModal,
  onSelectView,
  onTriggerNewFile,
  onRunAllTests,
  onNewMission,
  onStepOrchestrator,
  onSwitchToMissionControl,
}: WindowsTitleBarProps) {
  const [openMenu, setOpenMenu] = useState<MenuKey | null>(null);
  const menuBarRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const handleOutside = (e: MouseEvent) => {
      if (menuBarRef.current && !menuBarRef.current.contains(e.target as Node)) {
        setOpenMenu(null);
      }
    };
    document.addEventListener('mousedown', handleOutside);
    return () => document.removeEventListener('mousedown', handleOutside);
  }, []);

  const runAction = (fn: () => void) => {
    setOpenMenu(null);
    fn();
  };

  const menus: Record<
    MenuKey,
    { label: string; items: Array<{ label: string; shortcut?: string; action: () => void }> }
  > = {
    file: {
      label: 'File',
      items: [
        {
          label: 'New File in Workspace',
          shortcut: 'Ctrl+N',
          action: () => {
            onSelectView('workspace');
            onTriggerNewFile();
          },
        },
        {
          label: 'Open / Switch Workspace...',
          shortcut: 'Ctrl+O',
          action: () => onSelectView('projects'),
        },
        {
          label: 'Command Palette...',
          shortcut: 'Ctrl+P',
          action: onOpenCommandPalette,
        },
      ],
    },
    view: {
      label: 'View',
      items: [
        {
          label: 'Coding Workspace (Monaco IDE)',
          action: () => onSelectView('workspace'),
        },
        {
          label: 'Agent Canvas (Multi-Agent DAG)',
          action: () => onSelectView('agents'),
        },
        {
          label: 'Model Gateway (LiteLLM)',
          action: () => onSelectView('models'),
        },
        {
          label: 'Security & Sandbox Governance',
          action: () => onSelectView('security'),
        },
        {
          label: showSidebar ? 'Hide Left Explorer' : 'Show Left Explorer',
          shortcut: 'Ctrl+B',
          action: onToggleSidebar,
        },
        {
          label: showRightPanel ? 'Hide Autonomous Composer' : 'Show Autonomous Composer',
          action: onToggleRightPanel,
        },
      ],
    },
    agents: {
      label: 'Agents',
      items: [
        {
          label: 'New Autonomous Mission',
          shortcut: 'Ctrl+L',
          action: onNewMission,
        },
        {
          label: 'Open Multi-Agent Canvas',
          action: () => onSelectView('agents'),
        },
        {
          label: 'Advance Ready DAG Agents',
          action: onStepOrchestrator,
        },
      ],
    },
    terminal: {
      label: 'Terminal',
      items: [
        {
          label: showBottomPanel ? 'Hide Sandbox Terminal' : 'Show Sandbox Terminal',
          shortcut: 'Ctrl+J',
          action: () => {
            onSelectView('workspace');
            onToggleBottomPanel();
          },
        },
        {
          label: 'Run Isolated Test Suite',
          action: onRunAllTests,
        },
      ],
    },
    desktop: {
      label: 'Desktop',
      items: [
        {
          label: 'Pure Rust Windows 11 Studio (.exe / .msi)...',
          action: onOpenTauriModal,
        },
      ],
    },
  };

  return (
    <header className="h-9 bg-[#090B10] border-b border-[#1E2430] px-2.5 flex items-center justify-between gap-3 shrink-0 select-none z-30">
      {/* Left: App Brand + Windows Menu Bar */}
      <div className="flex items-center gap-1 min-w-0" ref={menuBarRef}>
        <button
          type="button"
          onClick={() => onSelectView('workspace')}
          className="flex items-center gap-2 px-1.5 py-1 rounded hover:bg-[#171C26] transition-colors shrink-0"
          title="Castforge Autonomous Engineering IDE"
        >
          <span className="w-5 h-5 rounded bg-[#1E3A8A] border border-[#3B82F6]/60 flex items-center justify-center">
            <Cpu className="w-3 h-3 text-[#93C5FD]" aria-hidden="true" />
          </span>
          <span className="font-display text-[12.5px] font-semibold text-white tracking-tight">
            Castforge
          </span>
        </button>

        <nav aria-label="Application menu" className="hidden md:flex items-center gap-0.5 ml-1">
          {(Object.keys(menus) as MenuKey[]).map((key) => {
            const menu = menus[key];
            const isOpen = openMenu === key;
            return (
              <div key={key} className="relative">
                <button
                  type="button"
                  onClick={() => setOpenMenu(isOpen ? null : key)}
                  onMouseEnter={() => {
                    if (openMenu !== null) setOpenMenu(key);
                  }}
                  className={`px-2 py-1 text-[12px] rounded transition-colors ${
                    isOpen
                      ? 'bg-[#1D2535] text-white'
                      : 'text-[#9AA3B2] hover:text-white hover:bg-[#151A24]'
                  }`}
                >
                  {menu.label}
                </button>
                {isOpen && (
                  <div className="absolute left-0 top-full mt-1 w-64 bg-[#121620] border border-[#2A3242] rounded-md shadow-2xl py-1 z-50">
                    {menu.items.map((item) => (
                      <button
                        key={item.label}
                        type="button"
                        onClick={() => runAction(item.action)}
                        className="w-full px-3 py-1.5 text-left text-[12px] text-[#D8DEE9] hover:bg-[#23324D] hover:text-white flex items-center justify-between gap-3 transition-colors"
                      >
                        <span className="truncate">{item.label}</span>
                        {item.shortcut && (
                          <span className="text-[10.5px] font-mono text-[#6B7485] shrink-0">
                            {item.shortcut}
                          </span>
                        )}
                      </button>
                    ))}
                  </div>
                )}
              </div>
            );
          })}
        </nav>
      </div>

      {/* Center: Windows 11 / Cursor Command Bar */}
      <button
        type="button"
        onClick={onOpenCommandPalette}
        data-testid="command-palette-trigger"
        className="flex-1 max-w-[460px] h-6.5 px-3 bg-[#121620] hover:bg-[#171C28] border border-[#242B3A] rounded flex items-center justify-between gap-2 text-[11.5px] text-[#8C95A6] hover:text-[#D8DEE9] transition-colors min-w-0"
      >
        <span className="flex items-center gap-2 truncate">
          <Search className="w-3.5 h-3.5 text-[#6B7485] shrink-0" aria-hidden="true" />
          <span className="truncate text-[#C8CFD9] font-medium">{projectName}</span>
          <span className="text-[#4B5568] hidden sm:inline">·</span>
          <span className="text-[#6B7485] font-mono text-[11px] hidden sm:inline truncate">
            {activeBranch}
          </span>
        </span>
        <span className="inline-flex items-center gap-1 text-[10.5px] font-mono text-[#6B7485] shrink-0">
          <Command className="w-3 h-3" aria-hidden="true" />
          Ctrl+P
        </span>
      </button>

      {/* Right: IDE Pane Layout Toggles + Native Windows Tauri 2 Trigger */}
      <div className="flex items-center gap-1 shrink-0">
        {activeView === 'workspace' && (
          <div className="hidden sm:flex items-center gap-0.5 mr-1 border-r border-[#1E2430] pr-1.5">
            <button
              type="button"
              onClick={onToggleSidebar}
              aria-label="Toggle left sidebar"
              title="Toggle Left Explorer"
              className={`p-1 rounded transition-colors ${
                showSidebar
                  ? 'text-[#D8DEE9] bg-[#1A2130]'
                  : 'text-[#6B7485] hover:text-white hover:bg-[#151A24]'
              }`}
            >
              <PanelLeft className="w-3.5 h-3.5" aria-hidden="true" />
            </button>
            <button
              type="button"
              onClick={onToggleBottomPanel}
              aria-label="Toggle bottom terminal panel"
              title="Toggle Sandbox Terminal & Tests"
              className={`p-1 rounded transition-colors ${
                showBottomPanel
                  ? 'text-[#D8DEE9] bg-[#1A2130]'
                  : 'text-[#6B7485] hover:text-white hover:bg-[#151A24]'
              }`}
            >
              <PanelBottom className="w-3.5 h-3.5" aria-hidden="true" />
            </button>
            <button
              type="button"
              onClick={onToggleRightPanel}
              aria-label="Toggle autonomous composer"
              title="Toggle Autonomous Composer"
              className={`p-1 rounded transition-colors ${
                showRightPanel
                  ? 'text-[#D8DEE9] bg-[#1A2130]'
                  : 'text-[#6B7485] hover:text-white hover:bg-[#151A24]'
              }`}
            >
              <PanelRight className="w-3.5 h-3.5" aria-hidden="true" />
            </button>
          </div>
        )}

        {onSwitchToMissionControl && (
          <button
            type="button"
            onClick={onSwitchToMissionControl}
            data-testid="switch-to-v3-mission-btn"
            className="inline-flex items-center gap-1.5 px-2.5 py-1 text-[11.5px] font-medium text-white bg-[#2563EB] hover:bg-[#1D4ED8] rounded transition-colors"
            title="Switch to Castforge v3 Mission Control (Claude Code & Codex Upgrade)"
          >
            <Cpu className="w-3.5 h-3.5" aria-hidden="true" />
            <span className="hidden lg:inline">v3 Mission Control</span>
            <span className="lg:hidden">v3</span>
          </button>
        )}

        <button
          type="button"
          onClick={onOpenTauriModal}
          data-testid="windows-desktop-btn"
          className={`inline-flex items-center gap-1.5 px-2.5 py-1 text-[11.5px] font-medium border rounded transition-colors ${
            bridgeConnected
              ? 'text-[#BBF7D0] bg-[#102619] hover:bg-[#153322] border-[#22C55E]/50'
              : 'text-[#D8DEE9] bg-[#141924] hover:bg-[#1D2535] border-[#283142]'
          }`}
          title="Open Pure Rust Windows 11 Studio, Auto Bridge, and .exe/.msi Builder"
        >
          <Monitor
            className={`w-3.5 h-3.5 ${bridgeConnected ? 'text-[#4ADE80]' : 'text-[#60A5FA]'}`}
            aria-hidden="true"
          />
          <span className="hidden lg:inline">
            {bridgeConnected ? 'Rust Native Live' : 'Windows Rust App'}
          </span>
          <span className="lg:hidden">Win11</span>
        </button>
      </div>
    </header>
  );
}
