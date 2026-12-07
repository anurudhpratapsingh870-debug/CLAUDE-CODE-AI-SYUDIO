import { useEffect, useState } from 'react';
import {
  Check,
  Copy,
  Cpu,
  Database,
  Download,
  GitBranch,
  GitCompareArrows,
  History,
  Monitor,
  Plug,
  Shield,
  Terminal,
  X,
} from 'lucide-react';
import type { NativeBridgeStatus } from '../engine/runtimeBridge';

interface RustManifestFile {
  path: string;
  label: string;
  category: string;
  bytes: number;
  lines: number;
  content: string;
}

interface RustManifestPayload {
  crateName: string;
  targetTriple: string;
  bridgePort: number;
  moduleCount: number;
  totalLines: number;
  files: RustManifestFile[];
}

interface WindowsNativeStudioModalProps {
  open: boolean;
  bridgeStatus: NativeBridgeStatus;
  pairingToken: string;
  isProbingBridge: boolean;
  onClose: () => void;
  onConnectBridge: (endpoint: string, token: string) => Promise<void>;
  onDisconnectBridge: () => void;
}

export function WindowsNativeStudioModal({
  open,
  onClose,
}: WindowsNativeStudioModalProps) {
  const [tab, setTab] = useState<'overview' | 'source' | 'ci'>('overview');
  const [manifest, setManifest] = useState<RustManifestPayload | null>(null);
  const [selectedFilePath, setSelectedFilePath] = useState<string>(
    'castforge-native/src/engine/autonomous_agent.rs'
  );
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    fetch('/api/rust-native/manifest')
      .then((r) => (r.ok ? r.json() : null))
      .then((data: RustManifestPayload | null) => {
        if (data && Array.isArray(data.files)) {
          setManifest(data);
          if (data.files.length > 0 && !data.files.some((f) => f.path === selectedFilePath)) {
            setSelectedFilePath(data.files[0].path);
          }
        }
      })
      .catch(() => {});
  }, [open, selectedFilePath]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [open, onClose]);

  if (!open) return null;

  const selectedFile =
    manifest?.files.find((f) => f.path === selectedFilePath) ?? manifest?.files[0];
  const ciFile = manifest?.files.find((f) => f.path.includes('build-windows-native.yml'));

  const copyText = (key: string, text: string) => {
    navigator.clipboard?.writeText(text).catch(() => {});
    setCopiedKey(key);
    window.setTimeout(() => setCopiedKey(null), 1800);
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="rust-studio-title"
      data-testid="windows-native-studio-modal"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      className="fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4"
    >
      <div className="w-full max-w-[990px] bg-[#11151E] border border-[#2A3242] rounded-lg shadow-2xl overflow-hidden flex flex-col max-h-[88vh]">
        {/* Header */}
        <div className="px-5 py-3.5 border-b border-[#242A36] flex items-center justify-between bg-[#0B0E14] shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            <Monitor className="w-4 h-4 text-[#60A5FA] shrink-0" aria-hidden="true" />
            <h2
              id="rust-studio-title"
              className="font-display text-[15px] font-semibold text-white truncate"
            >
              Castforge v3 — Pure Rust Claude Code &amp; Codex Upgrade (Desktop + CLI)
            </h2>
            {manifest && (
              <span className="hidden sm:inline text-[11.5px] font-mono text-[#8C95A6] tabular-nums">
                {manifest.moduleCount} files · {manifest.totalLines.toLocaleString()} lines of Rust
              </span>
            )}
          </div>
          <button
            type="button"
            data-testid="rust-studio-close"
            aria-label="Close Windows Native Rust Studio"
            onClick={onClose}
            className="p-1 text-[#8C95A6] hover:text-white rounded"
          >
            <X className="w-4 h-4" aria-hidden="true" />
          </button>
        </div>

        {/* Navigation Tabs */}
        <div className="px-5 pt-2.5 border-b border-[#242A36] flex items-center justify-between gap-4 text-[12.5px] bg-[#0E1117] shrink-0">
          <div className="flex items-center gap-5">
            {(
              [
                { id: 'overview', label: 'v3 Agent Engine Architecture' },
                { id: 'source', label: 'Pure Rust Crate Explorer' },
                { id: 'ci', label: 'Build Desktop + CLI (.exe / .msi)' },
              ] as const
            ).map((t) => (
              <button
                key={t.id}
                type="button"
                data-testid={`rust-studio-tab-${t.id}`}
                onClick={() => setTab(t.id)}
                className={`pb-2.5 border-b-2 font-medium transition-colors ${
                  tab === t.id
                    ? 'text-white border-[#3B82F6]'
                    : 'text-[#8C95A6] border-transparent hover:text-white'
                }`}
              >
                {t.label}
              </button>
            ))}
          </div>

          <span className="pb-2 text-[11.5px] font-mono text-[#4ADE80]">
            Dual Native Binaries · Zero Web Stack
          </span>
        </div>

        {/* Body */}
        <div className="flex-1 min-h-0 overflow-y-auto">
          {tab === 'overview' && (
            <div className="p-5 space-y-5 text-[13px]">
              <p className="text-[#C8CFD9] leading-relaxed">
                <strong className="text-white">Castforge v3.0.0</strong> is a pure-Rust{' '}
                <strong className="text-white">Claude Code &amp; OpenAI Codex upgrade</strong> shipping two native
                binaries from one crate: <code className="font-mono text-[#93C5FD]">castforge.exe</code> (headless CLI
                &amp; interactive REPL) and <code className="font-mono text-[#93C5FD]">castforge-native.exe</code>{' '}
                (60fps GPU Mission Control). Zero Electron, zero WebView2, zero Node.js.
              </p>

              <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3 text-[12px]">
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1">
                  <div className="flex items-center gap-1.5 font-medium text-white">
                    <Cpu className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    Parallel Worktree Swarm &amp; Surgical Patching
                  </div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Concurrent Tokio <code className="font-mono">JoinSet</code> subagents in isolated Git worktrees
                    using exact <code className="font-mono">edit_file</code> diffs, context compaction, and compiler
                    self-healing.
                  </p>
                </div>
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1">
                  <div className="flex items-center gap-1.5 font-medium text-white">
                    <Terminal className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    Real ConPTY / PTY &amp; VT100 ANSI Grid
                  </div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Persistent PowerShell/WSL shell via <code className="font-mono">portable-pty</code> +{' '}
                    <code className="font-mono">vt100</code> keeping <code className="font-mono">cd</code>, env, ANSI
                    colors, interactive stdin, and <code className="font-mono">Ctrl+C</code>.
                  </p>
                </div>
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1">
                  <div className="flex items-center gap-1.5 font-medium text-white">
                    <Database className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    50,000-File BM25 + Merkle Indexer
                  </div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Ripgrep&apos;s <code className="font-mono">.gitignore</code>-aware walker with incremental FNV-1a
                    Merkle hashing, Okapi BM25 symbol ranking, and on-demand disk reads.
                  </p>
                </div>
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1">
                  <div className="flex items-center gap-1.5 font-medium text-white">
                    <Plug className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    Native stdio MCP Client (JSON-RPC 2.0)
                  </div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Reads Claude Code-compatible <code className="font-mono">.mcp.json</code> servers, runs{' '}
                    <code className="font-mono">tools/list</code>, and exposes live MCP tools directly to agents.
                  </p>
                </div>
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1">
                  <div className="flex items-center gap-1.5 font-medium text-white">
                    <GitCompareArrows className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    LCS Per-Hunk Patch Review
                  </div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Selective Accept Hunk, Reject Hunk, Accept All, and Revert File over agent patches without bloated
                    editor overhead.
                  </p>
                </div>
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1">
                  <div className="flex items-center gap-1.5 font-medium text-white">
                    <Shield className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    DPAPI Vault, Prompt Cache &amp; Audit Log
                  </div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Encrypted OS Credential Manager, Anthropic prompt caching, JSONL audit log, USD token accounting,
                    and hard-denied <code className="font-mono">.env</code> isolation.
                  </p>
                </div>
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1">
                  <div className="flex items-center gap-1.5 font-medium text-white">
                    <History className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    Checkpoint Time-Machine
                  </div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Automatic pre-mission and pre-merge snapshots persisted atomically with one-click full workspace
                    rollback.
                  </p>
                </div>
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1">
                  <div className="flex items-center gap-1.5 font-medium text-white">
                    <GitBranch className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    Non-Overlapping File Locks &amp; Worktrees
                  </div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Enforces strict file-ownership isolation across parallel branches and merges verified code via{' '}
                    <code className="font-mono">--no-ff</code>.
                  </p>
                </div>
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1">
                  <div className="flex items-center gap-1.5 font-medium text-white">
                    <Monitor className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    Headless CLI + Windows 11 Mica GUI
                  </div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Run <code className="font-mono">castforge swarm &quot;...&quot;</code> in terminal or launch the
                    sub-100MB native GPU Command Center.
                  </p>
                </div>
              </div>
            </div>
          )}

          {tab === 'source' && (
            <div className="grid grid-cols-1 md:grid-cols-12 min-h-[440px]">
              <div className="md:col-span-4 border-r border-[#242A36] bg-[#0B0E14] overflow-y-auto max-h-[520px] p-2 space-y-1">
                {manifest?.files.map((f) => {
                  const active = selectedFile?.path === f.path;
                  return (
                    <button
                      key={f.path}
                      type="button"
                      onClick={() => setSelectedFilePath(f.path)}
                      className={`w-full text-left px-2.5 py-2 rounded transition-colors ${
                        active
                          ? 'bg-[#1C2840] text-white'
                          : 'text-[#B4BCCB] hover:bg-[#141924] hover:text-white'
                      }`}
                    >
                      <div className="flex items-center justify-between gap-2">
                        <span className="font-mono text-[11.5px] truncate">{f.label}</span>
                        <span className="text-[10.5px] font-mono text-[#6B7485] tabular-nums shrink-0">
                          {f.lines}L
                        </span>
                      </div>
                      <div className="text-[10.5px] text-[#60A5FA] mt-0.5">{f.category}</div>
                    </button>
                  );
                })}
              </div>

              <div className="md:col-span-8 flex flex-col bg-[#0E1117] max-h-[520px]">
                {selectedFile ? (
                  <>
                    <div className="px-4 py-2 border-b border-[#1E2430] flex items-center justify-between gap-2 bg-[#0B0E14] shrink-0">
                      <span className="font-mono text-[11.5px] text-[#93C5FD] truncate">
                        {selectedFile.path}
                      </span>
                      <button
                        type="button"
                        onClick={() => copyText(selectedFile.path, selectedFile.content)}
                        className="inline-flex items-center gap-1 text-[11px] text-[#9AA3B2] hover:text-white"
                      >
                        {copiedKey === selectedFile.path ? (
                          <>
                            <Check className="w-3 h-3 text-[#4ADE80]" />
                            Copied
                          </>
                        ) : (
                          <>
                            <Copy className="w-3 h-3" />
                            Copy Source
                          </>
                        )}
                      </button>
                    </div>
                    <div className="flex-1 overflow-auto p-3 font-mono text-[11.5px] leading-relaxed text-[#D8DEE9]">
                      <table className="w-full border-collapse">
                        <tbody>
                          {selectedFile.content.split('\n').map((line, i) => (
                            <tr key={i} className="hover:bg-[#141A26]">
                              <td className="select-none pr-3 text-right text-[#4E5768] tabular-nums w-10 align-top">
                                {i + 1}
                              </td>
                              <td className="whitespace-pre text-[#D8DEE9]">{line || ' '}</td>
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    </div>
                  </>
                ) : (
                  <div className="p-6 text-[12.5px] text-[#6B7485]">Loading Rust crate modules...</div>
                )}
              </div>
            </div>
          )}

          {tab === 'ci' && (
            <div className="p-5 space-y-4 text-[13px]">
              <div className="grid grid-cols-1 md:grid-cols-2 gap-3 text-[12px]">
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1.5">
                  <div className="font-semibold text-white">Option 1 — GitHub Actions Windows 11 Build</div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Trigger <code className="font-mono text-[#93C5FD]">Build Castforge v3 Native Windows 11</code> on{' '}
                    <code className="font-mono">windows-latest</code>. Runs{' '}
                    <code className="font-mono">cargo test --all-targets</code> and packages BOTH{' '}
                    <code className="font-mono">CastforgeNative.exe</code> +{' '}
                    <code className="font-mono">castforge.exe</code> CLI + <code className="font-mono">.msi</code>.
                  </p>
                </div>
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1.5">
                  <div className="font-semibold text-white">Option 2 — Local Windows 11 PowerShell Build</div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Download the Pure Rust v3 ZIP below, extract on Windows 11 with Rustup &amp; MSVC C++ Build Tools,
                    and run:
                  </p>
                  <pre className="p-2 rounded bg-[#11151E] font-mono text-[11.5px] text-[#E6E9EF] overflow-x-auto">
                    cd castforge-native; .\build-windows-native.ps1
                  </pre>
                </div>
              </div>

              <div className="rounded bg-[#0B0E14] border border-[#222938] overflow-hidden">
                <div className="px-3.5 py-2 border-b border-[#1E2430] flex items-center justify-between text-[11.5px]">
                  <span className="font-mono text-[#93C5FD]">
                    .github/workflows/build-windows-native.yml
                  </span>
                  {ciFile && (
                    <button
                      type="button"
                      onClick={() => copyText('ci', ciFile.content)}
                      className="inline-flex items-center gap-1 text-[#9AA3B2] hover:text-white"
                    >
                      {copiedKey === 'ci' ? (
                        <>
                          <Check className="w-3 h-3 text-[#4ADE80]" />
                          Copied
                        </>
                      ) : (
                        <>
                          <Copy className="w-3 h-3" />
                          Copy YAML
                        </>
                      )}
                    </button>
                  )}
                </div>
                <pre className="p-3.5 font-mono text-[11.5px] text-[#D8DEE9] overflow-x-auto max-h-[300px]">
                  {ciFile?.content ?? 'Loading workflow...'}
                </pre>
              </div>
            </div>
          )}
        </div>

        {/* Footer Actions */}
        <div className="px-5 py-3 border-t border-[#242A36] bg-[#0B0E14] flex flex-wrap items-center justify-between gap-3 shrink-0">
          <span className="text-[11.5px] text-[#8C95A6] font-mono">
            Castforge v3.0.0 · x86_64-pc-windows-msvc · Desktop + CLI · Zero Web
          </span>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() =>
                copyText(
                  'ps-cmd',
                  'cd castforge-native; cargo test --all-targets; cargo build --release --bins --target x86_64-pc-windows-msvc'
                )
              }
              className="inline-flex items-center gap-1.5 px-3 py-1.5 text-[12px] font-medium text-[#D8DEE9] bg-[#161B26] hover:bg-[#1E2638] border border-[#2A3242] rounded transition-colors"
            >
              {copiedKey === 'ps-cmd' ? (
                <>
                  <Check className="w-3.5 h-3.5 text-[#4ADE80]" />
                  Copied Cargo Command
                </>
              ) : (
                <>
                  <Copy className="w-3.5 h-3.5" />
                  Copy Cargo Build Command
                </>
              )}
            </button>
            <a
              href="/api/rust-native/download.zip"
              download="Castforge-v3-PureRust-Desktop-CLI.zip"
              data-testid="download-rust-zip-btn"
              className="inline-flex items-center gap-1.5 px-3.5 py-1.5 text-[12px] font-medium text-white bg-[#2563EB] hover:bg-[#1D4ED8] rounded transition-colors"
            >
              <Download className="w-3.5 h-3.5" aria-hidden="true" />
              Download Pure Rust v3 (.zip)
            </a>
          </div>
        </div>
      </div>
    </div>
  );
}
