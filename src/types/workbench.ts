import type { AgentTraceStep } from './platform';

export type WorkbenchTheme = 'light' | 'dark';

export type WorkbenchNavView =
  | 'home'
  | 'thread'
  | 'projects'
  | 'scheduled'
  | 'customize';

export type WorkbenchDrawerTab =
  | 'diff'
  | 'terminal'
  | 'files'
  | 'checkpoints';

export type PermissionMode = 'plan' | 'ask' | 'auto';
export type ReasoningEffort = 'low' | 'medium' | 'high';

export interface EditedFileSummary {
  path: string;
  added: number;
  removed: number;
}

export interface ThreadMessage {
  id: string;
  role: 'user' | 'assistant';
  content: string;
  timestamp: string;
  modelLabel?: string;
  effort?: ReasoningEffort;
  permissionMode?: PermissionMode;
  traceSummary?: string;
  traceSteps?: AgentTraceStep[];
  editedFiles?: EditedFileSummary[];
}

export interface InlineDiffComment {
  id: string;
  filePath: string;
  lineNumber: number;
  lineSnippet: string;
  body: string;
  createdAt: string;
  resolved: boolean;
}

export interface SessionThread {
  id: string;
  title: string;
  projectId: string;
  projectSlug: string;
  worktreeBranch: string;
  status: 'idle' | 'running' | 'awaiting_approval' | 'ready_for_review' | 'completed';
  permissionMode: PermissionMode;
  modelId: string;
  effort: ReasoningEffort;
  updatedAt: string;
  messages: ThreadMessage[];
  inlineComments: InlineDiffComment[];
}

export interface ScheduledAutomation {
  id: string;
  name: string;
  cadence: string;
  description: string;
  prompt: string;
  worktreeIsolation: boolean;
  enabled: boolean;
  lastRunAt: string;
  lastStatus: 'passed' | 'attention' | 'never';
}

export interface LifecycleHookRule {
  id: string;
  event: 'PreToolUse' | 'PostToolUse' | 'Stop';
  matcher: string;
  command: string;
  description: string;
  enabled: boolean;
  locked?: boolean;
}

export interface McpConnector {
  name: string;
  command: string;
  args: string;
  enabled: boolean;
  tools: Array<{ name: string; description: string }>;
}

export interface WorkbenchCustomizeConfig {
  agentsMd: string;
  hooks: LifecycleHookRule[];
  mcpConnectors: McpConnector[];
}

export interface RustManifestFile {
  path: string;
  label: string;
  category: string;
  bytes: number;
  lines: number;
  content: string;
}

export interface RustManifestPayload {
  crateName: string;
  targetTriple: string;
  moduleCount: number;
  totalLines: number;
  files: RustManifestFile[];
}
