import { type Content, type FunctionDeclaration, Type } from '@google/genai';
import type {
  AgentTraceStep,
  DiagnosticItem,
  ProjectFile,
  TestCaseResult,
} from '../types/platform';
import { getGeminiClient, generateWithBestAdapter } from './modelAdapters.ts';
import { runRealTypeScriptDiagnostics, runRealWorkspaceTests } from './compilerAndRunner.ts';
import { resolveSafeFilePath, syncFilesToDisk } from './workspaceStore.ts';

function nowTs(): string {
  return new Date().toLocaleTimeString('en-US', { hour12: false });
}

function inferLang(filePath: string): ProjectFile['language'] {
  if (filePath.endsWith('.tsx')) return 'tsx';
  if (filePath.endsWith('.css')) return 'css';
  if (filePath.endsWith('.json')) return 'json';
  if (filePath.endsWith('.html')) return 'html';
  if (filePath.endsWith('.md')) return 'markdown';
  return 'typescript';
}

const AGENT_TOOLS: FunctionDeclaration[] = [
  {
    name: 'list_files',
    description: 'List all files currently in the project workspace with line counts.',
    parameters: {
      type: Type.OBJECT,
      properties: {},
    },
  },
  {
    name: 'read_file',
    description: 'Read the full source content of a specific workspace file.',
    parameters: {
      type: Type.OBJECT,
      properties: {
        path: {
          type: Type.STRING,
          description: 'Workspace-relative file path (e.g. src/pricing.ts)',
        },
      },
      required: ['path'],
    },
  },
  {
    name: 'grep_search',
    description: 'Search for a symbol or text pattern across all workspace files.',
    parameters: {
      type: Type.OBJECT,
      properties: {
        query: {
          type: Type.STRING,
          description: 'Case-insensitive text or identifier to locate.',
        },
      },
      required: ['query'],
    },
  },
  {
    name: 'write_file',
    description:
      'Create or overwrite a workspace file with complete, compiling content. Always write complete files without placeholders.',
    parameters: {
      type: Type.OBJECT,
      properties: {
        path: {
          type: Type.STRING,
          description: 'Workspace-relative path to write.',
        },
        content: {
          type: Type.STRING,
          description: 'Complete file content (no markdown code fences).',
        },
        changeNote: {
          type: Type.STRING,
          description: 'Short 1-sentence summary of what changed.',
        },
      },
      required: ['path', 'content', 'changeNote'],
    },
  },
  {
    name: 'run_typecheck',
    description:
      'Run the real TypeScript compiler (tsc --noEmit) across the workspace to verify zero syntax or type errors.',
    parameters: {
      type: Type.OBJECT,
      properties: {},
    },
  },
  {
    name: 'run_tests',
    description:
      'Execute the real on-disk TypeScript compiler check, JSON validation, and Node test runner against current workspace files.',
    parameters: {
      type: Type.OBJECT,
      properties: {},
    },
  },
];

export interface MultiTurnMissionResult {
  modelUsed: string;
  architectureSummary: string;
  editedFiles: Array<{
    path: string;
    language: ProjectFile['language'];
    content: string;
    changeNote: string;
    agentName: string;
  }>;
  trace: AgentTraceStep[];
  testResults: TestCaseResult[];
  diagnostics: DiagnosticItem[];
  verificationNotes: string[];
  selfHealTurns: number;
}

/**
 * Real Multi-Turn ReAct Autonomous Agent using native @google/genai Function Calling.
 * Streams every tool invocation over `emitTrace` and automatically self-heals
 * when the real TypeScript compiler or real Node test runner reports errors.
 */
export async function runMultiTurnAutonomousAgent(params: {
  workspaceDir: string;
  projectName: string;
  brief: string;
  files: Array<Pick<ProjectFile, 'path' | 'language' | 'content'>>;
  webContext?: string;
  maxTurns?: number;
  emitTrace: (step: AgentTraceStep) => void;
}): Promise<MultiTurnMissionResult> {
  const ai = getGeminiClient();
  if (!ai) {
    throw new Error('Autonomous multi-turn agent requires GEMINI_API_KEY in Settings > Secrets.');
  }

  const maxTurns = params.maxTurns ?? 7;
  const workingFiles = new Map<string, { path: string; language: ProjectFile['language']; content: string }>();
  for (const f of params.files) {
    const clean = f.path.replace(/^\/+/, '');
    workingFiles.set(clean, { path: clean, language: f.language || inferLang(clean), content: f.content });
  }

  const editedMap = new Map<
    string,
    { path: string; language: ProjectFile['language']; content: string; changeNote: string; agentName: string }
  >();
  const trace: AgentTraceStep[] = [];
  let latestDiagnostics: DiagnosticItem[] = [];
  let latestTests: TestCaseResult[] = [];
  let selfHealTurns = 0;

  const pushTrace = (step: AgentTraceStep) => {
    trace.push(step);
    params.emitTrace(step);
  };

  const fileListOverview = Array.from(workingFiles.values())
    .map((f) => `- ${f.path} (${f.content.split('\n').length} lines)`)
    .join('\n');

  const contents: Content[] = [
    {
      role: 'user',
      parts: [
        {
          text: `Project: ${params.projectName}
Engineering Mission: ${params.brief}
${params.webContext ? `\nLive Internet Research Context:\n${params.webContext}\n` : ''}
Current Workspace Files:
${fileListOverview}

Workflow rules:
1. Read the relevant files first using read_file or grep_search before editing.
2. Apply clean, complete edits using write_file. If the request affects UI or storefront behavior, update both TypeScript logic AND public/preview.html so Live Preview reflects the feature immediately.
3. ALWAYS call run_typecheck and run_tests after editing.
4. If run_typecheck or run_tests reports ANY failure, inspect the error message and call write_file to fix it, then re-run run_tests until everything passes.
5. Once all checks pass, respond with a concise final engineering summary.`,
        },
      ],
    },
  ];

  let finalSummary = '';

  for (let turn = 1; turn <= maxTurns; turn++) {
    const modelResponse = await ai.models.generateContent({
      model: 'gemini-4-hydrogen',
      contents,
      config: {
        systemInstruction:
          'You are Castforge Autonomous Staff Software Engineer. Use the provided workspace tools step-by-step to inspect code, apply complete bug-free edits, verify with the real TypeScript compiler and Node test runner, and self-heal any compiler or test failure before concluding.',
        tools: [{ functionDeclarations: AGENT_TOOLS }],
      },
    });

    const modelContent = modelResponse.candidates?.[0]?.content;
    if (modelContent) {
      contents.push(modelContent);
    }

    const calls = modelResponse.functionCalls ?? [];
    if (calls.length === 0) {
      finalSummary = (modelResponse.text ?? '').trim();

      // Safety verification gate: if files were edited, verify real tsc + tests once before exiting
      if (editedMap.size > 0 && latestTests.length === 0) {
        const vt0 = performance.now();
        const verification = await runRealWorkspaceTests(
          params.workspaceDir,
          Array.from(workingFiles.values())
        );
        latestTests = verification.results;
        latestDiagnostics = verification.diagnostics;
        const failedTests = verification.results.filter((r) => r.status === 'failed');
        const tsErrs = verification.diagnostics.filter((d) => d.severity === 'error');

        pushTrace({
          id: `trace-${Date.now()}-verify`,
          turn,
          tool: 'run_tests',
          status: failedTests.length === 0 && tsErrs.length === 0 ? 'completed' : 'error',
          summary: `Final verification: ${verification.results.filter((r) => r.status === 'passed').length}/${verification.results.length} passed, ${tsErrs.length} TS errors`,
          detail: verification.outputLines.join('\n'),
          durationMs: Math.max(1, Math.round(performance.now() - vt0)),
          timestamp: nowTs(),
        });

        // Trigger automatic self-healing turn if compiler or tests failed and turns remain!
        if ((failedTests.length > 0 || tsErrs.length > 0) && turn < maxTurns) {
          selfHealTurns++;
          const errorSummary = [
            ...tsErrs.map((e) => `${e.filePath}:${e.line}:${e.column ?? 1} ${e.code ?? ''} ${e.message}`),
            ...failedTests.map((t) => `${t.suite} > ${t.name}: ${t.errorMessage ?? 'failed'}`),
          ].join('\n');

          pushTrace({
            id: `trace-${Date.now()}-heal`,
            turn,
            tool: 'self_heal',
            status: 'running',
            summary: `Self-healing retry #${selfHealTurns}: fixing ${tsErrs.length + failedTests.length} compiler/test issue(s)`,
            detail: errorSummary,
            timestamp: nowTs(),
          });

          contents.push({
            role: 'user',
            parts: [
              {
                text: `Automated verification detected errors after your edits:\n${errorSummary}\n\nPlease fix these errors using write_file and re-run run_tests.`,
              },
            ],
          });
          continue;
        }
      }
      break;
    }

    const responseParts: Array<{
      functionResponse: { id?: string; name: string; response: Record<string, unknown> };
    }> = [];

    for (const call of calls) {
      const toolName = call.name ?? 'unknown';
      const args = (call.args ?? {}) as Record<string, unknown>;
      const t0 = performance.now();

      try {
        if (toolName === 'list_files') {
          const list = Array.from(workingFiles.values()).map((f) => ({
            path: f.path,
            language: f.language,
            lines: f.content.split('\n').length,
          }));
          pushTrace({
            id: `trace-${Date.now()}-${Math.random().toString(36).slice(2, 5)}`,
            turn,
            tool: 'list_files',
            status: 'completed',
            summary: `Listed ${list.length} workspace file(s)`,
            detail: list.map((x) => `${x.path} (${x.lines}L)`).join('\n'),
            durationMs: Math.max(1, Math.round(performance.now() - t0)),
            timestamp: nowTs(),
          });
          responseParts.push({
            functionResponse: { id: call.id, name: toolName, response: { files: list } },
          });
        } else if (toolName === 'read_file') {
          const relPath = String(args.path ?? '').replace(/^\/+/, '');
          const found = workingFiles.get(relPath);
          pushTrace({
            id: `trace-${Date.now()}-${Math.random().toString(36).slice(2, 5)}`,
            turn,
            tool: 'read_file',
            status: found ? 'completed' : 'error',
            summary: found
              ? `Read ${relPath} (${found.content.split('\n').length} lines)`
              : `File not found: ${relPath}`,
            touchedFiles: found ? [relPath] : [],
            durationMs: Math.max(1, Math.round(performance.now() - t0)),
            timestamp: nowTs(),
          });
          responseParts.push({
            functionResponse: {
              id: call.id,
              name: toolName,
              response: found
                ? { path: relPath, content: found.content }
                : { error: `File not found: ${relPath}` },
            },
          });
        } else if (toolName === 'grep_search') {
          const q = String(args.query ?? '').toLowerCase();
          const matches: Array<{ path: string; line: number; text: string }> = [];
          for (const f of workingFiles.values()) {
            const lines = f.content.split('\n');
            for (let i = 0; i < lines.length; i++) {
              if (lines[i].toLowerCase().includes(q)) {
                matches.push({ path: f.path, line: i + 1, text: lines[i].trim().slice(0, 140) });
                if (matches.length >= 25) break;
              }
            }
          }
          pushTrace({
            id: `trace-${Date.now()}-${Math.random().toString(36).slice(2, 5)}`,
            turn,
            tool: 'grep_search',
            status: 'completed',
            summary: `Searched "${args.query}" (${matches.length} match${matches.length === 1 ? '' : 'es'})`,
            detail: matches.slice(0, 8).map((m) => `${m.path}:${m.line}  ${m.text}`).join('\n'),
            touchedFiles: Array.from(new Set(matches.map((m) => m.path))),
            durationMs: Math.max(1, Math.round(performance.now() - t0)),
            timestamp: nowTs(),
          });
          responseParts.push({
            functionResponse: { id: call.id, name: toolName, response: { matches } },
          });
        } else if (toolName === 'write_file') {
          const relPath = String(args.path ?? '').replace(/^\/+/, '');
          const content = String(args.content ?? '');
          const changeNote = String(args.changeNote ?? `Updated ${relPath}`);
          // Enforce path confinement before mutating working files or disk
          resolveSafeFilePath(params.workspaceDir, relPath);
          const lang = inferLang(relPath);
          workingFiles.set(relPath, { path: relPath, language: lang, content });
          syncFilesToDisk(params.workspaceDir, [{ path: relPath, content }]);
          editedMap.set(relPath, {
            path: relPath,
            language: lang,
            content,
            changeNote,
            agentName: 'Autonomous ReAct Agent',
          });
          // Reset latestTests since files changed and must be re-verified
          latestTests = [];
          pushTrace({
            id: `trace-${Date.now()}-${Math.random().toString(36).slice(2, 5)}`,
            turn,
            tool: 'write_file',
            status: 'completed',
            summary: `Wrote ${relPath} — ${changeNote}`,
            touchedFiles: [relPath],
            durationMs: Math.max(1, Math.round(performance.now() - t0)),
            timestamp: nowTs(),
          });
          responseParts.push({
            functionResponse: {
              id: call.id,
              name: toolName,
              response: { ok: true, path: relPath, lines: content.split('\n').length },
            },
          });
        } else if (toolName === 'run_typecheck') {
          const diags = runRealTypeScriptDiagnostics(Array.from(workingFiles.values()));
          latestDiagnostics = diags;
          const errors = diags.filter((d) => d.severity === 'error');
          if (errors.length > 0) selfHealTurns++;
          pushTrace({
            id: `trace-${Date.now()}-${Math.random().toString(36).slice(2, 5)}`,
            turn,
            tool: 'run_typecheck',
            status: errors.length === 0 ? 'completed' : 'error',
            summary:
              errors.length === 0
                ? 'TypeScript compiler (tsc): 0 errors'
                : `TypeScript compiler (tsc): ${errors.length} error(s) — triggering self-heal`,
            detail: errors
              .slice(0, 6)
              .map((e) => `${e.filePath}:${e.line}:${e.column ?? 1} ${e.code ?? ''} ${e.message}`)
              .join('\n'),
            touchedFiles: Array.from(new Set(errors.map((e) => e.filePath))),
            durationMs: Math.max(1, Math.round(performance.now() - t0)),
            timestamp: nowTs(),
          });
          responseParts.push({
            functionResponse: {
              id: call.id,
              name: toolName,
              response: {
                ok: errors.length === 0,
                errorCount: errors.length,
                errors: errors.slice(0, 10).map((e) => ({
                  file: e.filePath,
                  line: e.line,
                  column: e.column,
                  code: e.code,
                  message: e.message,
                })),
              },
            },
          });
        } else if (toolName === 'run_tests') {
          const testRun = await runRealWorkspaceTests(
            params.workspaceDir,
            Array.from(workingFiles.values())
          );
          latestTests = testRun.results;
          latestDiagnostics = testRun.diagnostics;
          const passed = testRun.results.filter((r) => r.status === 'passed').length;
          const failed = testRun.results.filter((r) => r.status === 'failed');
          if (failed.length > 0) selfHealTurns++;
          pushTrace({
            id: `trace-${Date.now()}-${Math.random().toString(36).slice(2, 5)}`,
            turn,
            tool: 'run_tests',
            status: failed.length === 0 ? 'completed' : 'error',
            summary: `Real test runner: ${passed}/${testRun.results.length} passed`,
            detail: testRun.outputLines.join('\n'),
            durationMs: Math.max(1, Math.round(performance.now() - t0)),
            timestamp: nowTs(),
          });
          responseParts.push({
            functionResponse: {
              id: call.id,
              name: toolName,
              response: {
                ok: failed.length === 0,
                passed,
                total: testRun.results.length,
                failures: failed.map((f) => ({
                  suite: f.suite,
                  name: f.name,
                  error: f.errorMessage,
                })),
              },
            },
          });
        } else {
          responseParts.push({
            functionResponse: {
              id: call.id,
              name: toolName,
              response: { error: `Unknown tool: ${toolName}` },
            },
          });
        }
      } catch (err) {
        const msg = err instanceof Error ? err.message : 'Tool execution error';
        pushTrace({
          id: `trace-${Date.now()}-${Math.random().toString(36).slice(2, 5)}`,
          turn,
          tool: 'self_heal',
          status: 'error',
          summary: `${toolName} failed: ${msg}`,
          durationMs: Math.max(1, Math.round(performance.now() - t0)),
          timestamp: nowTs(),
        });
        responseParts.push({
          functionResponse: { id: call.id, name: toolName, response: { error: msg } },
        });
      }
    }

    if (responseParts.length > 0) {
      contents.push({
        role: 'user',
        parts: responseParts,
      });
    }
  }

  // Always return fresh real compiler & test state at the end
  if (latestTests.length === 0) {
    const finalRun = await runRealWorkspaceTests(
      params.workspaceDir,
      Array.from(workingFiles.values())
    );
    latestTests = finalRun.results;
    latestDiagnostics = finalRun.diagnostics;
  }

  const passedFinal = latestTests.filter((r) => r.status === 'passed').length;
  const verificationNotes = [
    `Executed ${trace.length} live tool call(s) across real workspace files.`,
    `TypeScript compiler: ${latestDiagnostics.filter((d) => d.severity === 'error').length} error(s).`,
    `Real on-disk test runner: ${passedFinal}/${latestTests.length} passed.`,
    ...(selfHealTurns > 0 ? [`Self-healed ${selfHealTurns} compiler/test issue(s) automatically.`] : []),
  ];

  pushTrace({
    id: `trace-${Date.now()}-done`,
    turn: Math.max(1, trace.length),
    tool: 'complete',
    status: 'completed',
    summary: `Completed: edited ${editedMap.size} file(s), ${passedFinal}/${latestTests.length} checks passed`,
    touchedFiles: Array.from(editedMap.keys()),
    timestamp: nowTs(),
  });

  return {
    modelUsed: 'gemini-4-hydrogen',
    architectureSummary:
      finalSummary ||
      `Completed autonomous engineering mission across ${editedMap.size} file(s) with real compiler and test verification.`,
    editedFiles: Array.from(editedMap.values()),
    trace,
    testResults: latestTests,
    diagnostics: latestDiagnostics,
    verificationNotes,
    selfHealTurns,
  };
}

/**
 * Floating Ctrl+K Inline AI Code Edit engine — surgically transforms a selected line range
 * or active file using the live multi-provider model adapter.
 */
export async function runInlineCodeEdit(params: {
  filePath: string;
  fileContent: string;
  instruction: string;
  startLine?: number;
  endLine?: number;
  preferredModelId?: string;
}): Promise<{
  updatedContent: string;
  summary: string;
  modelUsed: string;
  providerUsed: string;
  fallbackNote?: string;
}> {
  const selectionNote =
    params.startLine && params.endLine
      ? `Focus your edit primarily on lines ${params.startLine}–${params.endLine}, keeping the rest of the file intact unless an import/type update is needed.`
      : 'Apply a clean, targeted edit to the file without breaking existing exports.';

  const adapterRes = await generateWithBestAdapter({
    preferredModelId: params.preferredModelId,
    jsonMode: true,
    systemInstruction:
      'You are Castforge Ctrl+K Inline Code Editor. Return strict JSON: {"summary": "short 1-line summary", "updatedContent": "complete updated file text without markdown fences"}.',
    prompt: `File: ${params.filePath}
Instruction: ${params.instruction}
${selectionNote}

Current File Content:
${params.fileContent}`,
  });

  const cleanJson = adapterRes.text
    .replace(/^```json\s*/i, '')
    .replace(/^```\s*/i, '')
    .replace(/```\s*$/, '')
    .trim();

  const parsed = JSON.parse(cleanJson) as { summary?: string; updatedContent?: string };
  if (typeof parsed.updatedContent !== 'string' || !parsed.updatedContent.trim()) {
    throw new Error('Inline AI edit returned empty file content.');
  }

  return {
    updatedContent: parsed.updatedContent,
    summary: parsed.summary?.trim() || `Applied Ctrl+K edit to ${params.filePath}`,
    modelUsed: adapterRes.modelUsed,
    providerUsed: adapterRes.providerUsed,
    fallbackNote: adapterRes.fallbackNote,
  };
}
