export type ViewSection = 'projects' | 'workspace' | 'agents' | 'models' | 'security';

export type AgentRole =
  | 'orchestrator'
  | 'research'
  | 'architect'
  | 'coder'
  | 'tester'
  | 'security'
  | 'integrator';

export type TaskStatus =
  | 'pending'
  | 'running'
  | 'awaiting_approval'
  | 'completed'
  | 'failed'
  | 'blocked';

export type TaskCategory =
  | 'simple_edit'
  | 'repo_understanding'
  | 'complex_architecture'
  | 'large_implementation'
  | 'debugging'
  | 'code_review'
  | 'security_analysis'
  | 'documentation';

export type OperationType =
  | 'read_files'
  | 'edit_files'
  | 'run_tests'
  | 'install_packages'
  | 'external_network'
  | 'delete_directories'
  | 'access_credentials'
  | 'deploy_production'
  | 'destructive_commands';

export type PolicyAction =
  | 'allow'
  | 'allow_workspace'
  | 'policy_controlled'
  | 'restricted'
  | 'ask'
  | 'never_expose'
  | 'explicit_approval';

export interface SecurityPolicyRule {
  operation: OperationType;
  label: string;
  description: string;
  action: PolicyAction;
  locked?: boolean;
}

export interface ProjectFile {
  path: string;
  language: 'typescript' | 'tsx' | 'css' | 'json' | 'html' | 'markdown';
  content: string;
  originalContent: string;
  ownerAgentId?: string;
  worktreeBranch?: string;
}

export interface GitWorktree {
  branch: string;
  agentId: string;
  agentName: string;
  baseBranch: string;
  ownedFiles: string[];
  status: 'active' | 'ready_to_merge' | 'merged' | 'conflict';
  commits: number;
}

export interface ApprovalRequest {
  id: string;
  taskId: string;
  agentName: string;
  operation: OperationType;
  commandOrAction: string;
  riskLevel: 'medium' | 'high' | 'critical';
  reason: string;
  status: 'pending' | 'approved' | 'rejected';
  requestedAt: string;
}

export interface AgentTask {
  id: string;
  title: string;
  description: string;
  role: AgentRole;
  agentName: string;
  category: TaskCategory;
  status: TaskStatus;
  dependsOn: string[];
  ownedFiles: string[];
  worktreeBranch: string;
  assignedModelId: string;
  progress: number;
  retries: number;
  summary?: string;
  logs: string[];
  approvalRequestId?: string;
}

export interface ModelCapabilities {
  toolCalling: 'verified' | 'partial' | 'experimental';
  structuredOutputs: 'verified' | 'partial' | 'experimental';
  contextCaching: boolean;
  parallelToolCalls: boolean;
  streaming: boolean;
}

export interface ModelProfile {
  id: string;
  name: string;
  provider: 'Google Gemini' | 'Anthropic' | 'OpenAI' | 'DeepSeek' | 'Qwen' | 'Local (Ollama / vLLM)';
  gatewayRoute: string;
  liveBackend: boolean;
  contextWindowK: number;
  codingScore: number;
  reasoningScore: number;
  latencyMs: number;
  costTier: 'economy' | 'balanced' | 'frontier' | 'local';
  available: boolean;
  capabilities: ModelCapabilities;
}

export interface RoutingRule {
  category: TaskCategory;
  label: string;
  strategy: string;
  recommendedModelId: string;
  overrideModelId: string | null;
}

export interface SandboxConfig {
  runtime: 'local_docker' | 'cloud_microvm';
  cpuCores: number;
  memoryGb: number;
  diskGb: number;
  networkAccess: 'isolated' | 'allowlist' | 'restricted';
  playwrightIsolatedContexts: boolean;
  hostFilesystemMount: 'workspace_only';
  snapshotOnTaskStart: boolean;
}

export type MemoryTier = 'session' | 'project' | 'user';

export interface MemoryEntry {
  id: string;
  tier: MemoryTier;
  title: string;
  content: string;
  category: string;
  version: number;
  updatedAt: string;
}

export interface TestCaseResult {
  id: string;
  suite: string;
  name: string;
  filePath: string;
  status: 'passed' | 'failed';
  durationMs: number;
  errorMessage?: string;
}

export interface DiagnosticItem {
  id: string;
  filePath: string;
  line: number;
  column?: number;
  endLine?: number;
  endColumn?: number;
  code?: string;
  severity: 'error' | 'warning' | 'info';
  source: 'typescript' | 'syntax' | 'security' | 'lint';
  message: string;
}

export interface AuditEvent {
  id: string;
  timestamp: string;
  actor: string;
  action: string;
  target: string;
  outcome: 'allowed' | 'approved' | 'rejected' | 'blocked' | 'completed' | 'failed';
  details: string;
}

export interface TerminalEntry {
  id: string;
  type: 'command' | 'stdout' | 'stderr' | 'policy';
  text: string;
  timestamp: string;
}

export interface CheckpointRecord {
  id: string;
  label: string;
  trigger: 'manual' | 'pre-mission' | 'pre-inline-edit' | 'import';
  createdAt: string;
  changedFiles: string[];
  files: Array<{
    path: string;
    language: ProjectFile['language'];
    content: string;
    originalContent: string;
  }>;
}

export interface AgentTraceStep {
  id: string;
  turn: number;
  tool:
    | 'plan'
    | 'list_files'
    | 'read_file'
    | 'grep_search'
    | 'write_file'
    | 'run_typecheck'
    | 'run_tests'
    | 'web_search'
    | 'self_heal'
    | 'complete';
  status: 'running' | 'completed' | 'error';
  summary: string;
  detail?: string;
  touchedFiles?: string[];
  durationMs?: number;
  timestamp: string;
}

export interface DiffHunk {
  id: string;
  index: number;
  originalStart: number;
  originalCount: number;
  modifiedStart: number;
  modifiedCount: number;
  addedCount: number;
  removedCount: number;
  originalLines: string[];
  modifiedLines: string[];
  header: string;
}

export interface ProviderReadiness {
  gemini: boolean;
  anthropic: boolean;
  openai: boolean;
  deepseek: boolean;
  qwen: boolean;
  ollama: boolean;
}

export interface ProjectWorkspace {
  id: string;
  name: string;
  slug: string;
  description: string;
  stack: string[];
  targetEnvironment: 'local' | 'cloud';
  defaultBranch: string;
  lastUpdated: string;
  sourceUrl?: string;
  files: ProjectFile[];
  worktrees: GitWorktree[];
  tasks: AgentTask[];
  approvals: ApprovalRequest[];
  checkpoints?: CheckpointRecord[];
}

export interface SymbolNode {
  name: string;
  kind: 'function' | 'class' | 'interface' | 'const' | 'type';
  filePath: string;
  line: number;
  exported: boolean;
}

export interface DependencyEdge {
  from: string;
  to: string;
  specifier: string;
}

export interface SearchHit {
  filePath: string;
  line: number;
  column: number;
  snippet: string;
}

export interface DiffLine {
  type: 'context' | 'added' | 'removed';
  oldLineNumber: number | null;
  newLineNumber: number | null;
  content: string;
}

export interface WebSearchCitation {
  title: string;
  uri: string;
  snippet?: string;
}

export interface WebSearchResult {
  query: string;
  source: 'gemini_google_search' | 'live_web_index';
  summary: string;
  citations: WebSearchCitation[];
  searchedAt: string;
}
