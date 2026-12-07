import { useState } from 'react';
import { Check, Cpu, RotateCcw, Sliders } from 'lucide-react';
import type {
  ModelProfile,
  ProviderReadiness,
  RoutingRule,
  TaskCategory,
} from '../types/platform';
import { selectModelForTask } from '../engine/modelRouter';

interface ModelGatewayViewProps {
  models: ModelProfile[];
  routingRules: RoutingRule[];
  automaticRouting: boolean;
  preferEconomy: boolean;
  geminiLiveConfigured: boolean;
  providerReadiness?: ProviderReadiness;
  onToggleAutomaticRouting: (next: boolean) => void;
  onTogglePreferEconomy: (next: boolean) => void;
  onOverrideRule: (category: TaskCategory, modelId: string | null) => void;
  onResetOverrides: () => void;
  onToggleModelAvailability: (modelId: string) => void;
}

export function ModelGatewayView({
  models,
  routingRules,
  automaticRouting,
  preferEconomy,
  geminiLiveConfigured,
  providerReadiness,
  onToggleAutomaticRouting,
  onTogglePreferEconomy,
  onOverrideRule,
  onResetOverrides,
  onToggleModelAvailability,
}: ModelGatewayViewProps) {
  const [probeCategory, setProbeCategory] = useState<TaskCategory>('large_implementation');
  const [probeRequireTools, setProbeRequireTools] = useState(true);
  const [probeLongContext, setProbeLongContext] = useState(false);
  const [probeLiveOnly, setProbeLiveOnly] = useState(false);

  const probeResult = selectModelForTask(probeCategory, routingRules, models, {
    automaticRouting,
    preferEconomy,
    requireVerifiedToolCalling: probeRequireTools,
    requireLongContextK: probeLongContext ? 256 : 0,
    requireLiveBackend: probeLiveOnly,
  });

  const activeOverridesCount = routingRules.filter((r) => r.overrideModelId !== null).length;

  return (
    <main className="flex-1 overflow-y-auto bg-[#0C0E12]">
      <div className="max-w-[1240px] mx-auto px-8 py-8 space-y-8">
        {/* Header */}
        <div className="flex flex-col md:flex-row md:items-end justify-between gap-4 pb-6 border-b border-[#242A36]">
          <div>
            <h1 className="font-display text-2xl font-semibold text-white tracking-tight">
              Model Gateway & Intelligent Router
            </h1>
            <p className="mt-1.5 text-[14px] text-[#9AA3B2]">
              Route engineering tasks across Google Gemini, Anthropic, OpenAI, DeepSeek, Qwen, and local runtimes
              by benchmark strength, context window, and tool-call reliability.
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-3 shrink-0 text-[12px] font-mono text-[#8C95A6]">
            <span>
              Gemini:{' '}
              <strong className={geminiLiveConfigured ? 'text-[#22C55E]' : 'text-[#F59E0B]'}>
                {geminiLiveConfigured ? 'Live' : 'Unset'}
              </strong>
            </span>
            {providerReadiness && (
              <>
                <span>·</span>
                <span>
                  Claude:{' '}
                  <strong className={providerReadiness.anthropic ? 'text-[#22C55E]' : 'text-[#6B7485]'}>
                    {providerReadiness.anthropic ? 'Live' : 'Fallback'}
                  </strong>
                </span>
                <span>·</span>
                <span>
                  OpenAI:{' '}
                  <strong className={providerReadiness.openai ? 'text-[#22C55E]' : 'text-[#6B7485]'}>
                    {providerReadiness.openai ? 'Live' : 'Fallback'}
                  </strong>
                </span>
                <span>·</span>
                <span>
                  DeepSeek:{' '}
                  <strong className={providerReadiness.deepseek ? 'text-[#22C55E]' : 'text-[#6B7485]'}>
                    {providerReadiness.deepseek ? 'Live' : 'Fallback'}
                  </strong>
                </span>
                <span>·</span>
                <span>
                  Ollama:{' '}
                  <strong className={providerReadiness.ollama ? 'text-[#22C55E]' : 'text-[#6B7485]'}>
                    {providerReadiness.ollama ? 'Live' : 'Fallback'}
                  </strong>
                </span>
              </>
            )}
          </div>
        </div>

        {/* Global Controls & Interactive Route Simulator */}
        <div className="grid grid-cols-1 lg:grid-cols-12 gap-6">
          <section
            aria-label="Global routing controls"
            className="lg:col-span-5 p-5 bg-[#11141A] border border-[#242A36] rounded-lg space-y-4"
          >
            <div className="flex items-center justify-between">
              <h2 className="font-display text-[15px] font-semibold text-white flex items-center gap-2">
                <Sliders className="w-4 h-4 text-[#60A5FA]" aria-hidden="true" />
                Routing Policy
              </h2>
              {activeOverridesCount > 0 && (
                <button
                  type="button"
                  onClick={onResetOverrides}
                  className="inline-flex items-center gap-1.5 text-[12px] text-[#9AA3B2] hover:text-white transition-colors"
                >
                  <RotateCcw className="w-3.5 h-3.5" aria-hidden="true" />
                  Reset {activeOverridesCount} override{activeOverridesCount === 1 ? '' : 's'}
                </button>
              )}
            </div>

            <div className="divide-y divide-[#242A36]">
              <label className="py-3 flex items-center justify-between gap-4 cursor-pointer">
                <div>
                  <div className="text-[13px] font-medium text-[#E6E9EF]">Automatic Task Allocation</div>
                  <div className="text-[12px] text-[#8C95A6]">
                    Match task complexity to specialized coding and reasoning models instead of one default.
                  </div>
                </div>
                <input
                  type="checkbox"
                  checked={automaticRouting}
                  onChange={(e) => onToggleAutomaticRouting(e.target.checked)}
                  className="w-4 h-4 accent-[#3B82F6] shrink-0"
                />
              </label>

              <label className="py-3 flex items-center justify-between gap-4 cursor-pointer">
                <div>
                  <div className="text-[13px] font-medium text-[#E6E9EF]">Prefer Economical Tiers</div>
                  <div className="text-[12px] text-[#8C95A6]">
                    Bias router toward low-latency economy and local models whenever capability checks pass.
                  </div>
                </div>
                <input
                  type="checkbox"
                  checked={preferEconomy}
                  onChange={(e) => onTogglePreferEconomy(e.target.checked)}
                  className="w-4 h-4 accent-[#3B82F6] shrink-0"
                />
              </label>
            </div>
          </section>

          <section
            aria-label="Routing decision probe"
            className="lg:col-span-7 p-5 bg-[#11141A] border border-[#242A36] rounded-lg space-y-4"
          >
            <h2 className="font-display text-[15px] font-semibold text-white flex items-center gap-2">
              <Cpu className="w-4 h-4 text-[#60A5FA]" aria-hidden="true" />
              Live Routing Probe
            </h2>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
              <div>
                <label htmlFor="probe-task" className="block text-[12px] font-medium text-[#9AA3B2] mb-1.5">
                  Task Workload
                </label>
                <select
                  id="probe-task"
                  value={probeCategory}
                  onChange={(e) => setProbeCategory(e.target.value as TaskCategory)}
                  className="w-full px-3 py-2 text-[13px] bg-[#0C0E12] border border-[#2A3242] rounded-md text-white focus:outline-none focus:border-[#3B82F6]"
                >
                  {routingRules.map((rule) => (
                    <option key={rule.category} value={rule.category}>
                      {rule.label}
                    </option>
                  ))}
                </select>
              </div>

              <div className="flex flex-col justify-center gap-2 pt-1">
                <label className="inline-flex items-center gap-2 text-[12px] text-[#C8CFD9] cursor-pointer">
                  <input
                    type="checkbox"
                    checked={probeRequireTools}
                    onChange={(e) => setProbeRequireTools(e.target.checked)}
                    className="accent-[#3B82F6]"
                  />
                  Require verified tool calling
                </label>
                <label className="inline-flex items-center gap-2 text-[12px] text-[#C8CFD9] cursor-pointer">
                  <input
                    type="checkbox"
                    checked={probeLongContext}
                    onChange={(e) => setProbeLongContext(e.target.checked)}
                    className="accent-[#3B82F6]"
                  />
                  Require 256k+ context window
                </label>
                <label className="inline-flex items-center gap-2 text-[12px] text-[#C8CFD9] cursor-pointer">
                  <input
                    type="checkbox"
                    checked={probeLiveOnly}
                    onChange={(e) => setProbeLiveOnly(e.target.checked)}
                    className="accent-[#3B82F6]"
                  />
                  Restrict to live server backend
                </label>
              </div>
            </div>

            <div className="pt-3 border-t border-[#242A36] flex flex-col sm:flex-row sm:items-center justify-between gap-2">
              <div>
                <div className="text-[12px] text-[#8C95A6]">Resolved Target Model</div>
                <div className="text-[14px] font-semibold text-white mt-0.5">
                  {probeResult.model.name}{' '}
                  <span className="font-mono text-[12px] font-normal text-[#8C95A6]">
                    · {probeResult.model.provider} · {probeResult.model.gatewayRoute}
                  </span>
                </div>
                <p className="text-[12px] text-[#9AA3B2] mt-1">{probeResult.reason}</p>
              </div>
              <div className="text-right font-mono text-[12px] text-[#9AA3B2] tabular-nums shrink-0">
                <div>{probeResult.model.contextWindowK}k ctx</div>
                <div>~{probeResult.model.latencyMs}ms TTFT</div>
              </div>
            </div>
          </section>
        </div>

        {/* Task Allocation Table */}
        <section aria-labelledby="allocation-table-heading">
          <div className="flex items-center justify-between mb-3">
            <h2 id="allocation-table-heading" className="font-display text-[15px] font-semibold text-white">
              Intelligent Task Allocation Matrix
            </h2>
            <span className="text-[12px] text-[#8C95A6]">
              Override any workload to pin a specific provider model
            </span>
          </div>

          <div className="overflow-x-auto border border-[#242A36] rounded-lg bg-[#11141A]">
            <table className="w-full text-left border-collapse">
              <thead>
                <tr className="border-b border-[#242A36] text-[12px] font-medium text-[#8C95A6]">
                  <th className="py-3 px-4">Task Category</th>
                  <th className="py-3 px-4">Selection Strategy</th>
                  <th className="py-3 px-4">Effective Model</th>
                  <th className="py-3 px-4 text-right">Override Assignment</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-[#242A36] text-[13px]">
                {routingRules.map((rule) => {
                  const decision = selectModelForTask(rule.category, routingRules, models, {
                    automaticRouting,
                    preferEconomy,
                  });
                  return (
                    <tr key={rule.category} className="hover:bg-[#151921] transition-colors">
                      <td className="py-3 px-4 font-medium text-white whitespace-nowrap">{rule.label}</td>
                      <td className="py-3 px-4 text-[#9AA3B2]">{rule.strategy}</td>
                      <td className="py-3 px-4 font-mono text-[12px] text-[#E6E9EF] whitespace-nowrap">
                        {decision.model.name}
                        <span className="text-[#6B7485]"> · {decision.model.provider}</span>
                      </td>
                      <td className="py-3 px-4 text-right">
                        <select
                          aria-label={`Model override for ${rule.label}`}
                          value={rule.overrideModelId ?? ''}
                          onChange={(e) =>
                            onOverrideRule(rule.category, e.target.value ? e.target.value : null)
                          }
                          className="px-2.5 py-1.5 text-[12px] bg-[#0C0E12] border border-[#2A3242] rounded-md text-[#E6E9EF] focus:outline-none focus:border-[#3B82F6]"
                        >
                          <option value="">Auto ({models.find((m) => m.id === rule.recommendedModelId)?.name})</option>
                          {models.map((m) => (
                            <option key={m.id} value={m.id} disabled={!m.available}>
                              {m.name} ({m.provider}){!m.available ? ' — Offline' : ''}
                            </option>
                          ))}
                        </select>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        </section>

        {/* Provider Compatibility Matrix */}
        <section aria-labelledby="compat-matrix-heading">
          <div className="flex items-center justify-between mb-3">
            <h2 id="compat-matrix-heading" className="font-display text-[15px] font-semibold text-white">
              Provider Compatibility & Benchmark Matrix
            </h2>
            <span className="text-[12px] text-[#8C95A6]">
              Toggle provider availability to test automatic failover routing
            </span>
          </div>

          <div className="overflow-x-auto border border-[#242A36] rounded-lg bg-[#11141A]">
            <table className="w-full text-left border-collapse">
              <thead>
                <tr className="border-b border-[#242A36] text-[12px] font-medium text-[#8C95A6]">
                  <th className="py-3 px-4">Model</th>
                  <th className="py-3 px-4">Provider</th>
                  <th className="py-3 px-4 text-right">Context</th>
                  <th className="py-3 px-4 text-right">Coding</th>
                  <th className="py-3 px-4 text-right">Latency</th>
                  <th className="py-3 px-4">Tool Calling</th>
                  <th className="py-3 px-4">Caching</th>
                  <th className="py-3 px-4">Execution</th>
                  <th className="py-3 px-4 text-right">Route Status</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-[#242A36] text-[13px]">
                {models.map((model) => (
                  <tr
                    key={model.id}
                    className={`transition-colors ${
                      model.available ? 'hover:bg-[#151921]' : 'opacity-55 bg-[#0E1117]'
                    }`}
                  >
                    <td className="py-3 px-4 font-medium text-white whitespace-nowrap">{model.name}</td>
                    <td className="py-3 px-4 text-[#9AA3B2] whitespace-nowrap">{model.provider}</td>
                    <td className="py-3 px-4 text-right font-mono text-[12px] tabular-nums text-[#E6E9EF]">
                      {model.contextWindowK}k
                    </td>
                    <td className="py-3 px-4 text-right font-mono text-[12px] tabular-nums text-[#E6E9EF]">
                      {model.codingScore}
                    </td>
                    <td className="py-3 px-4 text-right font-mono text-[12px] tabular-nums text-[#9AA3B2]">
                      {model.latencyMs}ms
                    </td>
                    <td className="py-3 px-4 font-mono text-[12px]">
                      <span
                        className={
                          model.capabilities.toolCalling === 'verified'
                            ? 'text-[#22C55E]'
                            : 'text-[#F59E0B]'
                        }
                      >
                        {model.capabilities.toolCalling === 'verified' ? 'Verified' : 'Partial'}
                      </span>
                    </td>
                    <td className="py-3 px-4 text-[#9AA3B2]">
                      {model.capabilities.contextCaching ? (
                        <span className="inline-flex items-center gap-1 text-[12px] text-[#E6E9EF]">
                          <Check className="w-3.5 h-3.5 text-[#22C55E]" aria-hidden="true" />
                          Yes
                        </span>
                      ) : (
                        <span className="text-[12px] text-[#6B7485]">No</span>
                      )}
                    </td>
                    <td className="py-3 px-4 font-mono text-[12px] whitespace-nowrap">
                      {(() => {
                        const providerKey =
                          model.provider === 'Google Gemini'
                            ? 'gemini'
                            : model.provider === 'Anthropic'
                            ? 'anthropic'
                            : model.provider === 'OpenAI'
                            ? 'openai'
                            : model.provider === 'DeepSeek'
                            ? 'deepseek'
                            : model.provider === 'Qwen'
                            ? 'qwen'
                            : 'ollama';
                        const isLive =
                          providerReadiness?.[providerKey] ??
                          (model.provider === 'Google Gemini' && geminiLiveConfigured);
                        return isLive ? (
                          <span className="text-[#4ADE80]">Live Server Adapter</span>
                        ) : (
                          <span className="text-[#8C95A6]">Auto-Fallback (Gemini)</span>
                        );
                      })()}
                    </td>
                    <td className="py-3 px-4 text-right">
                      <button
                        type="button"
                        onClick={() => onToggleModelAvailability(model.id)}
                        className={`px-2.5 py-1 text-[12px] font-medium rounded border transition-colors whitespace-nowrap ${
                          model.available
                            ? 'text-[#22C55E] border-[#242A36] bg-[#0C0E12] hover:border-[#333C4D]'
                            : 'text-[#EF4444] border-[#3F1D22] bg-[#1A1013] hover:border-[#EF4444]'
                        }`}
                      >
                        {model.available ? 'Online' : 'Offline'}
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>
      </div>
    </main>
  );
}
