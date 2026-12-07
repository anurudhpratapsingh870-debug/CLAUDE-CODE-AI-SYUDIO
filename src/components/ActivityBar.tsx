import {
  Files,
  FolderKanban,
  GitBranch,
  Globe,
  Monitor,
  Network,
  ShieldCheck,
  SlidersHorizontal,
} from 'lucide-react';
import type { ViewSection } from '../types/platform';

export type ExplorerSidebarTab = 'files' | 'search' | 'web' | 'git';

interface ActivityBarProps {
  activeView: ViewSection;
  sidebarTab: ExplorerSidebarTab;
  showSidebar: boolean;
  modifiedCount: number;
  pendingApprovalsCount: number;
  onSelectWorkspaceTab: (tab: ExplorerSidebarTab) => void;
  onSelectView: (view: ViewSection) => void;
  onOpenTauriModal: () => void;
}

export function ActivityBar({
  activeView,
  sidebarTab,
  showSidebar,
  modifiedCount,
  pendingApprovalsCount,
  onSelectWorkspaceTab,
  onSelectView,
  onOpenTauriModal,
}: ActivityBarProps) {
  const isTabActive = (tab: ExplorerSidebarTab) =>
    activeView === 'workspace' && showSidebar && sidebarTab === tab;

  const railBtnClass = (active: boolean) =>
    `relative w-12 h-11 flex items-center justify-center transition-colors ${
      active
        ? 'text-white bg-[#131823]'
        : 'text-[#6B7485] hover:text-[#D8DEE9] hover:bg-[#11151E]'
    }`;

  return (
    <aside
      aria-label="IDE Activity Bar"
      className="w-12 bg-[#090B10] border-r border-[#1E2430] flex flex-col items-center justify-between py-1 shrink-0 select-none z-20"
    >
      <div className="flex flex-col items-center w-full">
        <button
          type="button"
          onClick={() => onSelectWorkspaceTab('files')}
          aria-label="Explorer"
          title="File Explorer"
          className={railBtnClass(isTabActive('files'))}
        >
          {isTabActive('files') && (
            <span className="absolute left-0 top-1.5 bottom-1.5 w-0.5 bg-[#3B82F6]" />
          )}
          <Files className="w-[19px] h-[19px]" aria-hidden="true" />
        </button>

        <button
          type="button"
          onClick={() => onSelectWorkspaceTab('web')}
          aria-label="Web Research and Code Search"
          title="Live Internet Search & Code Search"
          className={railBtnClass(isTabActive('web') || isTabActive('search'))}
        >
          {(isTabActive('web') || isTabActive('search')) && (
            <span className="absolute left-0 top-1.5 bottom-1.5 w-0.5 bg-[#3B82F6]" />
          )}
          <Globe className="w-[19px] h-[19px]" aria-hidden="true" />
        </button>

        <button
          type="button"
          onClick={() => onSelectWorkspaceTab('git')}
          aria-label="Source Control and Git Worktrees"
          title="Source Control & Worktrees"
          className={railBtnClass(isTabActive('git'))}
        >
          {isTabActive('git') && (
            <span className="absolute left-0 top-1.5 bottom-1.5 w-0.5 bg-[#3B82F6]" />
          )}
          <GitBranch className="w-[19px] h-[19px]" aria-hidden="true" />
          {modifiedCount > 0 && (
            <span className="absolute bottom-1.5 right-1.5 min-w-[15px] h-[15px] px-1 rounded bg-[#2563EB] text-[9.5px] font-mono font-semibold text-white flex items-center justify-center tabular-nums">
              {modifiedCount}
            </span>
          )}
        </button>

        <div className="w-6 h-px bg-[#1E2430] my-1.5" />

        <button
          type="button"
          onClick={() => onSelectView('agents')}
          aria-label="Agent Canvas"
          title="Multi-Agent Workflow Canvas"
          data-testid="rail-agents-btn"
          className={railBtnClass(activeView === 'agents')}
        >
          {activeView === 'agents' && (
            <span className="absolute left-0 top-1.5 bottom-1.5 w-0.5 bg-[#3B82F6]" />
          )}
          <Network className="w-[19px] h-[19px]" aria-hidden="true" />
          {pendingApprovalsCount > 0 && (
            <span className="absolute bottom-1.5 right-1.5 min-w-[15px] h-[15px] px-1 rounded bg-[#D97706] text-[9.5px] font-mono font-semibold text-white flex items-center justify-center tabular-nums">
              {pendingApprovalsCount}
            </span>
          )}
        </button>

        <button
          type="button"
          onClick={() => onSelectView('models')}
          aria-label="Model Gateway"
          title="Multi-Provider Model Gateway"
          data-testid="rail-models-btn"
          className={railBtnClass(activeView === 'models')}
        >
          {activeView === 'models' && (
            <span className="absolute left-0 top-1.5 bottom-1.5 w-0.5 bg-[#3B82F6]" />
          )}
          <SlidersHorizontal className="w-[19px] h-[19px]" aria-hidden="true" />
        </button>

        <button
          type="button"
          onClick={() => onSelectView('security')}
          aria-label="Security and Governance"
          title="Security Policies, OpenSandbox & Memory"
          data-testid="rail-security-btn"
          className={railBtnClass(activeView === 'security')}
        >
          {activeView === 'security' && (
            <span className="absolute left-0 top-1.5 bottom-1.5 w-0.5 bg-[#3B82F6]" />
          )}
          <ShieldCheck className="w-[19px] h-[19px]" aria-hidden="true" />
        </button>
      </div>

      <div className="flex flex-col items-center w-full">
        <button
          type="button"
          onClick={() => onSelectView('projects')}
          aria-label="Workspaces"
          title="Switch / Create Project Workspaces"
          data-testid="rail-projects-btn"
          className={railBtnClass(activeView === 'projects')}
        >
          {activeView === 'projects' && (
            <span className="absolute left-0 top-1.5 bottom-1.5 w-0.5 bg-[#3B82F6]" />
          )}
          <FolderKanban className="w-[19px] h-[19px]" aria-hidden="true" />
        </button>

        <button
          type="button"
          onClick={onOpenTauriModal}
          aria-label="Windows 11 Desktop Packaging"
          title="Castforge Native — Pure Rust Windows 11 Studio"
          className="w-12 h-11 flex items-center justify-center text-[#6B7485] hover:text-[#60A5FA] hover:bg-[#11151E] transition-colors"
        >
          <Monitor className="w-[19px] h-[19px]" aria-hidden="true" />
        </button>
      </div>
    </aside>
  );
}
