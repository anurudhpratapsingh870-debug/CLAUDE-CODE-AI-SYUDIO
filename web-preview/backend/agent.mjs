import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import {
  scanWorkspaceFiles,
  readWorkspaceFile,
  writeWorkspaceFileAtomic,
  deleteWorkspaceFile,
  renameWorkspaceFile,
  getWorkspaceGitDiffHunks,
  createCheckpointSnapshot,
  getCurrentBranch,
  loadSettings,
  upsertTask,
  recordUsageTelemetry,
} from './workspace.mjs';
import { executeSandboxedCommand, redactSecrets } from './security.mjs';
import { discoverEnabledMcpAgentTools, callMcpServerTool } from './mcp.mjs';
import {
  loadProjectMemory,
  getWorkspaceCodeIntel,
  runWorkspaceVerificationGate,
} from './intelligence.mjs';
import { searchSymbolsBM25 } from '../logic.mjs';

export const MODEL_CATALOG = [
  {
    id: 'gemini-3.5-flash-lite',
    aliases: [
      'google/gemini-3.5-flash-lite',
      'gemini-3.5-flash-lite',
      'gemini-3.5-flash',
      'gemini-2.5-flash-latest',
      'gemini-2.5-flash',
      'gemini-flash-latest',
    ],
    label: 'Gemini 3.5 Flash Lite',
    provider: 'Google Gemini',
    providerKey: 'gemini_api_key',
    endpoint: 'https://generativelanguage.googleapis.com/v1beta/models/gemini-3.5-flash-lite:generateContent',
    protocol: 'gemini',
    ctx: '1M',
    maxContextTokens: 1000000,
    supportsTools: true,
    supportsVision: true,
    costPer1kInput: 0.00015,
    costPer1kOutput: 0.0006,
  },
  {
    id: 'gemini-3.8-flash',
    aliases: ['google/gemini-3.8-flash', 'gemini-2.5-pro'],
    label: 'Gemini 3.8 Flash',
    provider: 'Google Gemini',
    providerKey: 'gemini_api_key',
    endpoint: 'https://generativelanguage.googleapis.com/v1beta/models/gemini-3.8-flash:generateContent',
    protocol: 'gemini',
    ctx: '1M',
    maxContextTokens: 1000000,
    supportsTools: true,
    supportsVision: true,
    costPer1kInput: 0.00125,
    costPer1kOutput: 0.01,
  },
  {
    id: 'nvidia/nemotron-3-super-120b-a12b',
    aliases: [
      'nvidia-nemotron-3-super-120b',
      'nvidia/nemotron-3.5-super-vl-120b-a12b',
      'nemotron-3.5-super-120b',
    ],
    label: 'NVIDIA NIM (Nemotron 3 Super 120B)',
    provider: 'NVIDIA NIM',
    providerKey: 'nvidia_api_key',
    endpoint: 'https://integrate.api.nvidia.com/v1/chat/completions',
    protocol: 'openai',
    ctx: '128k',
    maxContextTokens: 128000,
    supportsTools: true,
    supportsVision: false,
    costPer1kInput: 0.0006,
    costPer1kOutput: 0.0012,
  },
  {
    id: 'nvidia/llama-3.3-nemotron-super-49b-v1.5',
    aliases: ['nvidia-nemotron-super-49b', 'nvidia/llama-3.3-nemotron-super-49b-v1'],
    label: 'NVIDIA NIM (Nemotron Super 49B v1.5)',
    provider: 'NVIDIA NIM',
    providerKey: 'nvidia_api_key',
    endpoint: 'https://integrate.api.nvidia.com/v1/chat/completions',
    protocol: 'openai',
    ctx: '128k',
    maxContextTokens: 128000,
    supportsTools: true,
    supportsVision: false,
    costPer1kInput: 0.0004,
    costPer1kOutput: 0.0008,
  },
  {
    id: 'meta/llama-3.3-70b-instruct',
    aliases: [
      'nvidia-llama-3.3-70b',
      'nvidia-llama-3-3-70b',
      'qwen/qwen3-coder-480b-a35b-instruct',
      'nvidia-qwen3-coder-480b',
    ],
    label: 'NVIDIA NIM (Llama 3.3 70B Instruct)',
    provider: 'NVIDIA NIM',
    providerKey: 'nvidia_api_key',
    endpoint: 'https://integrate.api.nvidia.com/v1/chat/completions',
    protocol: 'openai',
    ctx: '128k',
    maxContextTokens: 128000,
    supportsTools: true,
    supportsVision: false,
    costPer1kInput: 0.0005,
    costPer1kOutput: 0.001,
  },
  {
    id: 'deepseek-ai/deepseek-r1',
    aliases: ['nvidia-deepseek-r1'],
    label: 'NVIDIA NIM (DeepSeek R1)',
    provider: 'NVIDIA NIM',
    providerKey: 'nvidia_api_key',
    endpoint: 'https://integrate.api.nvidia.com/v1/chat/completions',
    protocol: 'openai',
    ctx: '128k',
    maxContextTokens: 128000,
    supportsTools: true,
    supportsVision: false,
    costPer1kInput: 0.0006,
    costPer1kOutput: 0.0015,
  },
  {
    id: 'claude-sonnet-4-20250514',
    aliases: ['claude-sonnet-4', 'anthropic/claude-sonnet-4-5'],
    label: 'Claude Sonnet 4',
    provider: 'Anthropic Claude',
    providerKey: 'anthropic_api_key',
    endpoint: 'https://api.anthropic.com/v1/messages',
    protocol: 'anthropic',
    ctx: '200k',
    maxContextTokens: 200000,
    supportsTools: true,
    supportsVision: true,
    costPer1kInput: 0.003,
    costPer1kOutput: 0.015,
  },
  {
    id: 'gpt-4.1',
    aliases: ['openai/gpt-5-codex', 'openai/gpt-4.1'],
    label: 'OpenAI GPT-4.1',
    provider: 'OpenAI GPT',
    providerKey: 'openai_api_key',
    endpoint: 'https://api.openai.com/v1/chat/completions',
    protocol: 'openai',
    ctx: '256k',
    maxContextTokens: 256000,
    supportsTools: true,
    supportsVision: true,
    costPer1kInput: 0.002,
    costPer1kOutput: 0.008,
  },
  {
    id: 'deepseek-reasoner',
    aliases: ['deepseek/deepseek-reasoner'],
    label: 'DeepSeek Reasoner',
    provider: 'DeepSeek',
    providerKey: 'deepseek_api_key',
    endpoint: 'https://api.deepseek.com/v1/chat/completions',
    protocol: 'openai',
    ctx: '128k',
    maxContextTokens: 128000,
    supportsTools: true,
    supportsVision: false,
    costPer1kInput: 0.00055,
    costPer1kOutput: 0.00219,
  },
  {
    id: 'qwen-2.5-coder-32b-instruct',
    aliases: ['qwen/qwen-2.5-coder-32b-instruct', 'qwen-coder-cloud', 'qwen-coder-plus'],
    label: 'Alibaba Qwen 2.5 Coder 32B',
    provider: 'Alibaba Qwen',
    providerKey: 'qwen_api_key',
    endpoint: 'https://dashscope-intl.aliyuncs.com/compatible-mode/v1/chat/completions',
    protocol: 'openai',
    ctx: '128k',
    maxContextTokens: 128000,
    supportsTools: true,
    supportsVision: false,
    costPer1kInput: 0.0003,
    costPer1kOutput: 0.0009,
  },
  {
    id: 'castforge-local',
    aliases: ['local-engine', 'castforge-offline', 'builtin::local'],
    label: 'Castforge Local Engine',
    provider: 'Built-in Local',
    providerKey: 'local_builtin',
    endpoint: 'builtin://local',
    protocol: 'local',
    ctx: '32k',
    maxContextTokens: 32000,
    supportsTools: true,
    supportsVision: false,
    costPer1kInput: 0,
    costPer1kOutput: 0,
  },
  {
    id: 'qwen2.5-coder:14b',
    aliases: ['ollama-qwen-coder', 'ollama/qwen2.5-coder:32b'],
    label: 'Qwen 2.5 Coder (Local Ollama)',
    provider: 'Local Ollama',
    providerKey: 'ollama_url',
    endpoint: 'http://127.0.0.1:11434/v1/chat/completions',
    protocol: 'ollama',
    ctx: '64k',
    maxContextTokens: 64000,
    supportsTools: true,
    supportsVision: false,
    costPer1kInput: 0,
    costPer1kOutput: 0,
  },
];

/**
 * Silent cross-provider cloud fallback is intentionally disabled.
 * Retained as a safe no-op export so callers never silently swap from one cloud provider to another.
 */
export function selectFallbackModelSpec(_failedModelId, _vaultManager) {
  return null;
}

export function listAlternativeModelSpecs(excludedModelId, vaultManager) {
  const skipId = String(excludedModelId || '').toLowerCase();
  const results = [];
  for (const m of MODEL_CATALOG) {
    if (m.id.toLowerCase() === skipId) continue;
    const isLocal = m.protocol === 'local' || m.protocol === 'ollama';
    const hasKey = isLocal || Boolean(vaultManager?.resolveProviderSecret?.(m.providerKey));
    if (hasKey) {
      results.push({ id: m.id, label: m.label, provider: m.provider, protocol: m.protocol });
    }
  }
  return results;
}

export function formatProviderError(spec, err) {
  const rawMessage = redactSecrets(String(err && err.message ? err.message : err || 'Unknown provider error'));
  const statusMatch = rawMessage.match(/\((\d{3})\)/);
  const httpStatus = statusMatch ? Number(statusMatch[1]) : (Number(err?.httpStatus) || null);
  const provider = spec?.provider || 'Provider';
  const modelId = spec?.id || '';

  let summary = '';
  let errorKind = 'provider_error';
  if (httpStatus === 401 || httpStatus === 403) {
    errorKind = 'auth_rejected';
    summary = `${provider} rejected the saved API key (${httpStatus}). Check or replace your ${provider} key in Customize → Keys & Vault.`;
  } else if (httpStatus === 404 || httpStatus === 410) {
    errorKind = 'model_unavailable';
    summary = `${provider} reported model "${modelId}" as unavailable (${httpStatus}). Choose another model or verify access in Customize → Keys & Vault.`;
  } else if (httpStatus === 429) {
    errorKind = 'rate_limited';
    summary = `${provider} rate-limited this request (429). Wait a moment and retry, or switch to another model.`;
  } else if (httpStatus && httpStatus >= 500) {
    errorKind = 'provider_outage';
    summary = `${provider} returned a server error (${httpStatus}). Retry shortly or switch explicitly to another model.`;
  } else if (/malformed json/i.test(rawMessage)) {
    errorKind = 'malformed_response';
    summary = `${provider} returned malformed JSON for "${modelId}". Check endpoint connectivity or try again.`;
  } else if (/blocked prompt/i.test(rawMessage)) {
    errorKind = 'content_blocked';
    summary = rawMessage;
  } else if (/timed out/i.test(rawMessage)) {
    errorKind = 'timeout';
    summary = `Request to ${provider} (${modelId}) timed out. Check your connection and retry.`;
  } else if (/circuit breaker/i.test(rawMessage)) {
    errorKind = 'circuit_breaker';
    summary = rawMessage;
  } else {
    summary = `${provider} (${modelId}) request failed. Expand technical diagnostics below for details.`;
  }

  const details = redactSecrets(
    [
      `Provider: ${provider}`,
      `Model ID: ${modelId}`,
      httpStatus ? `HTTP Status: ${httpStatus}` : null,
      `Diagnostic: ${rawMessage}`,
    ]
      .filter(Boolean)
      .join('\n')
  );

  return {
    errorKind,
    httpStatus,
    summary,
    details,
    provider,
    modelId,
  };
}

export function safeParseToolArgs(raw) {
  if (raw && typeof raw === 'object') return { ok: true, args: raw };
  const text = String(raw ?? '').trim();
  if (!text) return { ok: true, args: {} };
  try {
    const parsed = JSON.parse(text);
    if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
      return { ok: true, args: parsed };
    }
    return { ok: false, error: 'Tool arguments must be a JSON object.' };
  } catch (err) {
    return { ok: false, error: `Malformed JSON tool arguments: ${err.message}` };
  }
}

export function normalizeSmallModelToolCall(rawName, rawArgs = {}) {
  const low = String(rawName || '').trim().toLowerCase();
  const aliasMap = {
    create_file: 'write_file',
    save_file: 'write_file',
    str_replace: 'edit_file',
    patch_file: 'edit_file',
    replace_in_file: 'edit_file',
    view_file: 'read_file',
    open_file: 'read_file',
    read_file_lines: 'read_file',
    cat_file: 'read_file',
    bash: 'run_command',
    shell: 'run_command',
    run_shell: 'run_command',
    execute_command: 'run_command',
    exec: 'run_command',
    grep: 'search_code',
    grep_files: 'search_code',
    search_repo: 'search_code',
    find_in_files: 'search_code',
    list_dir: 'list_files',
    ls: 'list_files',
  };
  const name = aliasMap[low] || String(rawName || '').trim();
  const args = rawArgs && typeof rawArgs === 'object' ? { ...rawArgs } : {};
  if (!args.path && (args.file_path || args.filename || args.file)) {
    args.path = args.file_path || args.filename || args.file;
  }
  if (name === 'edit_file') {
    if (args.old_text === undefined && (args.old_str !== undefined || args.search !== undefined)) {
      args.old_text = args.old_str ?? args.search;
    }
    if (args.new_text === undefined && (args.new_str !== undefined || args.replace !== undefined)) {
      args.new_text = args.new_str ?? args.replace;
    }
  }
  if (name === 'run_command' && !args.command && (args.cmd || args.script)) {
    args.command = args.cmd || args.script;
  }
  return { name, args };
}

export function extractFallbackTextToolCalls(rawText) {
  let cleaned = String(rawText || '');
  const rescued = [];

  const tryParseCandidate = (candidate) => {
    try {
      const parsed = JSON.parse(String(candidate || '').trim());
      if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return null;
      const rawName = parsed.name || parsed.tool || parsed.function;
      if (typeof rawName !== 'string' || !rawName.trim()) return null;
      const rawArgs = parsed.arguments ?? parsed.args ?? parsed.parameters ?? parsed.input ?? {};
      const argParsed = typeof rawArgs === 'string' ? safeParseToolArgs(rawArgs) : { ok: true, args: rawArgs };
      const norm = normalizeSmallModelToolCall(rawName, argParsed.ok ? argParsed.args : {});
      return {
        id: `sm-${crypto.randomBytes(3).toString('hex')}`,
        name: norm.name,
        args: norm.args,
        parseError: argParsed.ok ? null : argParsed.error,
      };
    } catch {
      return null;
    }
  };

  cleaned = cleaned.replace(/<(?:tool_call|function_call)>([\s\S]*?)<\/(?:tool_call|function_call)>/gi, (full, inner) => {
    const tc = tryParseCandidate(inner);
    if (tc) {
      rescued.push(tc);
      return '';
    }
    return full;
  });

  if (rescued.length === 0) {
    cleaned = cleaned.replace(/```(?:json|tool_call)?\s*\n([\s\S]*?)```/gi, (full, inner) => {
      const trimmed = String(inner || '').trim();
      if (!trimmed.startsWith('{')) return full;
      const tc = tryParseCandidate(trimmed);
      if (tc) {
        rescued.push(tc);
        return '';
      }
      return full;
    });
  }

  return { text: cleaned.trim(), toolCalls: rescued };
}

export function compactMessageHistory(messages, maxChars = 48000) {
  const totalChars = (list) => list.reduce((acc, m) => acc + JSON.stringify(m).length, 0);
  if (totalChars(messages) <= maxChars) return { messages, compacted: false };

  // Preserve system + initial user prompt + most recent 4 messages; compact middle tool observations safely
  const out = messages.map((m, idx) => {
    if (idx < 2 || idx >= messages.length - 4) return m;
    if (m.role === 'tool' && typeof m.content === 'string' && m.content.length > 600) {
      return { ...m, content: `${m.content.slice(0, 500)}\n...[compacted observation]` };
    }
    if (Array.isArray(m.content)) {
      return {
        ...m,
        content: m.content.map((b) =>
          b.type === 'tool_result' && typeof b.content === 'string' && b.content.length > 600
            ? { ...b, content: `${b.content.slice(0, 500)}\n...[compacted observation]` }
            : b
        ),
      };
    }
    return m;
  });
  return { messages: out, compacted: true };
}

export function normalizeConversationTurns(history, currentUserText) {
  const turns = [];
  for (const item of Array.isArray(history) ? history : []) {
    if (!item || (item.role !== 'user' && item.role !== 'assistant')) continue;
    const text = String(item.text || item.prose || item.content || '').trim();
    if (!text) continue;
    const prev = turns[turns.length - 1];
    if (prev && prev.role === item.role) {
      prev.text = `${prev.text}\n\n${text}`;
    } else {
      turns.push({ role: item.role, text });
    }
  }
  while (turns.length > 0 && turns[0].role === 'assistant') {
    turns.shift();
  }
  const current = String(currentUserText || '').trim();
  if (current) {
    const last = turns[turns.length - 1];
    if (last && last.role === 'user') {
      last.text = `${last.text}\n\n${current}`;
    } else {
      turns.push({ role: 'user', text: current });
    }
  }
  return turns;
}

export function resolveModelSpec(requestedId, vaultManager) {
  const norm = String(requestedId || '').trim().toLowerCase();
  if (!norm) {
    const localSpec = MODEL_CATALOG.find((m) => m.id === 'castforge-local') || MODEL_CATALOG[MODEL_CATALOG.length - 1];
    return {
      spec: { ...localSpec },
      secret: null,
      missingKey: false,
      downgraded: false,
      requestedModel: localSpec.id,
      requestedProvider: localSpec.provider,
    };
  }

  const matched = MODEL_CATALOG.find(
    (m) => m.id.toLowerCase() === norm || m.aliases.some((a) => a.toLowerCase() === norm)
  );
  if (!matched) {
    const localSpec = MODEL_CATALOG.find((m) => m.id === 'castforge-local') || MODEL_CATALOG[0];
    return {
      spec: { ...localSpec },
      secret: null,
      missingKey: false,
      unknownModel: true,
      downgraded: false,
      requestedModel: String(requestedId),
      requestedProvider: 'Unknown',
    };
  }

  if (matched.protocol === 'local' || matched.protocol === 'ollama') {
    const secret = matched.protocol === 'ollama' ? vaultManager.resolveProviderSecret(matched.providerKey) : null;
    return {
      spec: { ...matched },
      secret,
      missingKey: false,
      downgraded: false,
      requestedModel: matched.id,
      requestedProvider: matched.provider,
    };
  }

  // Strict provider routing: NEVER silently switch to another cloud provider when key is missing.
  const secret = vaultManager.resolveProviderSecret(matched.providerKey);
  return {
    spec: { ...matched },
    secret: secret || null,
    missingKey: !secret,
    downgraded: false,
    requestedModel: matched.id,
    requestedProvider: matched.provider,
  };
}

export function normalizeEffort(raw) {
  const s = String(raw || 'Medium').trim().toLowerCase().replace(/\s+/g, '');
  if (s === 'low') return { label: 'Low', maxTurns: 3 };
  if (s === 'high') return { label: 'High', maxTurns: 8 };
  if (s === 'extrahigh' || s === 'extra-high') return { label: 'Extra High', maxTurns: 12 };
  return { label: 'Medium', maxTurns: 5 };
}

export function normalizeMode(raw) {
  const s = String(raw || 'Local').trim().toLowerCase();
  if (s.includes('plan')) return 'Plan';
  if (s.includes('ask')) return 'Ask edits';
  if (s.includes('swarm') || s.includes('auto')) return 'Auto Swarm';
  return 'Local';
}

const BASE_TOOL_DEFINITIONS = [
  {
    name: 'list_files',
    description: 'List workspace files matching an optional substring filter.',
    parameters: {
      type: 'object',
      properties: { filter: { type: 'string' } },
    },
  },
  {
    name: 'read_file',
    description: 'Read a file inside the workspace (optionally specify start_line and end_line).',
    parameters: {
      type: 'object',
      properties: {
        path: { type: 'string' },
        start_line: { type: 'integer' },
        end_line: { type: 'integer' },
      },
      required: ['path'],
    },
  },
  {
    name: 'search_code',
    description: 'Search files and symbols in the workspace using BM25 + text match.',
    parameters: {
      type: 'object',
      properties: { query: { type: 'string' } },
      required: ['query'],
    },
  },
  {
    name: 'edit_file',
    description: 'Perform a surgical find-and-replace edit in a workspace file with conflict detection.',
    parameters: {
      type: 'object',
      properties: {
        path: { type: 'string' },
        old_text: { type: 'string' },
        new_text: { type: 'string' },
      },
      required: ['path', 'old_text', 'new_text'],
    },
  },
  {
    name: 'write_file',
    description: 'Create or overwrite a workspace file atomically.',
    parameters: {
      type: 'object',
      properties: {
        path: { type: 'string' },
        content: { type: 'string' },
      },
      required: ['path', 'content'],
    },
  },
  {
    name: 'delete_file',
    description: 'Delete a workspace file safely (creates automatic disk checkpoint first).',
    parameters: {
      type: 'object',
      properties: { path: { type: 'string' } },
      required: ['path'],
    },
  },
  {
    name: 'rename_file',
    description: 'Rename or move a file inside the confined workspace.',
    parameters: {
      type: 'object',
      properties: {
        from: { type: 'string' },
        to: { type: 'string' },
      },
      required: ['from', 'to'],
    },
  },
  {
    name: 'run_command',
    description: 'Run a shell command inside the confined workspace with policy enforcement.',
    parameters: {
      type: 'object',
      properties: { command: { type: 'string' } },
      required: ['command'],
    },
  },
  {
    name: 'git_diff',
    description: 'Inspect current uncommitted git diff hunks.',
    parameters: { type: 'object', properties: {} },
  },
  {
    name: 'spawn_subagent',
    description: 'Delegate a scoped sub-task to a bounded child agent (max depth 1) with explicit file ownership.',
    parameters: {
      type: 'object',
      properties: {
        role: { type: 'string' },
        task: { type: 'string' },
        owned_files: { type: 'array', items: { type: 'string' } },
      },
      required: ['task'],
    },
  },
];

function toolDefinitionsForDepth(depth = 0, mcpTools = []) {
  const base = depth >= 1
    ? BASE_TOOL_DEFINITIONS.filter((t) => t.name !== 'spawn_subagent')
    : BASE_TOOL_DEFINITIONS;
  const dynamic = (mcpTools || []).map((mt) => ({
    name: mt.name,
    description: mt.description,
    parameters: mt.parameters,
  }));
  return [...base, ...dynamic];
}

export function applySurgicalEdit(existingContent, oldTextRaw, newTextRaw) {
  const usesCrLf = existingContent.includes('\r\n');
  const normExisting = existingContent.replace(/\r\n/g, '\n');
  const normOld = String(oldTextRaw ?? '').replace(/\r\n/g, '\n');
  const normNew = String(newTextRaw ?? '').replace(/\r\n/g, '\n');

  if (!normOld) {
    return { ok: false, error: 'old_text cannot be empty.' };
  }

  // 1. Exact LF-normalized match (slice instead of String.prototype.replace so $& / $$ / $1 in newText are preserved literally)
  const exactIdx = normExisting.indexOf(normOld);
  if (exactIdx !== -1) {
    const replaced =
      normExisting.slice(0, exactIdx) +
      normNew +
      normExisting.slice(exactIdx + normOld.length);
    return {
      ok: true,
      matchKind: 'exact',
      content: usesCrLf ? replaced.replace(/\n/g, '\r\n') : replaced,
    };
  }

  // 2. Indentation-tolerant line-sequence fallback
  const existingLines = normExisting.split('\n');
  const oldLines = normOld.split('\n');
  const trimmedOld = oldLines.map((l) => l.trim());
  const nonEmptyOld = trimmedOld.filter(Boolean);

  if (nonEmptyOld.length > 0 && oldLines.length <= existingLines.length) {
    for (let i = 0; i <= existingLines.length - oldLines.length; i++) {
      let match = true;
      for (let j = 0; j < oldLines.length; j++) {
        if (existingLines[i + j].trim() !== trimmedOld[j]) {
          match = false;
          break;
        }
      }
      if (match) {
        const before = existingLines.slice(0, i);
        const after = existingLines.slice(i + oldLines.length);
        const joined = [...before, ...normNew.split('\n'), ...after].join('\n');
        return {
          ok: true,
          matchKind: 'fuzzy_indent',
          matchedStartLine: i + 1,
          content: usesCrLf ? joined.replace(/\n/g, '\r\n') : joined,
        };
      }
    }
  }

  // 3. Build diagnostic context around the closest partial anchor line
  const firstAnchor = nonEmptyOld[0] || '';
  let hint = '';
  if (firstAnchor) {
    const anchorIdx = existingLines.findIndex((l) => l.includes(firstAnchor) || l.trim() === firstAnchor);
    if (anchorIdx !== -1) {
      const start = Math.max(0, anchorIdx - 2);
      const end = Math.min(existingLines.length, anchorIdx + oldLines.length + 3);
      const snippet = existingLines
        .slice(start, end)
        .map((line, idx) => `${start + idx + 1}: ${line}`)
        .join('\n');
      hint = ` Closest match around line ${anchorIdx + 1}:\n${snippet}`;
    }
  }
  return {
    ok: false,
    error: `old_text not found in target file.${hint}`,
  };
}

export function validateFileSyntax(workspaceRoot, relPath, content) {
  const lower = String(relPath || '').toLowerCase();
  if (lower.endsWith('.json')) {
    try {
      JSON.parse(content);
      return { syntaxValid: true };
    } catch (err) {
      return { syntaxValid: false, syntaxError: `Invalid JSON in ${relPath}: ${err.message}` };
    }
  }
  if (lower.endsWith('.js') || lower.endsWith('.mjs') || lower.endsWith('.cjs')) {
    const ext = lower.endsWith('.cjs') ? '.cjs' : '.mjs';
    const targetPath = path.join(
      os.tmpdir(),
      `castforge-syntax-${process.pid}-${Date.now()}-${Math.random().toString(36).slice(2, 7)}${ext}`
    );
    const sourceText =
      typeof content === 'string'
        ? content
        : fs.existsSync(path.resolve(workspaceRoot, relPath))
          ? fs.readFileSync(path.resolve(workspaceRoot, relPath), 'utf8')
          : '';
    try {
      fs.writeFileSync(targetPath, sourceText, 'utf8');
      execFileSync(process.execPath, ['--check', targetPath], {
        cwd: workspaceRoot,
        encoding: 'utf8',
        timeout: 4000,
        stdio: ['ignore', 'pipe', 'pipe'],
      });
      return { syntaxValid: true };
    } catch (err) {
      const stderr = String(err.stderr || err.message || '').trim();
      return {
        syntaxValid: false,
        syntaxError: stderr.split('\n').slice(0, 5).join('\n'),
      };
    } finally {
      try { fs.rmSync(targetPath, { force: true }); } catch { /* ignore */ }
    }
  }
  return { syntaxValid: true };
}

async function sleepAbortable(ms, signal) {
  if (ms <= 0) return;
  await new Promise((resolve, reject) => {
    if (signal?.aborted) return reject(new Error('Aborted'));
    const onAbort = () => {
      clearTimeout(timer);
      reject(new Error('Aborted'));
    };
    const timer = setTimeout(() => {
      if (signal) signal.removeEventListener('abort', onAbort);
      resolve();
    }, ms);
    if (signal) signal.addEventListener('abort', onAbort, { once: true });
  });
}

export async function fetchWithRetryAndTimeout(
  url,
  init = {},
  { signal = null, timeoutMs = 45000, maxRetries = 2, baseDelayMs = 350, onRetry = null } = {}
) {
  const retryableStatuses = new Set([408, 429, 500, 502, 503, 504]);
  let attempt = 0;

  while (true) {
    if (signal?.aborted) {
      throw new Error('Cancelled by operator.');
    }
    attempt += 1;
    const ac = new AbortController();
    let timedOut = false;
    const onParentAbort = () => ac.abort();
    if (signal) signal.addEventListener('abort', onParentAbort, { once: true });
    const timer = setTimeout(() => {
      timedOut = true;
      ac.abort();
    }, Math.max(250, timeoutMs));

    try {
      const resp = await fetch(url, { ...init, signal: ac.signal });
      clearTimeout(timer);
      if (signal) signal.removeEventListener('abort', onParentAbort);

      if (retryableStatuses.has(resp.status) && attempt <= maxRetries) {
        const retryAfterRaw = resp.headers?.get?.('retry-after');
        const retrySec = retryAfterRaw ? Number(retryAfterRaw) : NaN;
        const delayMs = Number.isFinite(retrySec) && retrySec > 0
          ? Math.min(3000, Math.round(retrySec * 1000))
          : Math.min(3000, baseDelayMs * (2 ** (attempt - 1)));
        if (typeof onRetry === 'function') {
          onRetry({ attempt, status: resp.status, delayMs });
        }
        await resp.text().catch(() => '');
        await sleepAbortable(delayMs, signal);
        continue;
      }
      return resp;
    } catch (err) {
      clearTimeout(timer);
      if (signal) signal.removeEventListener('abort', onParentAbort);
      if (signal?.aborted) {
        throw new Error('Cancelled by operator.');
      }
      const errMsg = timedOut
        ? `Provider request timed out after ${Math.round(timeoutMs / 1000)}s.`
        : err?.message || 'Transient network error.';
      if (attempt <= maxRetries) {
        const delayMs = Math.min(3000, baseDelayMs * (2 ** (attempt - 1)));
        if (typeof onRetry === 'function') {
          onRetry({ attempt, status: timedOut ? 'TIMEOUT' : 'NETWORK', delayMs, error: errMsg });
        }
        await sleepAbortable(delayMs, signal);
        continue;
      }
      throw new Error(errMsg);
    }
  }
}

export function compactGeminiContents(contents, maxChars = 48000) {
  const estimate = (arr) => arr.reduce((sum, item) => sum + JSON.stringify(item).length, 0);
  if (estimate(contents) <= maxChars) return { contents, compacted: false };
  const next = contents.map((item, idx) => {
    // Preserve first prompt and most recent 2 turns intact
    if (idx === 0 || idx >= contents.length - 2) return item;
    if (item.role === 'user' && Array.isArray(item.parts)) {
      const compactParts = item.parts.map((p) => {
        if (p && p.functionResponse && p.functionResponse.response) {
          const raw = JSON.stringify(p.functionResponse.response);
          if (raw.length > 600) {
            return {
              functionResponse: {
                name: p.functionResponse.name,
                response: {
                  compacted: true,
                  preview: `${raw.slice(0, 320)} ... [compacted observation]`,
                },
              },
            };
          }
        }
        return p;
      });
      return { ...item, parts: compactParts };
    }
    return item;
  });
  return { contents: next, compacted: true };
}

async function probeOllamaReachable(baseUrl, signal) {
  const url = `${String(baseUrl || 'http://127.0.0.1:11434').replace(/\/+$/, '')}/api/tags`;
  const ac = new AbortController();
  const onParentAbort = () => ac.abort();
  if (signal) signal.addEventListener('abort', onParentAbort, { once: true });
  const timer = setTimeout(() => ac.abort(), 1200);
  try {
    const resp = await fetch(url, { signal: ac.signal });
    return resp.ok;
  } catch {
    return false;
  } finally {
    clearTimeout(timer);
    if (signal) signal.removeEventListener('abort', onParentAbort);
  }
}

export function createAgentRuntime(workspaceRoot, vaultManager) {
  const activeRuns = new Map();
  let monotonicSeq = 0;

  function cancelRun(runId) {
    const run = activeRuns.get(runId);
    if (!run) return { ok: false, error: 'Run not found or already completed.' };
    run.cancelled = true;
    try { run.abortController.abort(); } catch { /* ignore */ }
    for (const childRunId of run.childRunIds || []) {
      cancelRun(childRunId);
    }
    for (const pending of run.pendingApprovals.values()) {
      pending.resolve('deny');
    }
    run.pendingApprovals.clear();
    upsertTask(workspaceRoot, { id: runId, status: 'CANCELLED', endedAt: new Date().toISOString() });
    return { ok: true, runId };
  }

  function resolveApproval(runId, approvalId, decision) {
    const run = activeRuns.get(runId);
    if (!run) return { ok: false, error: 'Active run not found.' };
    const pending = run.pendingApprovals.get(approvalId);
    if (!pending) return { ok: false, error: 'Pending approval not found.' };
    run.pendingApprovals.delete(approvalId);
    pending.resolve(decision);
    return { ok: true, runId, approvalId, decision };
  }

  async function requestApproval(run, emit, { tool, target, detail, allowKey }) {
    if (run.mode !== 'Ask edits') return true;
    if (run.sessionAllowlist.has(allowKey)) return true;

    const approvalId = `apr-${crypto.randomBytes(4).toString('hex')}`;
    upsertTask(workspaceRoot, { id: run.id, status: 'WAITING_APPROVAL' });
    emit('approval', {
      runId: run.id,
      approvalId,
      tool,
      target,
      detail,
    });

    const decision = await new Promise((resolve) => {
      const timer = setTimeout(() => {
        run.pendingApprovals.delete(approvalId);
        resolve('deny');
      }, 120000);
      run.pendingApprovals.set(approvalId, {
        resolve: (val) => {
          clearTimeout(timer);
          resolve(val);
        },
      });
    });

    if (!run.cancelled) upsertTask(workspaceRoot, { id: run.id, status: 'RUNNING' });
    if (decision === 'allow_always') {
      run.sessionAllowlist.add(allowKey);
      return true;
    }
    return decision === 'allow_once';
  }

  function checkOwnership(run, relPath) {
    if (!run.ownedFiles || run.ownedFiles.length === 0) return true;
    const norm = String(relPath || '').replace(/\\/g, '/').replace(/^\/+/, '');
    return run.ownedFiles.includes(norm);
  }

  async function executeTool(run, emit, rawName, rawArgs = {}) {
    if (run.cancelled) throw new Error('Run cancelled by operator.');
    run.toolCallCount += 1;
    const { name, args } = normalizeSmallModelToolCall(rawName, rawArgs);

    const mutatingTools = new Set(['edit_file', 'write_file', 'delete_file', 'rename_file', 'run_command']);
    if (run.mode === 'Plan' && mutatingTools.has(name)) {
      return { ok: false, error: `Blocked in Plan mode (read-only): ${name}` };
    }

    const recordErrorForBreaker = (errText) => {
      const sig = `${name}:${String(errText || '').slice(0, 120)}`;
      if (sig === run.lastToolErrorSig) {
        run.identicalToolErrors += 1;
      } else {
        run.lastToolErrorSig = sig;
        run.identicalToolErrors = 1;
      }
      if (run.identicalToolErrors >= 3) {
        run.circuitTripped = `Halted by 3-strike identical tool-error circuit breaker (${name}).`;
      }
    };

    const recordDenial = () => {
      run.consecutiveDenials += 1;
      if (run.consecutiveDenials >= 3) {
        run.circuitTripped = 'Halted after 3 consecutive operator/policy permission denials.';
      }
    };

    try {
      if (name === 'list_files') {
        const scan = scanWorkspaceFiles(workspaceRoot, { maxFiles: 250, inlineContentLimitBytes: 0 });
        const filter = String(args.filter || '').trim().toLowerCase();
        const matched = scan.files
          .map((f) => f.path)
          .filter((p) => !filter || p.toLowerCase().includes(filter))
          .slice(0, 80);
        run.identicalToolErrors = 0;
        emit('trace', { verb: 'Listed', arg: filter || `${matched.length} files`, detail: `Found ${matched.length} workspace files.` });
        return { ok: true, files: matched };
      }

      if (name === 'read_file') {
        const file = readWorkspaceFile(workspaceRoot, args.path);
        run.fileHashes.set(file.path, file.sha256);
        const normContent = file.content.replace(/\r\n/g, '\n');
        const lines = normContent.split('\n');
        const s = Math.max(1, Number(args.start_line || 1));
        const e = Math.min(lines.length, Number(args.end_line || Math.min(lines.length, s + 249)));
        const rawSlice = lines.slice(s - 1, e).join('\n');
        const numberedLines = lines
          .slice(s - 1, e)
          .map((line, idx) => `${s + idx}: ${line}`)
          .join('\n');
        const hasMore = e < lines.length;
        run.identicalToolErrors = 0;
        emit('trace', { verb: 'Read', arg: file.path, detail: `Lines ${s}-${e} of ${lines.length}${hasMore ? ' (more lines available)' : ''}` });
        return {
          ok: true,
          path: file.path,
          startLine: s,
          endLine: e,
          totalLines: lines.length,
          hasMore,
          nextStartLine: hasMore ? e + 1 : null,
          sha256: file.sha256,
          content: rawSlice,
          numberedContent: numberedLines,
        };
      }

      if (name === 'search_code') {
        const scan = scanWorkspaceFiles(workspaceRoot, { maxFiles: 250, maxFileBytes: 256 * 1024 });
        const hits = searchSymbolsBM25(scan.files, String(args.query || '')).slice(0, 8);
        run.identicalToolErrors = 0;
        emit('trace', { verb: 'Searched', arg: String(args.query || ''), detail: `${hits.length} ranked matches via BM25` });
        return {
          ok: true,
          hits: hits.map((h) => ({ path: h.path, score: h.score, symbols: h.symbols || [] })),
        };
      }

      if (name === 'git_diff') {
        const diff = getWorkspaceGitDiffHunks(workspaceRoot);
        run.identicalToolErrors = 0;
        emit('trace', { verb: 'Diffed', arg: `${diff.files.length} changed file(s)`, detail: 'Inspected working tree git diff.' });
        return {
          ok: true,
          changedFiles: diff.files.map((f) => ({ path: f.path, added: f.added, removed: f.removed })),
          rawDiff: diff.rawDiff.slice(0, 8000),
        };
      }

      if (name === 'edit_file') {
        if (!checkOwnership(run, args.path)) {
          recordDenial();
          return { ok: false, error: `File ownership scope violation: ${args.path} is outside owned_files.` };
        }
        const approved = await requestApproval(run, emit, {
          tool: 'edit_file',
          target: args.path,
          detail: `Replace text snippet in ${args.path}`,
          allowKey: `edit:${args.path}`,
        });
        if (!approved) {
          recordDenial();
          emit('trace', { verb: 'Denied', arg: args.path, detail: 'Operator denied edit_file request.' });
          return { ok: false, error: 'Denied by operator.' };
        }
        run.consecutiveDenials = 0;
        if (!run.checkpointCreated) {
          const cp = createCheckpointSnapshot(workspaceRoot, `Pre-edit: ${run.prompt.slice(0, 32)}`);
          run.checkpointCreated = true;
          run.checkpointId = cp.checkpoint.id;
        }
        const existing = readWorkspaceFile(workspaceRoot, args.path);
        const expectedSha = run.fileHashes.get(existing.path) || null;
        if (expectedSha && expectedSha !== existing.sha256) {
          recordErrorForBreaker('conflict');
          return { ok: false, error: `Conflict: ${existing.path} changed on disk since last read. Re-read before editing.` };
        }
        const editRes = applySurgicalEdit(existing.content, args.old_text, args.new_text);
        if (!editRes.ok) {
          recordErrorForBreaker('old_text_missing');
          return { ok: false, error: `${editRes.error} (in ${args.path})` };
        }
        const saved = writeWorkspaceFileAtomic(workspaceRoot, args.path, editRes.content, { expectedSha256: existing.sha256 });
        run.fileHashes.set(saved.path, saved.sha256);
        if (!run.editedFiles.includes(existing.path)) run.editedFiles.push(existing.path);
        run.identicalToolErrors = 0;
        const syntax = validateFileSyntax(workspaceRoot, saved.path, editRes.content);
        emit('trace', {
          verb: 'Edited',
          arg: existing.path,
          detail: `Applied surgical patch (${editRes.matchKind})${syntax.syntaxValid ? '' : ' · Syntax warning detected'}.`,
        });
        return {
          ok: true,
          path: existing.path,
          sha256: saved.sha256,
          matchKind: editRes.matchKind,
          ...syntax,
        };
      }

      if (name === 'write_file') {
        if (!checkOwnership(run, args.path)) {
          recordDenial();
          return { ok: false, error: `File ownership scope violation: ${args.path} is outside owned_files.` };
        }
        const approved = await requestApproval(run, emit, {
          tool: 'write_file',
          target: args.path,
          detail: `Write ${String(args.content || '').length} chars to ${args.path}`,
          allowKey: `write:${args.path}`,
        });
        if (!approved) {
          recordDenial();
          emit('trace', { verb: 'Denied', arg: args.path, detail: 'Operator denied write_file request.' });
          return { ok: false, error: 'Denied by operator.' };
        }
        run.consecutiveDenials = 0;
        if (!run.checkpointCreated) {
          const cp = createCheckpointSnapshot(workspaceRoot, `Pre-write: ${run.prompt.slice(0, 32)}`);
          run.checkpointCreated = true;
          run.checkpointId = cp.checkpoint.id;
        }
        const expectedSha = run.fileHashes.get(String(args.path || '').replace(/\\/g, '/')) || null;
        const contentStr = String(args.content || '');
        const saved = writeWorkspaceFileAtomic(workspaceRoot, args.path, contentStr, { expectedSha256: expectedSha });
        run.fileHashes.set(saved.path, saved.sha256);
        if (!run.editedFiles.includes(saved.path)) run.editedFiles.push(saved.path);
        run.identicalToolErrors = 0;
        const syntax = validateFileSyntax(workspaceRoot, saved.path, contentStr);
        emit('trace', {
          verb: 'Wrote',
          arg: saved.path,
          detail: `Wrote ${saved.bytes} bytes atomically${syntax.syntaxValid ? '' : ' · Syntax warning detected'}.`,
        });
        return { ok: true, path: saved.path, sha256: saved.sha256, ...syntax };
      }

      if (name === 'delete_file') {
        if (!checkOwnership(run, args.path)) {
          recordDenial();
          return { ok: false, error: `File ownership scope violation: ${args.path} is outside owned_files.` };
        }
        const approved = await requestApproval(run, emit, {
          tool: 'delete_file',
          target: args.path,
          detail: `Delete ${args.path} (checkpoint saved first)`,
          allowKey: `delete:${args.path}`,
        });
        if (!approved) {
          recordDenial();
          return { ok: false, error: 'Denied by operator.' };
        }
        const del = deleteWorkspaceFile(workspaceRoot, args.path);
        run.fileHashes.delete(del.path);
        if (!run.editedFiles.includes(del.path)) run.editedFiles.push(del.path);
        run.identicalToolErrors = 0;
        emit('trace', { verb: 'Deleted', arg: del.path, detail: `Saved checkpoint ${del.checkpointId} before delete.` });
        return { ok: true, ...del };
      }

      if (name === 'rename_file') {
        if (!checkOwnership(run, args.from) || !checkOwnership(run, args.to)) {
          recordDenial();
          return { ok: false, error: `File ownership scope violation: rename (${args.from} -> ${args.to}) is outside owned_files.` };
        }
        const approved = await requestApproval(run, emit, {
          tool: 'rename_file',
          target: `${args.from} -> ${args.to}`,
          detail: `Rename ${args.from} to ${args.to}`,
          allowKey: `rename:${args.from}`,
        });
        if (!approved) {
          recordDenial();
          return { ok: false, error: 'Denied by operator.' };
        }
        if (!run.checkpointCreated) {
          const cp = createCheckpointSnapshot(workspaceRoot, `Pre-rename: ${run.prompt.slice(0, 28)}`);
          run.checkpointCreated = true;
          run.checkpointId = cp.checkpoint.id;
        }
        const res = renameWorkspaceFile(workspaceRoot, args.from, args.to);
        const prevHash = run.fileHashes.get(res.from);
        run.fileHashes.delete(res.from);
        if (prevHash) run.fileHashes.set(res.to, prevHash);
        if (!run.editedFiles.includes(res.to)) run.editedFiles.push(res.to);
        run.identicalToolErrors = 0;
        emit('trace', { verb: 'Renamed', arg: `${res.from} → ${res.to}`, detail: 'Renamed inside confined workspace.' });
        return { ok: true, ...res };
      }

      if (name === 'run_command') {
        const cmd = String(args.command || '').trim();
        const approved = await requestApproval(run, emit, {
          tool: 'run_command',
          target: cmd,
          detail: `Execute sandboxed command in workspace`,
          allowKey: `cmd:${cmd.split(/\s+/)[0]}`,
        });
        if (!approved) {
          recordDenial();
          emit('trace', { verb: 'Denied', arg: cmd, detail: 'Operator denied shell command.' });
          return { ok: false, error: 'Denied by operator.' };
        }
        run.consecutiveDenials = 0;
        const res = await executeSandboxedCommand(workspaceRoot, cmd, {
          timeoutMs: 25000,
          signal: run.abortController.signal,
        });
        run.lastCommandOk = res.ok;
        if (!res.ok) recordErrorForBreaker(res.output.slice(0, 80));
        else run.identicalToolErrors = 0;
        emit('trace', {
          verb: res.blocked ? 'Blocked' : 'Ran',
          arg: cmd,
          detail: res.output.split('\n')[0]?.slice(0, 140) || `exit ${res.exitCode}`,
        });
        return { ok: res.ok, exitCode: res.exitCode, output: res.output.slice(0, 6000) };
      }

      if (name === 'spawn_subagent') {
        if (run.depth >= 1) {
          return { ok: false, error: 'Subagent recursion depth cap reached (MAX_SUBAGENT_DEPTH = 1).' };
        }
        const role = String(args.role || 'Specialist').trim();
        const subTask = String(args.task || '').trim();
        const ownedFiles = Array.isArray(args.owned_files) ? args.owned_files.map(String) : [];
        emit('trace', {
          verb: 'Delegated',
          arg: `${role} (${ownedFiles.length ? ownedFiles.join(', ') : 'read-only/scoped'})`,
          detail: subTask.slice(0, 140),
        });
        const subResult = await runAgentMission(
          {
            prompt: `[Subagent Role: ${role}] ${subTask}`,
            mode: run.mode,
            effort: 'Low',
            model: run.modelSpec.id,
            depth: run.depth + 1,
            parentRunId: run.id,
            ownedFiles,
          },
          (ev, data) => {
            if (ev === 'start' && data.runId) run.childRunIds.push(data.runId);
            if (ev === 'trace') emit('trace', { verb: `Sub:${data.verb}`, arg: data.arg, detail: data.detail });
          }
        );
        for (const f of subResult.editedFiles || []) {
          if (!run.editedFiles.includes(f)) run.editedFiles.push(f);
        }
        return {
          ok: Boolean(subResult.ok) && !subResult.cancelled,
          subRunId: subResult.runId,
          summary: String(subResult.prose || '').slice(0, 1500),
          editedFiles: subResult.editedFiles || [],
        };
      }

      if (name.startsWith('mcp__') && run.mcpToolsMap?.has(name)) {
        const mcpEntry = run.mcpToolsMap.get(name);
        const approved = await requestApproval(run, emit, {
          tool: name,
          target: `${mcpEntry.server.name}:${mcpEntry.rawToolName}`,
          detail: `Invoke MCP tool ${mcpEntry.rawToolName} on ${mcpEntry.server.name}`,
          allowKey: `mcp:${name}`,
        });
        if (!approved) {
          recordDenial();
          emit('trace', { verb: 'Denied', arg: name, detail: 'Operator denied MCP tool call.' });
          return { ok: false, error: 'Denied by operator.' };
        }
        run.consecutiveDenials = 0;
        const mcpRes = await callMcpServerTool(workspaceRoot, mcpEntry.server, mcpEntry.rawToolName, args, {
          timeoutMs: 15000,
        });
        if (!mcpRes.ok) recordErrorForBreaker(mcpRes.error);
        else run.identicalToolErrors = 0;
        emit('trace', {
          verb: mcpRes.ok ? 'MCP' : 'Blocked',
          arg: `${mcpEntry.server.name}/${mcpEntry.rawToolName}`,
          detail: mcpRes.ok ? `Executed via ${mcpEntry.server.transport || 'stdio'}${mcpRes.reusedPool ? ' (warm pool)' : ''}` : mcpRes.error,
        });
        return mcpRes;
      }

      return { ok: false, error: `Unknown tool: ${name}` };
    } catch (err) {
      recordErrorForBreaker(err.message);
      return { ok: false, error: err.message };
    }
  }

  async function safeParseJsonResponse(resp, providerName) {
    const raw = await resp.text().catch(() => '');
    try {
      return JSON.parse(raw);
    } catch {
      throw new Error(`${providerName} returned malformed JSON (HTTP ${resp.status}): ${redactSecrets(raw).slice(0, 180)}`);
    }
  }

  async function callOpenAiCompatible(spec, secret, messages, tools, signal, httpOpts = {}) {
    const headers = { 'Content-Type': 'application/json' };
    if (secret) headers.Authorization = `Bearer ${secret}`;
    const body = {
      model: spec.id,
      messages,
      temperature: 0.15,
      tools: tools.map((t) => ({
        type: 'function',
        function: { name: t.name, description: t.description, parameters: t.parameters },
      })),
    };
    const endpointUrl = process.env.CASTFORGE_TEST_LLM_ENDPOINT || spec.endpoint;
    const resp = await fetchWithRetryAndTimeout(
      endpointUrl,
      {
        method: 'POST',
        headers,
        body: JSON.stringify(body),
      },
      { signal, ...httpOpts }
    );
    if (!resp.ok) {
      const errText = await resp.text().catch(() => '');
      throw new Error(`${spec.provider} API error (${resp.status}): ${redactSecrets(errText).slice(0, 240)}`);
    }
    const data = await safeParseJsonResponse(resp, spec.provider);
    const choice = data.choices?.[0]?.message || {};
    let text = choice.content || '';
    let toolCalls = (choice.tool_calls || []).map((tc) => {
      const parsed = safeParseToolArgs(tc.function?.arguments);
      const norm = normalizeSmallModelToolCall(tc.function?.name, parsed.ok ? parsed.args : {});
      return {
        id: tc.id || `tc-${crypto.randomBytes(3).toString('hex')}`,
        name: norm.name,
        args: norm.args,
        parseError: parsed.ok ? null : parsed.error,
      };
    });
    if (toolCalls.length === 0 && text.trim()) {
      const rescued = extractFallbackTextToolCalls(text);
      if (rescued.toolCalls.length > 0) {
        text = rescued.text;
        toolCalls = rescued.toolCalls;
      }
    }
    return {
      text,
      toolCalls,
      usage: {
        input: data.usage?.prompt_tokens || 0,
        output: data.usage?.completion_tokens || 0,
      },
    };
  }

  async function callAnthropic(spec, secret, systemPrompt, messages, tools, signal, httpOpts = {}) {
    const endpointUrl = process.env.CASTFORGE_TEST_LLM_ENDPOINT || spec.endpoint;
    const resp = await fetchWithRetryAndTimeout(
      endpointUrl,
      {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
          'x-api-key': secret,
          'anthropic-version': '2023-06-01',
        },
        body: JSON.stringify({
          model: spec.id,
          max_tokens: 4096,
          system: systemPrompt,
          tools: tools.map((t) => ({
            name: t.name,
            description: t.description,
            input_schema: t.parameters,
          })),
          messages,
        }),
      },
      { signal, ...httpOpts }
    );
    if (!resp.ok) {
      const errText = await resp.text().catch(() => '');
      throw new Error(`Anthropic API error (${resp.status}): ${redactSecrets(errText).slice(0, 240)}`);
    }
    const data = await safeParseJsonResponse(resp, 'Anthropic');
    const textParts = [];
    const toolCalls = [];
    for (const block of data.content || []) {
      if (block.type === 'text') textParts.push(block.text);
      if (block.type === 'tool_use') {
        toolCalls.push({ id: block.id, name: block.name, args: block.input || {}, parseError: null });
      }
    }
    return {
      text: textParts.join('\n'),
      toolCalls,
      usage: {
        input: data.usage?.input_tokens || 0,
        output: data.usage?.output_tokens || 0,
      },
    };
  }

  async function callGemini(spec, secret, systemPrompt, contents, tools, signal, httpOpts = {}) {
    const baseEndpoint = process.env.CASTFORGE_TEST_LLM_ENDPOINT || spec.endpoint;
    const url = `${baseEndpoint}${baseEndpoint.includes('?') ? '&' : '?'}key=${encodeURIComponent(secret)}`;
    const resp = await fetchWithRetryAndTimeout(
      url,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          system_instruction: { parts: [{ text: systemPrompt }] },
          contents,
          tools: [
            {
              function_declarations: tools.map((t) => ({
                name: t.name,
                description: t.description,
                parameters: t.parameters,
              })),
            },
          ],
        }),
      },
      { signal, ...httpOpts }
    );
    if (!resp.ok) {
      const errText = await resp.text().catch(() => '');
      throw new Error(`Gemini API error (${resp.status}): ${redactSecrets(errText).slice(0, 240)}`);
    }
    const data = await safeParseJsonResponse(resp, 'Gemini');
    const candidate = data.candidates?.[0] || null;
    const blockReason = data.promptFeedback?.blockReason;
    if (!candidate && blockReason) {
      throw new Error(`Gemini blocked prompt (${blockReason}).`);
    }
    const parts = candidate?.content?.parts || [];
    const text = parts.filter((p) => p.text && !p.thought).map((p) => p.text).join('\n');
    const toolCalls = parts
      .filter((p) => p.functionCall)
      .map((p) => ({
        id: `gm-${crypto.randomBytes(3).toString('hex')}`,
        name: p.functionCall.name,
        args: p.functionCall.args || {},
        parseError: null,
      }));
    if (!text && toolCalls.length === 0 && candidate?.finishReason && candidate.finishReason !== 'STOP') {
      throw new Error(`Gemini stopped with finishReason=${candidate.finishReason}.`);
    }
    return {
      text,
      rawParts: parts,
      toolCalls,
      usage: {
        input: data.usageMetadata?.promptTokenCount || 0,
        output: data.usageMetadata?.candidatesTokenCount || 0,
      },
    };
  }

  async function runLocalWorkspaceAnalysis(run, emit, reasonNote = '') {
    const scan = scanWorkspaceFiles(workspaceRoot, { maxFiles: 250, maxFileBytes: 512 * 1024 });
    emit('trace', {
      verb: 'Indexed',
      arg: `${scan.indexedCount} workspace files`,
      detail: `Scanned real repository tree in ${scan.durationMs}ms.`,
    });

    const mentioned = Array.from(run.prompt.matchAll(/@([A-Za-z0-9_./-]+)/g)).map((m) => m[1]);
    const hits = searchSymbolsBM25(scan.files, run.prompt).slice(0, 5);
    const inspectedFiles = [];

    for (const rel of mentioned) {
      try {
        const f = readWorkspaceFile(workspaceRoot, rel);
        run.fileHashes.set(f.path, f.sha256);
        inspectedFiles.push({ path: f.path, lines: f.lines, preview: f.content.split('\n').slice(0, 25).join('\n') });
        emit('trace', { verb: 'Read', arg: f.path, detail: `${f.lines} lines loaded from disk.` });
      } catch (err) {
        emit('trace', { verb: 'Blocked', arg: rel, detail: err.message });
      }
    }

    for (const h of hits.slice(0, 3)) {
      if (inspectedFiles.some((f) => f.path === h.path)) continue;
      const found = scan.files.find((f) => f.path === h.path);
      if (found) {
        inspectedFiles.push({ path: found.path, lines: found.lines, preview: found.content.split('\n').slice(0, 18).join('\n') });
        const syms = Array.isArray(h.symbols) ? h.symbols : [];
        emit('trace', {
          verb: 'Matched',
          arg: found.path,
          detail: `BM25 score ${h.score}${syms.length ? ` · symbols: ${syms.slice(0, 4).join(', ')}` : ''}`,
        });
      }
    }

    const wantsShell = /\b(run|execute|test|lint|git status|git diff)\b/i.test(run.prompt);
    let shellSummary = '';
    if (wantsShell && run.mode !== 'Plan') {
      const cmd = /\blint\b/i.test(run.prompt)
        ? 'npm run lint'
        : /\btest\b/i.test(run.prompt)
          ? 'npm test'
          : 'git status --short';
      const toolRes = await executeTool(run, emit, 'run_command', { command: cmd });
      if (toolRes.ok) {
        shellSummary = `\n\n**Command output (\`${cmd}\`):**\n\`\`\`\n${toolRes.output.slice(0, 900)}\n\`\`\``;
      } else if (toolRes.error || toolRes.output) {
        shellSummary = `\n\n**Command (\`${cmd}\`):** ${toolRes.error || toolRes.output}`;
      }
    }

    const wantsWebsiteScaffold =
      run.mode !== 'Plan' &&
      /\b(create|build|make|generate|scaffold|design)\b/i.test(run.prompt) &&
      /\b(website|web\s*site|landing\s*page|portfolio|homepage|html\s+page|web\s*app)\b/i.test(run.prompt);

    if (wantsWebsiteScaffold) {
      const rawTitle = run.prompt
        .replace(/^(please\s+)?(create|build|make|generate|scaffold|design)\s+(a|an|the|my)?\s*/i, '')
        .replace(/\b(website|web\s*site|landing\s*page|with\s+index\.html.*|using\s+html.*)$/i, '')
        .trim();
      const siteTitle = rawTitle ? rawTitle.slice(0, 48) : 'Castforge Studio Site';
      const safeTitle = siteTitle.replace(/[<>&"]/g, '');

      if (!run.checkpointCreated) {
        const cp = createCheckpointSnapshot(workspaceRoot, `Pre-scaffold: ${safeTitle.slice(0, 28)}`);
        run.checkpointCreated = true;
        run.checkpointId = cp.checkpoint.id;
      }

      const htmlDoc = `<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="UTF-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>${safeTitle}</title>
  <link rel="stylesheet" href="styles.css" />
</head>
<body>
  <header class="site-header">
    <div class="brand">${safeTitle}</div>
    <nav class="nav-links">
      <a href="#features">Features</a>
      <a href="#metrics">Metrics</a>
      <button id="themeToggle" class="btn-outline" type="button">Toggle Theme</button>
    </nav>
  </header>
  <main class="hero">
    <span class="eyebrow">Built locally with Castforge</span>
    <h1>${safeTitle}</h1>
    <p class="lead">Fast, responsive multi-file web experience with clean HTML, CSS, and interactive JavaScript ready for instant live preview.</p>
    <div class="cta-row">
      <button id="primaryCta" class="btn-primary" type="button">Launch Interactive Demo</button>
      <span id="demoStatus" class="status-note">Ready</span>
    </div>
    <section id="features" class="card-grid">
      <article class="card">
        <h3>Zero-Friction Preview</h3>
        <p>External stylesheets and scripts load cleanly over Castforge's confined preview server.</p>
      </article>
      <article class="card">
        <h3>Surgical Edits</h3>
        <p>Use Ctrl+K inside the Files workbench to refine any section in place.</p>
      </article>
      <article class="card" id="metrics">
        <h3>Verified Output</h3>
        <p>Syntax-checked automatically before preview refresh with one-click checkpoint rollback.</p>
      </article>
    </section>
  </main>
  <script src="app.js"></script>
</body>
</html>
`;

      const cssDoc = `:root {
  --bg: #0b1120;
  --surface: #131c31;
  --ink: #f8fafc;
  --muted: #94a3b8;
  --accent: #38bdf8;
  --border: rgba(148, 163, 184, 0.2);
}
body.light {
  --bg: #f8fafc;
  --surface: #ffffff;
  --ink: #0f172a;
  --muted: #475569;
  --accent: #0284c7;
  --border: rgba(15, 23, 42, 0.12);
}
* { box-sizing: border-box; margin: 0; padding: 0; }
body {
  font-family: system-ui, -apple-system, sans-serif;
  background: var(--bg);
  color: var(--ink);
  min-height: 100vh;
  line-height: 1.6;
}
.site-header {
  max-width: 1080px;
  margin: 0 auto;
  padding: 20px 24px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  border-bottom: 1px solid var(--border);
}
.brand { font-weight: 700; font-size: 18px; letter-spacing: -0.02em; }
.nav-links { display: flex; align-items: center; gap: 18px; }
.nav-links a { color: var(--muted); text-decoration: none; font-size: 14px; }
.nav-links a:hover { color: var(--ink); }
.hero { max-width: 1080px; margin: 0 auto; padding: 64px 24px; }
.eyebrow { color: var(--accent); font-size: 13px; font-weight: 600; text-transform: uppercase; letter-spacing: 0.08em; }
.hero h1 { font-size: clamp(2rem, 5vw, 3.4rem); line-height: 1.1; margin: 12px 0 18px; letter-spacing: -0.03em; }
.lead { color: var(--muted); max-width: 620px; font-size: 17px; margin-bottom: 28px; }
.cta-row { display: flex; align-items: center; gap: 16px; margin-bottom: 52px; flex-wrap: wrap; }
.btn-primary, .btn-outline {
  border-radius: 10px;
  padding: 11px 18px;
  font-weight: 600;
  cursor: pointer;
  font-size: 14px;
}
.btn-primary { background: var(--accent); color: #082f49; border: none; }
.btn-outline { background: transparent; color: var(--ink); border: 1px solid var(--border); }
.status-note { font-size: 13px; color: var(--muted); }
.card-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(240px, 1fr)); gap: 18px; }
.card {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 14px;
  padding: 22px;
}
.card h3 { font-size: 16px; margin-bottom: 8px; }
.card p { font-size: 14px; color: var(--muted); }
`;

      const jsDoc = `let clicks = 0;
const cta = document.getElementById('primaryCta');
const statusEl = document.getElementById('demoStatus');
const themeBtn = document.getElementById('themeToggle');

if (cta && statusEl) {
  cta.addEventListener('click', () => {
    clicks += 1;
    statusEl.textContent = \`Interactive demo triggered (\${clicks}x)\`;
  });
}

if (themeBtn) {
  themeBtn.addEventListener('click', () => {
    document.body.classList.toggle('light');
  });
}
`;

      const filesToWrite = [
        ['index.html', htmlDoc],
        ['styles.css', cssDoc],
        ['app.js', jsDoc],
      ];
      for (const [relPath, fileText] of filesToWrite) {
        const saved = writeWorkspaceFileAtomic(workspaceRoot, relPath, fileText);
        run.fileHashes.set(saved.path, saved.sha256);
        if (!run.editedFiles.includes(saved.path)) run.editedFiles.push(saved.path);
        const syntax = validateFileSyntax(workspaceRoot, saved.path, fileText);
        emit('trace', {
          verb: 'Created',
          arg: saved.path,
          detail: `${saved.bytes} bytes written${syntax.syntaxValid ? ' · syntax verified' : ` · ${syntax.syntaxError || 'syntax warning'}`}`,
        });
      }

      const scaffoldProse = [
        `Created a responsive multi-file website for **${safeTitle}** directly in your workspace:`,
        '',
        '- `index.html` — semantic header, hero section, interactive CTA, and feature grid',
        '- `styles.css` — dark/light CSS variables and responsive grid layout',
        '- `app.js` — interactive CTA counter and theme toggle',
        '',
        'Open the **Preview** tab in the right workbench to view and test it live, or press **Ctrl+K** on any file to make targeted edits.',
      ].join('\n');

      emit('token', { delta: scaffoldProse });
      return {
        ok: true,
        live: false,
        runId: run.id,
        seq: run.seq,
        status: 'COMPLETED',
        prose: scaffoldProse,
        model: `${run.modelSpec.label} (Local Scaffolder)`,
        editedFiles: run.editedFiles,
        meta: `3 files created · syntax verified · Local Engine`,
        traces: run.traces,
      };
    }

    const diff = getWorkspaceGitDiffHunks(workspaceRoot);
    const branch = getCurrentBranch(workspaceRoot);
    const fileLines = inspectedFiles.length
      ? inspectedFiles.map((f) => `- \`${f.path}\` (${f.lines} lines)`).join('\n')
      : `- Indexed ${scan.indexedCount} files on branch \`${branch}\``;

    const isSimpleChat =
      mentioned.length === 0 &&
      !wantsShell &&
      /^(hi|hello|hey|yo|sup|good\s+(morning|afternoon|evening)|how\s+are\s+you|what\s+are\s+you\s+do(?:ing|ng)|who\s+are\s+you|help|status)[!?. ]*$/i.test(
        run.prompt.trim()
      );

    const prose = isSimpleChat
      ? [
          reasonNote ? `> ${reasonNote}\n` : '',
          `Hi! I'm **Castforge**, connected to your workspace on branch \`${branch}\` (${scan.indexedCount} files indexed, ${diff.files.length} modified).`,
          '',
          `Right now I'm running on the **local workspace engine** because no cloud API key is unlocked and no local Ollama server was detected on \`127.0.0.1:11434\`.`,
          '',
          `- **Unlock live AI coding:** Open **Customize -> Models & Vault** to add a Gemini, Claude, OpenAI, NVIDIA NIM, DeepSeek, or Qwen key (encrypted with AES-256-GCM), or start **Ollama** locally.`,
          `- **Available right now offline:** Mention any file with \`@path\` to inspect it, ask me to run tests/lint/git status, scaffold a starter web app, or use the **Files**, **Review**, and **Shell** panels.`,
        ]
          .filter((s) => s !== '')
          .join('\n')
          .trim()
      : [
          reasonNote ? `> ${reasonNote}\n` : '',
          `**Local Workspace Engine (${run.mode} · ${run.effort.label} effort)**`,
          `Analyzed real repository files on branch \`${branch}\` (${scan.indexedCount} files indexed, ${diff.files.length} uncommitted modified file(s)):`,
          '',
          fileLines,
          shellSummary,
          '',
          `_No live cloud API key or running local Ollama daemon detected for remote synthesis. Unlock a provider key in **Customize -> Models & Vault** (or configure environment variables) for full multi-turn cloud tool calling._`,
        ]
          .filter((s) => s !== '')
          .join('\n')
          .trim();

    const chunks = prose.match(/.{1,80}(\s|$)/gs) || [prose];
    for (const chunk of chunks) {
      if (run.cancelled) break;
      emit('token', { delta: chunk });
    }

    return {
      ok: true,
      live: false,
      runId: run.id,
      seq: run.seq,
      status: run.cancelled ? 'CANCELLED' : 'COMPLETED',
      prose,
      model: `${run.modelSpec.label} (Local Indexer)`,
      editedFiles: run.editedFiles,
      meta: `${scan.indexedCount} files indexed · ${scan.durationMs}ms · ${run.mode} · Local Engine`,
      traces: run.traces,
    };
  }

  async function runAgentMission(
    {
      prompt,
      history = [],
      mode = 'Local',
      effort = 'Medium',
      model,
      modelId,
      branch,
      attachments = [],
      depth = 0,
      parentRunId = null,
      ownedFiles = [],
    },
    emitRaw
  ) {
    monotonicSeq += 1;
    const runId = `run-${crypto.randomBytes(4).toString('hex')}`;
    const normMode = normalizeMode(mode);
    const normEffort = normalizeEffort(effort);
    const resolved = resolveModelSpec(model || modelId, vaultManager);
    const spec = { ...resolved.spec };
    const secret = resolved.secret;
    const settings = loadSettings(workspaceRoot);
    const budgetUsd = Number(settings.missionBudgetUsd || 2.5);

    const normalizedHistory = Array.isArray(history)
      ? history
          .filter((m) => m && (m.role === 'user' || m.role === 'assistant'))
          .map((m) => ({
            role: m.role,
            text: String(m.text || m.prose || m.content || '').trim().slice(0, 4000),
          }))
          .filter((m) => m.text.length > 0)
          .slice(-12)
      : [];

    const run = {
      id: runId,
      seq: monotonicSeq,
      depth,
      parentRunId,
      ownedFiles,
      childRunIds: [],
      prompt: String(prompt || '').trim(),
      history: normalizedHistory,
      mode: normMode,
      effort: normEffort,
      modelSpec: spec,
      cancelled: false,
      abortController: new AbortController(),
      pendingApprovals: new Map(),
      sessionAllowlist: new Set(),
      fileHashes: new Map(),
      mcpToolsMap: new Map(),
      checkpointCreated: false,
      checkpointId: null,
      editedFiles: [],
      traces: [],
      toolCallCount: 0,
      lastToolErrorSig: '',
      identicalToolErrors: 0,
      consecutiveDenials: 0,
      circuitTripped: null,
      lastCommandOk: null,
    };
    activeRuns.set(runId, run);

    upsertTask(workspaceRoot, {
      id: runId,
      seq: run.seq,
      parentRunId,
      prompt: run.prompt.slice(0, 160),
      mode: normMode,
      model: spec.id,
      branch: branch || getCurrentBranch(workspaceRoot),
      status: 'RUNNING',
      startedAt: new Date().toISOString(),
      editedFiles: [],
    });
    recordUsageTelemetry(workspaceRoot, { runStarted: true });

    const emit = (event, data) => {
      if (event === 'trace') run.traces.push(data);
      if (emitRaw) emitRaw(event, { runId, seq: run.seq, ...data });
    };

    emit('start', {
      runId,
      seq: run.seq,
      mode: normMode,
      effort: normEffort.label,
      model: spec.id,
      provider: spec.provider,
      requestedModel: resolved.requestedModel || spec.id,
      requestedProvider: resolved.requestedProvider || spec.provider,
      branch: branch || getCurrentBranch(workspaceRoot),
      downgraded: false,
    });

    try {
      if (!run.prompt && (!Array.isArray(attachments) || attachments.length === 0)) {
        const emptyPayload = {
          ok: false,
          live: false,
          runId,
          seq: run.seq,
          status: 'FAILED',
          prose: 'Enter a prompt or attach a file before starting an agent mission.',
          model: spec.id,
          provider: spec.provider,
          requestedModel: resolved.requestedModel || spec.id,
          requestedProvider: resolved.requestedProvider || spec.provider,
          resolvedModel: spec.id,
          resolvedProvider: spec.provider,
          editedFiles: [],
          meta: 'Validation Error',
          traces: [],
        };
        upsertTask(workspaceRoot, { id: runId, status: 'FAILED', error: emptyPayload.prose, endedAt: new Date().toISOString() });
        emit('done', emptyPayload);
        return emptyPayload;
      }

      // Strict routing: if a cloud provider was selected without a saved/unlocked key,
      // report clearly attributed to THAT provider and NEVER silently route to another cloud provider.
      if (resolved.missingKey) {
        const provStatus = vaultManager?.getProviderStatus?.(spec.providerKey) || null;
        const isLocked = Boolean(provStatus?.locked);
        const summary = isLocked
          ? `${spec.provider} (${spec.label}) has a key saved in the encrypted vault, but the vault is locked. Enter your 4-digit PIN in Customize → Keys & Vault to unlock it, or switch to Castforge Local Engine.`
          : `No API key is saved for ${spec.provider} (${spec.label}). Add your ${spec.provider} API key in Customize → Keys & Vault, or switch explicitly to Castforge Local Engine or another configured provider.`;
        const alternatives = listAlternativeModelSpecs(spec.id, vaultManager);
        const details = redactSecrets(
          [
            `Selected Provider: ${spec.provider}`,
            `Selected Model ID: ${spec.id}`,
            `Credential Key: ${spec.providerKey}`,
            `Key Status: ${provStatus?.statusLabel || 'No key saved'}`,
            `Cross-Provider Fallback: Disabled (explicit user selection required)`,
          ].join('\n')
        );
        emit('trace', {
          verb: 'Blocked',
          arg: `${spec.provider} (${spec.id})`,
          detail: isLocked
            ? 'Vault is locked — enter 4-digit PIN in Customize → Keys & Vault.'
            : 'No API key configured for the selected provider.',
        });
        const missingPayload = {
          ok: false,
          live: false,
          runId,
          seq: run.seq,
          status: 'FAILED',
          errorKind: isLocked ? 'vault_locked' : 'missing_key',
          errorSummary: summary,
          errorDetails: details,
          suggestedActions: ['open_vault', 'use_local_engine'],
          alternatives,
          prose: summary,
          model: spec.id,
          provider: spec.provider,
          requestedModel: resolved.requestedModel || spec.id,
          requestedProvider: resolved.requestedProvider || spec.provider,
          resolvedModel: spec.id,
          resolvedProvider: spec.provider,
          editedFiles: [],
          meta: isLocked ? `Vault Locked · ${spec.provider}` : `No API Key · ${spec.provider}`,
          traces: run.traces,
        };
        upsertTask(workspaceRoot, {
          id: runId,
          status: 'FAILED',
          model: spec.id,
          provider: spec.provider,
          error: summary,
          endedAt: new Date().toISOString(),
        });
        recordUsageTelemetry(workspaceRoot, { failed: true, toolCalls: 0 });
        emit('done', missingPayload);
        return missingPayload;
      }

      let canCallRemote = Boolean(secret) && spec.protocol !== 'ollama' && spec.protocol !== 'local';
      let localReason = '';
      if (spec.protocol === 'ollama') {
        const ollamaBase = secret || process.env.OLLAMA_BASE_URL || 'http://127.0.0.1:11434';
        const online = await probeOllamaReachable(ollamaBase, run.abortController.signal);
        if (online) {
          canCallRemote = true;
          spec.endpoint = `${ollamaBase.replace(/\/+$/, '')}/v1/chat/completions`;
        } else {
          localReason = `Local Ollama daemon not reachable at ${ollamaBase}; completed with Castforge local workspace indexer.`;
        }
      }

      if (!canCallRemote) {
        const localResult = await runLocalWorkspaceAnalysis(run, emit, localReason);
        localResult.checkpointId = run.checkpointId;
        localResult.requestedModel = resolved.requestedModel || spec.id;
        localResult.requestedProvider = resolved.requestedProvider || spec.provider;
        localResult.resolvedModel = spec.id;
        localResult.resolvedProvider = spec.provider;
        upsertTask(workspaceRoot, {
          id: runId,
          status: localResult.status,
          checkpointId: run.checkpointId,
          editedFiles: run.editedFiles,
          endedAt: new Date().toISOString(),
        });
        recordUsageTelemetry(workspaceRoot, {
          completed: !run.cancelled,
          cancelled: run.cancelled,
          toolCalls: run.toolCallCount,
        });
        emit('done', localResult);
        return localResult;
      }

      const scan = scanWorkspaceFiles(workspaceRoot, { maxFiles: 150, maxFileBytes: 256 * 1024 });
      const topFiles = searchSymbolsBM25(scan.files, run.prompt).slice(0, 6).map((h) => h.path);

      const mentioned = Array.from(run.prompt.matchAll(/@([A-Za-z0-9_./-]+)/g)).map((m) => m[1]);
      const expandedBlocks = [];
      for (const rel of mentioned.slice(0, 4)) {
        try {
          const f = readWorkspaceFile(workspaceRoot, rel);
          run.fileHashes.set(f.path, f.sha256);
          emit('trace', { verb: 'Read', arg: f.path, detail: `Attached @${f.path} (${f.lines} lines)` });
          expandedBlocks.push(`--- FILE: ${f.path} ---\n${f.content.slice(0, 4000)}`);
        } catch (err) {
          emit('trace', { verb: 'Blocked', arg: rel, detail: err.message });
        }
      }

      const enrichedPrompt = expandedBlocks.length
        ? `${run.prompt}\n\nATTACHED WORKSPACE FILES:\n${expandedBlocks.join('\n\n')}`
        : run.prompt;

      const discoveredMcpTools = await discoverEnabledMcpAgentTools(workspaceRoot, { timeoutMs: 3000 });
      for (const mt of discoveredMcpTools) {
        run.mcpToolsMap.set(mt.name, mt);
      }

      const enabledSkills = (settings.skills || []).filter((s) => s.enabled).map((s) => `- ${s.name}: ${s.desc}`);
      const projectMem = loadProjectMemory(workspaceRoot);
      let projectMemoryBlock = '';
      if (projectMem.hasMemory) {
        if (projectMem.activeSafe && projectMem.activeContent) {
          emit('trace', {
            verb: 'Memory',
            arg: projectMem.activePath,
            detail: `Loaded project instructions (${projectMem.activeContent.length} chars, CF-015 clean)`,
          });
          projectMemoryBlock = `Project memory (${projectMem.activePath}):\n${projectMem.activeContent.slice(0, 5000)}`;
        } else {
          emit('trace', {
            verb: 'Blocked',
            arg: projectMem.activePath || 'project-memory',
            detail: 'CF-015 blocked poisoned instructions in repository memory file.',
          });
        }
      }

      const intelTargets = Array.from(new Set([...mentioned.slice(0, 3), ...topFiles.slice(0, 3)]));
      const impactNotes = [];
      for (const rel of intelTargets) {
        try {
          const ci = getWorkspaceCodeIntel(workspaceRoot, rel);
          if (ci.target && ci.target.importedBy.length > 0) {
            impactNotes.push(`- ${rel} is imported by: ${ci.target.importedBy.slice(0, 6).join(', ')}`);
          }
        } catch { /* ignore */ }
      }

      const systemPrompt = [
        `You are Castforge, an autonomous coding engineer operating inside a real workspace on branch "${getCurrentBranch(workspaceRoot)}". Always identify yourself as Castforge in greetings and responses.`,
        `Execution mode: ${normMode}. ${normMode === 'Plan' ? 'You are in READ-ONLY Plan mode; inspect files and produce a concrete plan without modifying files.' : 'You may inspect files, apply minimal surgical edits via edit_file/write_file, delete/rename files safely, and verify via run_command.'}`,
        run.ownedFiles.length ? `File ownership lock: You may ONLY modify these files: ${run.ownedFiles.join(', ')}.` : '',
        `Relevant workspace files: ${topFiles.join(', ') || 'use list_files to inspect'}.`,
        impactNotes.length ? `Dependency impact map (check callers before changing exports):\n${impactNotes.join('\n')}` : '',
        projectMemoryBlock,
        discoveredMcpTools.length ? `Active external MCP tools available: ${discoveredMcpTools.map((t) => t.name).join(', ')}.` : '',
        enabledSkills.length ? `Active workspace directives:\n${enabledSkills.join('\n')}` : '',
        attachments.length ? `User attached files: ${attachments.join(', ')}` : '',
      ].filter(Boolean).join('\n');

      const tools = toolDefinitionsForDepth(run.depth, discoveredMcpTools);
      let totalInput = 0;
      let totalOutput = 0;
      let totalCostUsd = 0;
      let finalProse = '';

      const estimateTurnCost = (u) =>
        ((u.input || 0) / 1000) * (spec.costPer1kInput || 0) +
        ((u.output || 0) / 1000) * (spec.costPer1kOutput || 0);

      const checkBudgetAndBreaker = () => {
        if (run.circuitTripped) throw new Error(run.circuitTripped);
        if (totalCostUsd > budgetUsd) {
          throw new Error(`Mission spend ceiling reached ($${totalCostUsd.toFixed(4)} > $${budgetUsd.toFixed(2)}).`);
        }
      };

      const dispatchToolCall = async (tc) => {
        if (tc.parseError) {
          emit('trace', { verb: 'Recover', arg: tc.name || 'tool', detail: tc.parseError });
          return { ok: false, error: tc.parseError };
        }
        return executeTool(run, emit, tc.name, tc.args);
      };

      const httpOpts = {
        timeoutMs: Number(process.env.CASTFORGE_LLM_TIMEOUT_MS || 45000),
        maxRetries: 2,
        onRetry: ({ attempt, status, delayMs }) => {
          emit('trace', {
            verb: 'Retry',
            arg: `${spec.id} (${status})`,
            detail: `Transient failure; retrying attempt ${attempt + 1} in ${delayMs}ms.`,
          });
        },
      };

      const executeProtocolLoop = async (activeSpec, activeSecret) => {
        const turnCost = (u) =>
          ((u.input || 0) / 1000) * (activeSpec.costPer1kInput || 0) +
          ((u.output || 0) / 1000) * (activeSpec.costPer1kOutput || 0);
        const alternatingTurns = normalizeConversationTurns(normalizedHistory, enrichedPrompt);

        if (activeSpec.protocol === 'gemini') {
          let contents = alternatingTurns.map((m) => ({
            role: m.role === 'assistant' ? 'model' : 'user',
            parts: [{ text: m.text }],
          }));
          for (let turn = 1; turn <= normEffort.maxTurns; turn++) {
            if (run.cancelled) throw new Error('Cancelled by operator.');
            checkBudgetAndBreaker();
            const compacted = compactGeminiContents(contents);
            if (compacted.compacted) {
              contents = compacted.contents;
              emit('trace', { verb: 'Compacted', arg: 'Gemini context', detail: 'Compacted older tool observations at turn boundary.' });
            }
            emit('trace', { verb: 'Thinking', arg: `${activeSpec.id} (T${turn})`, detail: `Turn ${turn}/${normEffort.maxTurns}` });
            const res = await callGemini(activeSpec, activeSecret, systemPrompt, contents, tools, run.abortController.signal, httpOpts);
            totalInput += res.usage.input;
            totalOutput += res.usage.output;
            totalCostUsd += turnCost(res.usage);
            if (res.text) {
              finalProse = res.text;
              emit('token', { delta: res.text });
            }
            if (!res.toolCalls.length) break;
            contents.push({ role: 'model', parts: res.rawParts });
            const fnResponses = [];
            for (const tc of res.toolCalls) {
              const out = await dispatchToolCall(tc);
              fnResponses.push({ functionResponse: { name: tc.name, response: out } });
            }
            contents.push({ role: 'user', parts: fnResponses });
          }
        } else if (activeSpec.protocol === 'anthropic') {
          let messages = alternatingTurns.map((m) => ({
            role: m.role === 'assistant' ? 'assistant' : 'user',
            content: m.text,
          }));
          for (let turn = 1; turn <= normEffort.maxTurns; turn++) {
            if (run.cancelled) throw new Error('Cancelled by operator.');
            checkBudgetAndBreaker();
            const compacted = compactMessageHistory(messages);
            if (compacted.compacted) {
              messages = compacted.messages;
              emit('trace', { verb: 'Compacted', arg: 'Context window', detail: 'Compacted older tool observations at turn boundary.' });
            }
            emit('trace', { verb: 'Thinking', arg: `${activeSpec.id} (T${turn})`, detail: `Turn ${turn}/${normEffort.maxTurns}` });
            const res = await callAnthropic(activeSpec, activeSecret, systemPrompt, messages, tools, run.abortController.signal, httpOpts);
            totalInput += res.usage.input;
            totalOutput += res.usage.output;
            totalCostUsd += turnCost(res.usage);
            if (res.text) {
              finalProse = res.text;
              emit('token', { delta: res.text });
            }
            if (!res.toolCalls.length) break;
            const assistantBlocks = [];
            if (res.text) assistantBlocks.push({ type: 'text', text: res.text });
            for (const tc of res.toolCalls) {
              assistantBlocks.push({ type: 'tool_use', id: tc.id, name: tc.name, input: tc.args });
            }
            messages.push({ role: 'assistant', content: assistantBlocks });
            const toolResults = [];
            for (const tc of res.toolCalls) {
              const out = await dispatchToolCall(tc);
              toolResults.push({ type: 'tool_result', tool_use_id: tc.id, content: JSON.stringify(out) });
            }
            messages.push({ role: 'user', content: toolResults });
          }
        } else {
          let messages = [
            { role: 'system', content: systemPrompt },
            ...alternatingTurns.map((m) => ({
              role: m.role === 'assistant' ? 'assistant' : 'user',
              content: m.text,
            })),
          ];
          for (let turn = 1; turn <= normEffort.maxTurns; turn++) {
            if (run.cancelled) throw new Error('Cancelled by operator.');
            checkBudgetAndBreaker();
            const compacted = compactMessageHistory(messages);
            if (compacted.compacted) {
              messages = compacted.messages;
              emit('trace', { verb: 'Compacted', arg: 'Context window', detail: 'Compacted older tool observations at turn boundary.' });
            }
            emit('trace', { verb: 'Thinking', arg: `${activeSpec.id} (T${turn})`, detail: `Turn ${turn}/${normEffort.maxTurns}` });
            const res = await callOpenAiCompatible(activeSpec, activeSecret, messages, tools, run.abortController.signal, httpOpts);
            totalInput += res.usage.input;
            totalOutput += res.usage.output;
            totalCostUsd += turnCost(res.usage);
            if (res.text) {
              finalProse = res.text;
              emit('token', { delta: res.text });
            }
            if (!res.toolCalls.length) break;
            messages.push({
              role: 'assistant',
              content: res.text || null,
              tool_calls: res.toolCalls.map((tc) => ({
                id: tc.id,
                type: 'function',
                function: { name: tc.name, arguments: JSON.stringify(tc.args) },
              })),
            });
            for (const tc of res.toolCalls) {
              const out = await dispatchToolCall(tc);
              messages.push({ role: 'tool', tool_call_id: tc.id, content: JSON.stringify(out) });
            }
          }
        }
      };

      const activeSpec = spec;
      const activeSecret = secret;
      await executeProtocolLoop(activeSpec, activeSecret);

      // Live request succeeded — mark this provider key as validated
      if (activeSpec.protocol !== 'ollama' && activeSpec.protocol !== 'local') {
        vaultManager?.recordValidationResult?.(activeSpec.providerKey, {
          ok: true,
          httpStatus: 200,
          modelTested: activeSpec.id,
        });
      }

      let verification = null;
      if (settings.autoVerifyAfterEdit !== false && run.editedFiles.length > 0 && !run.cancelled) {
        verification = await runWorkspaceVerificationGate(workspaceRoot, {
          focusFiles: run.editedFiles,
          skipShellTests: true,
        });
        emit('trace', {
          verb: verification.allPassed ? 'Verified' : 'Warning',
          arg: `${verification.passedCount}/${verification.totalChecks} checks`,
          detail: verification.allPassed
            ? `Auto-verify passed in ${verification.totalDurationMs}ms.`
            : `${verification.failedCount} check(s) failed; inspect Review -> Verify Gate.`,
        });
        if (!verification.allPassed) {
          finalProse = `> **Auto-Verify Gate Failed**: ${verification.failedCount} check(s) reported issues after editing. Open **Review → Verify Gate** to inspect or auto-fix.\n\n${finalProse}`;
        }
      }

      if (run.lastCommandOk === false) {
        finalProse = `> **Verification Incomplete**: The last shell command exited with a non-zero status. Review the command output before accepting changes.\n\n${finalProse}`;
      }

      const verifyFailed = Boolean(verification && !verification.allPassed);
      const finalStatus = verifyFailed ? 'FAILED' : 'COMPLETED';
      const donePayload = {
        ok: !verifyFailed,
        live: true,
        runId,
        seq: run.seq,
        status: finalStatus,
        checkpointId: run.checkpointId,
        prose: finalProse || 'Mission completed.',
        model: activeSpec.id,
        provider: activeSpec.provider,
        requestedModel: resolved.requestedModel || activeSpec.id,
        requestedProvider: resolved.requestedProvider || activeSpec.provider,
        resolvedModel: activeSpec.id,
        resolvedProvider: activeSpec.provider,
        editedFiles: run.editedFiles,
        verification,
        usage: { input: totalInput, output: totalOutput, costUsd: Number(totalCostUsd.toFixed(6)) },
        meta: `${totalInput} / ${totalOutput} tok · $${totalCostUsd.toFixed(4)} · ${run.editedFiles.length} edit(s) · ${verifyFailed ? 'Verify Failed · ' : ''}${activeSpec.provider}`,
        traces: run.traces,
      };
      upsertTask(workspaceRoot, {
        id: runId,
        status: finalStatus,
        model: activeSpec.id,
        provider: activeSpec.provider,
        checkpointId: run.checkpointId,
        editedFiles: run.editedFiles,
        usage: donePayload.usage,
        endedAt: new Date().toISOString(),
      });
      recordUsageTelemetry(workspaceRoot, {
        completed: !verifyFailed,
        failed: verifyFailed,
        inputTokens: totalInput,
        outputTokens: totalOutput,
        costUsd: totalCostUsd,
        toolCalls: run.toolCallCount,
      });
      emit('done', donePayload);
      return donePayload;
    } catch (err) {
      const formatted = formatProviderError(run.modelSpec, err);
      const status = run.cancelled ? 'CANCELLED' : 'FAILED';
      if (!run.cancelled && (formatted.httpStatus === 401 || formatted.httpStatus === 403) && run.modelSpec.protocol !== 'ollama' && run.modelSpec.protocol !== 'local') {
        vaultManager?.recordValidationResult?.(run.modelSpec.providerKey, {
          ok: false,
          httpStatus: formatted.httpStatus,
          reason: formatted.summary,
          modelTested: run.modelSpec.id,
        });
      }
      const msg = run.cancelled ? 'Agent run cancelled by operator.' : formatted.summary;
      const errPayload = {
        ok: false,
        live: Boolean(secret),
        cancelled: run.cancelled,
        runId,
        seq: run.seq,
        status,
        errorKind: run.cancelled ? 'cancelled' : formatted.errorKind,
        httpStatus: formatted.httpStatus,
        errorSummary: msg,
        errorDetails: run.cancelled ? '' : formatted.details,
        suggestedActions: run.cancelled ? [] : ['open_vault', 'use_local_engine'],
        checkpointId: run.checkpointId,
        prose: msg,
        model: run.modelSpec.id,
        provider: run.modelSpec.provider,
        requestedModel: resolved.requestedModel || run.modelSpec.id,
        requestedProvider: resolved.requestedProvider || run.modelSpec.provider,
        resolvedModel: run.modelSpec.id,
        resolvedProvider: run.modelSpec.provider,
        editedFiles: run.editedFiles,
        meta: run.cancelled
          ? 'Cancelled'
          : `Failed${formatted.httpStatus ? ` (${formatted.httpStatus})` : ''} · ${run.modelSpec.provider}`,
        traces: run.traces,
      };
      upsertTask(workspaceRoot, {
        id: runId,
        status,
        model: run.modelSpec.id,
        provider: run.modelSpec.provider,
        error: redactSecrets(formatted.summary),
        checkpointId: run.checkpointId,
        editedFiles: run.editedFiles,
        endedAt: new Date().toISOString(),
      });
      recordUsageTelemetry(workspaceRoot, {
        failed: !run.cancelled,
        cancelled: run.cancelled,
        toolCalls: run.toolCallCount,
      });
      emit('done', errPayload);
      return errPayload;
    } finally {
      activeRuns.delete(runId);
    }
  }

  async function testProviderKey({ provider, modelId } = {}) {
    let targetSpec = null;
    if (modelId) {
      const norm = String(modelId).trim().toLowerCase();
      targetSpec = MODEL_CATALOG.find(
        (m) => m.id.toLowerCase() === norm || m.aliases.some((a) => a.toLowerCase() === norm)
      );
    }
    if (!targetSpec && provider) {
      const low = String(provider).trim().toLowerCase();
      targetSpec = MODEL_CATALOG.find(
        (m) =>
          m.providerKey.toLowerCase() === low ||
          m.provider.toLowerCase().includes(low) ||
          (low.includes('nvidia') && m.providerKey === 'nvidia_api_key') ||
          (low.includes('gemini') && m.providerKey === 'gemini_api_key') ||
          (low.includes('anthropic') && m.providerKey === 'anthropic_api_key') ||
          (low.includes('openai') && m.providerKey === 'openai_api_key') ||
          (low.includes('deepseek') && m.providerKey === 'deepseek_api_key') ||
          (low.includes('qwen') && m.providerKey === 'qwen_api_key')
      );
    }
    if (!targetSpec) {
      return {
        ok: false,
        status: 400,
        error: 'Unknown provider or model selected for key validation.',
      };
    }

    if (targetSpec.protocol === 'local') {
      return {
        ok: true,
        status: 200,
        providerKey: targetSpec.providerKey,
        providerLabel: targetSpec.provider,
        modelId: targetSpec.id,
        message: 'Castforge Local Engine runs offline and does not require a cloud API key.',
      };
    }

    if (targetSpec.protocol === 'ollama') {
      const ollamaBase = vaultManager.resolveProviderSecret(targetSpec.providerKey) || process.env.OLLAMA_BASE_URL || 'http://127.0.0.1:11434';
      const reachable = await probeOllamaReachable(ollamaBase);
      return {
        ok: reachable,
        status: 200,
        providerKey: targetSpec.providerKey,
        providerLabel: targetSpec.provider,
        modelId: targetSpec.id,
        message: reachable
          ? `Connected to Local Ollama at ${ollamaBase}.`
          : `Local Ollama daemon was not reachable at ${ollamaBase}.`,
      };
    }

    const secret = vaultManager.resolveProviderSecret(targetSpec.providerKey);
    const currentStatus = vaultManager.getProviderStatus(targetSpec.providerKey);
    if (!secret) {
      const msg = currentStatus.locked
        ? `${targetSpec.provider} key is locked in .castforge-vault.enc.json. Enter your 4-digit PIN to unlock it before testing.`
        : `No API key saved for ${targetSpec.provider}. Save your ${targetSpec.provider} API key first.`;
      return {
        ok: false,
        status: 400,
        providerKey: targetSpec.providerKey,
        providerLabel: targetSpec.provider,
        modelId: targetSpec.id,
        keyState: currentStatus.keyState || 'no_key',
        providerStatus: currentStatus,
        error: msg,
      };
    }

    const ac = new AbortController();
    const probeOpts = { timeoutMs: 12000, maxRetries: 0 };
    try {
      if (targetSpec.protocol === 'gemini') {
        await callGemini(
          targetSpec,
          secret,
          'Connectivity test.',
          [{ role: 'user', parts: [{ text: 'Reply with OK.' }] }],
          [],
          ac.signal,
          probeOpts
        );
      } else if (targetSpec.protocol === 'anthropic') {
        await callAnthropic(
          targetSpec,
          secret,
          'Connectivity test.',
          [{ role: 'user', content: 'Reply with OK.' }],
          [],
          ac.signal,
          probeOpts
        );
      } else {
        await callOpenAiCompatible(
          targetSpec,
          secret,
          [
            { role: 'system', content: 'Connectivity test.' },
            { role: 'user', content: 'Reply with OK.' },
          ],
          [],
          ac.signal,
          probeOpts
        );
      }
      const updated = vaultManager.recordValidationResult(targetSpec.providerKey, {
        ok: true,
        httpStatus: 200,
        modelTested: targetSpec.id,
      });
      return {
        ok: true,
        status: 200,
        providerKey: targetSpec.providerKey,
        providerLabel: targetSpec.provider,
        modelId: targetSpec.id,
        keyState: updated.keyState || 'validated',
        httpStatus: 200,
        providerStatus: updated,
        summary: vaultManager.readSummary(),
        message: `${targetSpec.provider} accepted the saved API key (tested with ${targetSpec.id}).`,
      };
    } catch (err) {
      const formatted = formatProviderError(targetSpec, err);
      const updated = vaultManager.recordValidationResult(targetSpec.providerKey, {
        ok: false,
        httpStatus: formatted.httpStatus,
        reason: formatted.summary,
        modelTested: targetSpec.id,
      });
      return {
        ok: false,
        status: 200,
        providerKey: targetSpec.providerKey,
        providerLabel: targetSpec.provider,
        modelId: targetSpec.id,
        keyState: updated.keyState || 'validation_failed',
        httpStatus: formatted.httpStatus,
        providerStatus: updated,
        summary: vaultManager.readSummary(),
        error: formatted.summary,
        details: formatted.details,
      };
    }
  }

  return {
    runAgentMission,
    testProviderKey,
    cancelRun,
    resolveApproval,
    executeTool,
  };
}
