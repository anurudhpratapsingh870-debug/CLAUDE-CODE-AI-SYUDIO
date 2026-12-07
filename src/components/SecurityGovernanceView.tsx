import { useState } from 'react';
import { Database, Lock, Plus, Search, Shield, Trash2 } from 'lucide-react';
import type {
  MemoryEntry,
  MemoryTier,
  OperationType,
  PolicyAction,
  SandboxConfig,
  SecurityPolicyRule,
} from '../types/platform';

interface SecurityGovernanceViewProps {
  policies: SecurityPolicyRule[];
  sandboxConfig: SandboxConfig;
  memoryEntries: MemoryEntry[];
  onUpdatePolicy: (operation: OperationType, action: PolicyAction) => void;
  onUpdateSandbox: (patch: Partial<SandboxConfig>) => void;
  onAddMemory: (entry: { tier: MemoryTier; title: string; category: string; content: string }) => void;
  onDeleteMemory: (id: string) => void;
}

const POLICY_OPTIONS: Array<{ value: PolicyAction; label: string }> = [
  { value: 'allow', label: 'Allow' },
  { value: 'allow_workspace', label: 'Allow within workspace' },
  { value: 'policy_controlled', label: 'Policy-controlled' },
  { value: 'restricted', label: 'Restricted' },
  { value: 'ask', label: 'Ask' },
  { value: 'explicit_approval', label: 'Explicit approval' },
];

export function SecurityGovernanceView({
  policies,
  sandboxConfig,
  memoryEntries,
  onUpdatePolicy,
  onUpdateSandbox,
  onAddMemory,
  onDeleteMemory,
}: SecurityGovernanceViewProps) {
  const [activeTier, setActiveTier] = useState<'all' | MemoryTier>('all');
  const [memoryQuery, setMemoryQuery] = useState('');
  const [newTier, setNewTier] = useState<MemoryTier>('project');
  const [newTitle, setNewTitle] = useState('');
  const [newCategory, setNewCategory] = useState('Architecture Decision');
  const [newContent, setNewContent] = useState('');
  const [memError, setMemError] = useState('');

  const filteredMemory = memoryEntries.filter((entry) => {
    if (activeTier !== 'all' && entry.tier !== activeTier) return false;
    if (!memoryQuery.trim()) return true;
    const q = memoryQuery.toLowerCase();
    return (
      entry.title.toLowerCase().includes(q) ||
      entry.content.toLowerCase().includes(q) ||
      entry.category.toLowerCase().includes(q)
    );
  });

  const handleAddMemory = (e: React.FormEvent) => {
    e.preventDefault();
    if (newTitle.trim().length < 3) {
      setMemError('Enter a concise title (at least 3 characters).');
      return;
    }
    if (newContent.trim().length < 8) {
      setMemError('Enter structured guidance or rationale (at least 8 characters).');
      return;
    }
    setMemError('');
    onAddMemory({
      tier: newTier,
      title: newTitle.trim(),
      category: newCategory.trim() || 'Convention',
      content: newContent.trim(),
    });
    setNewTitle('');
    setNewContent('');
  };

  return (
    <main className="flex-1 overflow-y-auto bg-[#0C0E12]">
      <div className="max-w-[1240px] mx-auto px-8 py-8 space-y-8">
        {/* Page Header */}
        <div className="pb-6 border-b border-[#242A36]">
          <h1 className="font-display text-2xl font-semibold text-white tracking-tight">
            Security Policy, Sandbox Runtime & Project Memory
          </h1>
          <p className="mt-1.5 text-[14px] text-[#9AA3B2]">
            Control autonomous execution boundaries, isolated container limits, and structured versioned
            memory across session, project, and user scopes.
          </p>
        </div>

        {/* Permission Policy + Sandbox Profile Split */}
        <div className="grid grid-cols-1 lg:grid-cols-12 gap-6 items-start">
          {/* Permission & Policy Engine */}
          <section
            aria-labelledby="policy-matrix-heading"
            className="lg:col-span-7 border border-[#242A36] rounded-lg bg-[#11141A]"
          >
            <div className="px-5 py-4 border-b border-[#242A36] flex items-center justify-between">
              <h2
                id="policy-matrix-heading"
                className="font-display text-[15px] font-semibold text-white flex items-center gap-2"
              >
                <Shield className="w-4 h-4 text-[#60A5FA]" aria-hidden="true" />
                Permission & Approval Policy Engine
              </h2>
              <span className="text-[12px] text-[#8C95A6]">Enforced live on agents & shell</span>
            </div>

            <div className="divide-y divide-[#242A36]">
              {policies.map((rule) => (
                <div
                  key={rule.operation}
                  className="px-5 py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-3"
                >
                  <div className="min-w-0">
                    <div className="text-[13px] font-medium text-white flex items-center gap-2">
                      <span>{rule.label}</span>
                      {rule.locked && (
                        <Lock className="w-3.5 h-3.5 text-[#EF4444]" aria-label="Immutable security rule" />
                      )}
                    </div>
                    <p className="text-[12px] text-[#8C95A6] mt-0.5">{rule.description}</p>
                  </div>

                  <div className="shrink-0">
                    {rule.locked ? (
                      <span className="font-mono text-[12px] text-[#EF4444]">
                        Never expose to model
                      </span>
                    ) : (
                      <select
                        aria-label={`Policy for ${rule.label}`}
                        value={rule.action}
                        onChange={(e) =>
                          onUpdatePolicy(rule.operation, e.target.value as PolicyAction)
                        }
                        className="px-2.5 py-1.5 text-[12px] bg-[#0C0E12] border border-[#2A3242] rounded-md text-[#E6E9EF] focus:outline-none focus:border-[#3B82F6]"
                      >
                        {POLICY_OPTIONS.map((opt) => (
                          <option key={opt.value} value={opt.value}>
                            {opt.label}
                          </option>
                        ))}
                      </select>
                    )}
                  </div>
                </div>
              ))}
            </div>
          </section>

          {/* OpenSandbox Runtime Configuration */}
          <section
            aria-labelledby="sandbox-config-heading"
            className="lg:col-span-5 border border-[#242A36] rounded-lg bg-[#11141A] p-5 space-y-5"
          >
            <div>
              <h2 id="sandbox-config-heading" className="font-display text-[15px] font-semibold text-white">
                OpenSandbox Execution Profile
              </h2>
              <p className="text-[12px] text-[#8C95A6] mt-1">
                One isolated sandbox per project task with resource limits and zero unrestricted host mounts.
              </p>
            </div>

            {/* Runtime selector */}
            <div>
              <span className="block text-[12px] font-medium text-[#9AA3B2] mb-2">Execution Backend</span>
              <div className="grid grid-cols-2 gap-1 p-1 bg-[#0C0E12] border border-[#242A36] rounded-md">
                <button
                  type="button"
                  onClick={() => onUpdateSandbox({ runtime: 'local_docker' })}
                  className={`px-3 py-1.5 text-[12px] font-medium rounded transition-colors ${
                    sandboxConfig.runtime === 'local_docker'
                      ? 'bg-[#1B202B] text-white'
                      : 'text-[#8C95A6] hover:text-white'
                  }`}
                >
                  Local Docker
                </button>
                <button
                  type="button"
                  onClick={() => onUpdateSandbox({ runtime: 'cloud_microvm' })}
                  className={`px-3 py-1.5 text-[12px] font-medium rounded transition-colors ${
                    sandboxConfig.runtime === 'cloud_microvm'
                      ? 'bg-[#1B202B] text-white'
                      : 'text-[#8C95A6] hover:text-white'
                  }`}
                >
                  Cloud MicroVM
                </button>
              </div>
            </div>

            {/* Resource quotas */}
            <div className="grid grid-cols-3 gap-3">
              <div>
                <label htmlFor="sb-cpu" className="block text-[12px] text-[#8C95A6] mb-1">
                  CPU Limit
                </label>
                <select
                  id="sb-cpu"
                  value={sandboxConfig.cpuCores}
                  onChange={(e) => onUpdateSandbox({ cpuCores: Number(e.target.value) })}
                  className="w-full px-2.5 py-1.5 text-[12px] font-mono tabular-nums bg-[#0C0E12] border border-[#2A3242] rounded-md text-white"
                >
                  <option value={2}>2 vCPU</option>
                  <option value={4}>4 vCPU</option>
                  <option value={8}>8 vCPU</option>
                </select>
              </div>
              <div>
                <label htmlFor="sb-ram" className="block text-[12px] text-[#8C95A6] mb-1">
                  RAM Cap
                </label>
                <select
                  id="sb-ram"
                  value={sandboxConfig.memoryGb}
                  onChange={(e) => onUpdateSandbox({ memoryGb: Number(e.target.value) })}
                  className="w-full px-2.5 py-1.5 text-[12px] font-mono tabular-nums bg-[#0C0E12] border border-[#2A3242] rounded-md text-white"
                >
                  <option value={4}>4 GB</option>
                  <option value={8}>8 GB</option>
                  <option value={16}>16 GB</option>
                </select>
              </div>
              <div>
                <label htmlFor="sb-disk" className="block text-[12px] text-[#8C95A6] mb-1">
                  Disk Quota
                </label>
                <select
                  id="sb-disk"
                  value={sandboxConfig.diskGb}
                  onChange={(e) => onUpdateSandbox({ diskGb: Number(e.target.value) })}
                  className="w-full px-2.5 py-1.5 text-[12px] font-mono tabular-nums bg-[#0C0E12] border border-[#2A3242] rounded-md text-white"
                >
                  <option value={10}>10 GB</option>
                  <option value={20}>20 GB</option>
                  <option value={50}>50 GB</option>
                </select>
              </div>
            </div>

            <div>
              <label htmlFor="sb-network" className="block text-[12px] text-[#8C95A6] mb-1">
                Network Egress Mode
              </label>
              <select
                id="sb-network"
                value={sandboxConfig.networkAccess}
                onChange={(e) =>
                  onUpdateSandbox({
                    networkAccess: e.target.value as SandboxConfig['networkAccess'],
                  })
                }
                className="w-full px-2.5 py-1.5 text-[12px] bg-[#0C0E12] border border-[#2A3242] rounded-md text-white"
              >
                <option value="isolated">Air-gapped (Zero outbound network)</option>
                <option value="restricted">Restricted (Package registries only)</option>
                <option value="allowlist">Allowlist proxy (Reviewed domains)</option>
              </select>
            </div>

            <div className="divide-y divide-[#242A36] border-t border-[#242A36] pt-2">
              <label className="py-2.5 flex items-center justify-between gap-3 cursor-pointer">
                <div>
                  <div className="text-[13px] text-[#E6E9EF]">Isolated Playwright Contexts</div>
                  <div className="text-[12px] text-[#8C95A6]">
                    Prevent cookies and storage from leaking between E2E browser tests.
                  </div>
                </div>
                <input
                  type="checkbox"
                  checked={sandboxConfig.playwrightIsolatedContexts}
                  onChange={(e) =>
                    onUpdateSandbox({ playwrightIsolatedContexts: e.target.checked })
                  }
                  className="w-4 h-4 accent-[#3B82F6] shrink-0"
                />
              </label>

              <label className="py-2.5 flex items-center justify-between gap-3 cursor-pointer">
                <div>
                  <div className="text-[13px] text-[#E6E9EF]">Snapshot on Task Start</div>
                  <div className="text-[12px] text-[#8C95A6]">
                    Enable instant rollback if a coding agent breaks build integrity.
                  </div>
                </div>
                <input
                  type="checkbox"
                  checked={sandboxConfig.snapshotOnTaskStart}
                  onChange={(e) => onUpdateSandbox({ snapshotOnTaskStart: e.target.checked })}
                  className="w-4 h-4 accent-[#3B82F6] shrink-0"
                />
              </label>

              <div className="py-2.5 flex items-center justify-between text-[12px]">
                <span className="text-[#8C95A6]">Host Filesystem Mount</span>
                <span className="font-mono text-[#22C55E]">Workspace directory only</span>
              </div>
            </div>
          </section>
        </div>

        {/* Three-Tier Structured Memory */}
        <section aria-labelledby="memory-heading" className="border border-[#242A36] rounded-lg bg-[#11141A]">
          <div className="p-5 border-b border-[#242A36] flex flex-col md:flex-row md:items-center justify-between gap-4">
            <div>
              <h2
                id="memory-heading"
                className="font-display text-[15px] font-semibold text-white flex items-center gap-2"
              >
                <Database className="w-4 h-4 text-[#60A5FA]" aria-hidden="true" />
                Three-Tier Structured Memory
              </h2>
              <p className="text-[12px] text-[#8C95A6] mt-0.5">
                Searchable, versioned, and correctable memory separated into Session, Project, and User tiers.
              </p>
            </div>

            <div className="flex flex-wrap items-center gap-3">
              <div className="flex items-center gap-1 p-1 bg-[#0C0E12] border border-[#242A36] rounded-md">
                {(
                  [
                    { id: 'all', label: 'All' },
                    { id: 'session', label: 'Session' },
                    { id: 'project', label: 'Project' },
                    { id: 'user', label: 'User' },
                  ] as const
                ).map((tier) => (
                  <button
                    key={tier.id}
                    type="button"
                    onClick={() => setActiveTier(tier.id)}
                    className={`px-2.5 py-1 text-[12px] font-medium rounded transition-colors whitespace-nowrap ${
                      activeTier === tier.id
                        ? 'bg-[#1B202B] text-white'
                        : 'text-[#8C95A6] hover:text-white'
                    }`}
                  >
                    {tier.label}
                  </button>
                ))}
              </div>

              <div className="relative">
                <Search
                  className="w-3.5 h-3.5 text-[#6B7485] absolute left-2.5 top-1/2 -translate-y-1/2"
                  aria-hidden="true"
                />
                <input
                  type="search"
                  aria-label="Search structured memory"
                  value={memoryQuery}
                  onChange={(e) => setMemoryQuery(e.target.value)}
                  placeholder="Search memory..."
                  className="pl-8 pr-3 py-1.5 text-[12px] bg-[#0C0E12] border border-[#2A3242] rounded-md text-white placeholder-[#5C6678] focus:outline-none focus:border-[#3B82F6] w-48"
                />
              </div>
            </div>
          </div>

          {/* Memory Entries List */}
          <div className="divide-y divide-[#242A36]">
            {filteredMemory.length === 0 ? (
              <div className="p-8 text-center text-[13px] text-[#8C95A6]">
                No memory records match your current filter. Add a structured rule below.
              </div>
            ) : (
              filteredMemory.map((entry) => (
                <div
                  key={entry.id}
                  className="px-5 py-4 flex items-start justify-between gap-4 hover:bg-[#151921] transition-colors"
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-2 text-[12px] font-mono text-[#8C95A6]">
                      <span className="capitalize text-[#60A5FA]">{entry.tier} Memory</span>
                      <span aria-hidden="true">·</span>
                      <span>{entry.category}</span>
                      <span aria-hidden="true">·</span>
                      <span className="tabular-nums">v{entry.version}</span>
                      <span aria-hidden="true">·</span>
                      <span className="tabular-nums">{entry.updatedAt}</span>
                    </div>
                    <h3 className="text-[14px] font-medium text-white mt-1">{entry.title}</h3>
                    <p className="text-[13px] text-[#9AA3B2] mt-1 leading-relaxed">{entry.content}</p>
                  </div>
                  <button
                    type="button"
                    aria-label={`Delete memory "${entry.title}"`}
                    onClick={() => onDeleteMemory(entry.id)}
                    className="p-1.5 text-[#6B7485] hover:text-[#EF4444] transition-colors shrink-0 rounded"
                  >
                    <Trash2 className="w-4 h-4" aria-hidden="true" />
                  </button>
                </div>
              ))
            )}
          </div>

          {/* Add Memory Form */}
          <form
            onSubmit={handleAddMemory}
            noValidate
            className="p-5 border-t border-[#242A36] bg-[#0F1218] grid grid-cols-1 md:grid-cols-12 gap-3 items-end"
          >
            <div className="md:col-span-2">
              <label htmlFor="mem-tier" className="block text-[12px] text-[#9AA3B2] mb-1">
                Memory Tier
              </label>
              <select
                id="mem-tier"
                value={newTier}
                onChange={(e) => setNewTier(e.target.value as MemoryTier)}
                className="w-full px-2.5 py-2 text-[12px] bg-[#0C0E12] border border-[#2A3242] rounded-md text-white"
              >
                <option value="project">Project</option>
                <option value="session">Session</option>
                <option value="user">User</option>
              </select>
            </div>
            <div className="md:col-span-3">
              <label htmlFor="mem-title" className="block text-[12px] text-[#9AA3B2] mb-1">
                Rule or Decision Title
              </label>
              <input
                id="mem-title"
                type="text"
                value={newTitle}
                onChange={(e) => setNewTitle(e.target.value)}
                placeholder="e.g. Strict Zod validation on API routes"
                className="w-full px-3 py-2 text-[12px] bg-[#0C0E12] border border-[#2A3242] rounded-md text-white placeholder-[#5C6678] focus:outline-none focus:border-[#3B82F6]"
              />
            </div>
            <div className="md:col-span-5">
              <label htmlFor="mem-content" className="block text-[12px] text-[#9AA3B2] mb-1">
                Structured Guidance
              </label>
              <input
                id="mem-content"
                type="text"
                value={newContent}
                onChange={(e) => setNewContent(e.target.value)}
                placeholder="Describe the convention, invariant, or preference for agents to obey"
                className="w-full px-3 py-2 text-[12px] bg-[#0C0E12] border border-[#2A3242] rounded-md text-white placeholder-[#5C6678] focus:outline-none focus:border-[#3B82F6]"
              />
            </div>
            <div className="md:col-span-2">
              <button
                type="submit"
                className="w-full inline-flex items-center justify-center gap-1.5 px-3 py-2 text-[12px] font-medium text-white bg-[#3B82F6] hover:bg-[#2563EB] rounded-md transition-colors whitespace-nowrap"
              >
                <Plus className="w-3.5 h-3.5" aria-hidden="true" />
                Save Memory
              </button>
            </div>
            {memError && (
              <p role="alert" className="md:col-span-12 text-[12px] text-[#EF4444]">
                {memError}
              </p>
            )}
          </form>
        </section>
      </div>
    </main>
  );
}
