import { useEffect, useState } from 'react';
import {
  Check,
  Copy,
  Cpu,
  Download,
  FileCode2,
  GitBranch,
  GitCompareArrows,
  History,
  Monitor,
  Search,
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
      .catch(() => {
        // Ignore transient fetch errors
      });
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
      <div className="w-full max-w-[980px] bg-[#11151E] border border-[#2A3242] rounded-lg shadow-2xl overflow-hidden flex flex-col max-h-[88vh]">
        {/* Header */}
        <div className="px-5 py-3.5 border-b border-[#242A36] flex items-center justify-between bg-[#0B0E14] shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            <Monitor className="w-4 h-4 text-[#60A5FA] shrink-0" aria-hidden="true" />
            <h2
              id="rust-studio-title"
              className="font-display text-[15px] font-semibold text-white truncate"
            >
              Castforge Native v2 — 100% Pure Rust Desktop IDE (Zero Web)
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
                { id: 'overview', label: 'Pure Rust v2 Architecture' },
                { id: 'source', label: 'Pure Rust Crate Explorer' },
                { id: 'ci', label: 'Build .exe / .msi (Windows CI)' },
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
            Zero Electron · Zero WebView2 · Zero HTML/JS
          </span>
        </div>

        {/* Body */}
        <div className="flex-1 min-h-0 overflow-y-auto">
          {tab === 'overview' && (
            <div className="p-5 space-y-5 text-[13px]">
              <p className="text-[#C8CFD9] leading-relaxed">
                <strong className="text-white">Castforge Native v2.0.0</strong> is a completely standalone,
                GPU-accelerated pure-Rust desktop IDE (<code className="font-mono text-[#93C5FD]">eframe</code> /{' '}
                <code className="font-mono text-[#93C5FD]">egui</code> + DirectX 12 +{' '}
                <code className="font-mono text-[#93C5FD]">tokio</code>). All web bridge and browser dependencies have
                been removed from the native crate so the compiled binary runs 100% natively on Windows 11 with every
                Antigravity, Cursor, and Claude Code capability built straight into Rust.
              </p>

              {/* 9 Pure Native Rust Capabilities */}
              <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3 text-[12px]">
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1">
                  <div className="flex items-center gap-1.5 font-medium text-white">
                    <Cpu className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    Self-Healing ReAct Agent
                  </div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Multi-turn tool loop (read, grep, write, diagnostics, tests) with live collapsible trace and
                    automatic compiler-error repair.
                  </p>
                </div>
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1">
                  <div className="flex items-center gap-1.5 font-medium text-white">
                    <FileCode2 className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    Ctrl+K Inline AI &amp; Ctrl+P Palette
                  </div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Floating native egui Ctrl+K inline code editor, fuzzy Ctrl+P file jump, and full VS Code shortcuts
                    (Ctrl+B, Ctrl+J, Ctrl+S).
                  </p>
                </div>
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1">
                  <div className="flex items-center gap-1.5 font-medium text-white">
                    <GitCompareArrows className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    Pure Rust LCS Per-Hunk Diffs
                  </div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Selective Accept Hunk, Reject Hunk, Accept All, and Revert File powered by an exact LCS engine in{' '}
                    <code className="font-mono">diff_hunks.rs</code>.
                  </p>
                </div>
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1">
                  <div className="flex items-center gap-1.5 font-medium text-white">
                    <History className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    Checkpoint Timeline &amp; Rollback
                  </div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Automatic pre-mission, pre-Ctrl+K, and pre-merge snapshots persisted atomically to disk with
                    one-click full workspace restore.
                  </p>
                </div>
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1">
                  <div className="flex items-center gap-1.5 font-medium text-white">
                    <Terminal className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    Streaming Terminal &amp; Diagnostics
                  </div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Async PowerShell/WSL streaming with Stop Process kill, Up/Down history, and real{' '}
                    <code className="font-mono">cargo check</code> / <code className="font-mono">tsc</code> /{' '}
                    <code className="font-mono">go vet</code> clickable Problems.
                  </p>
                </div>
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1">
                  <div className="flex items-center gap-1.5 font-medium text-white">
                    <GitBranch className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    Git Worktrees &amp; HTTPS Clone
                  </div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Isolated <code className="font-mono">--no-ff</code> worktree branches with non-overlapping file
                    locks plus SSRF-validated shallow <code className="font-mono">git clone</code>.
                  </p>
                </div>
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1">
                  <div className="flex items-center gap-1.5 font-medium text-white">
                    <Search className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    Ripgrep &amp; Symbol Indexer
                  </div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Instant pure-Rust full-workspace search and symbol indexing across Rust, TypeScript, Go, and Python
                    files.
                  </p>
                </div>
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1">
                  <div className="flex items-center gap-1.5 font-medium text-white">
                    <Shield className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    Windows DPAPI Vault &amp; Policy Gate
                  </div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Encrypted OS Credential Manager for Gemini, Claude, GPT, DeepSeek, Qwen, and offline Ollama; hard
                    blocks <code className="font-mono">.env</code> exposure.
                  </p>
                </div>
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1">
                  <div className="flex items-center gap-1.5 font-medium text-white">
                    <Monitor className="w-3.5 h-3.5 text-[#60A5FA]" aria-hidden="true" />
                    Windows 11 Mica &amp; System Tray
                  </div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Frameless DWM Mica titlebar, native <code className="font-mono">IFileDialog</code> folder picker,
                    and native Windows tray actions.
                  </p>
                </div>
              </div>
            </div>
          )}

          {tab === 'source' && (
            <div className="grid grid-cols-1 md:grid-cols-12 min-h-[440px]">
              {/* Left Rust Module Tree */}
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

              {/* Right Rust Source Viewer */}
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
                  <div className="font-semibold text-white">Option 1 — GitHub Actions Cloud Windows Build</div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Push this repository to GitHub and trigger{' '}
                    <code className="font-mono text-[#93C5FD]">Build Castforge Native Windows 11</code> under the{' '}
                    <strong>Actions</strong> tab. GitHub&apos;s <code className="font-mono">windows-latest</code>{' '}
                    runner executes <code className="font-mono">cargo test</code>, builds{' '}
                    <code className="font-mono">CastforgeNative.exe</code>, and uploads both the portable ZIP and WiX{' '}
                    <code className="font-mono">.msi</code> installer.
                  </p>
                </div>
                <div className="p-3.5 rounded bg-[#0B0E14] border border-[#222938] space-y-1.5">
                  <div className="font-semibold text-white">Option 2 — Local Windows 11 PowerShell Build</div>
                  <p className="text-[#8C95A6] leading-relaxed">
                    Click <strong>Download Pure Rust Project (.zip)</strong> below, extract on Windows 11 with Rustup
                    &amp; Visual Studio C++ Build Tools installed, and run:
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
            Target: x86_64-pc-windows-msvc · Pure Rust v2.0.0 (eframe/egui) · Zero Web Stack
          </span>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() =>
                copyText(
                  'ps-cmd',
                  'cd castforge-native; cargo test; cargo build --release --target x86_64-pc-windows-msvc'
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
              download="CastforgeNative-v2-PureRust.zip"
              data-testid="download-rust-zip-btn"
              className="inline-flex items-center gap-1.5 px-3.5 py-1.5 text-[12px] font-medium text-white bg-[#2563EB] hover:bg-[#1D4ED8] rounded transition-colors"
            >
              <Download className="w-3.5 h-3.5" aria-hidden="true" />
              Download Pure Rust Project (.zip)
            </a>
          </div>
        </div>
      </div>
    </div>
  );
}
