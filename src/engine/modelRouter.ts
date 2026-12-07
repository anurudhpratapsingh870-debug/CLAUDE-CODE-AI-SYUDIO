import type { ModelProfile, RoutingRule, TaskCategory } from '../types/platform';

export const DEFAULT_MODELS: ModelProfile[] = [
  {
    id: 'gemini-4-hydrogen',
    name: 'Gemini 4 Hydrogen',
    provider: 'Google Gemini',
    gatewayRoute: 'litellm/google/gemini-4-hydrogen',
    liveBackend: true,
    contextWindowK: 1000,
    codingScore: 93,
    reasoningScore: 91,
    latencyMs: 620,
    costTier: 'balanced',
    available: true,
    capabilities: {
      toolCalling: 'verified',
      structuredOutputs: 'verified',
      contextCaching: true,
      parallelToolCalls: true,
      streaming: true,
    },
  },
  {
    id: 'gemini-3.1-flash-lite',
    name: 'Gemini 3.1 Flash Lite',
    provider: 'Google Gemini',
    gatewayRoute: 'litellm/google/gemini-3.1-flash-lite',
    liveBackend: true,
    contextWindowK: 1000,
    codingScore: 84,
    reasoningScore: 81,
    latencyMs: 280,
    costTier: 'economy',
    available: true,
    capabilities: {
      toolCalling: 'verified',
      structuredOutputs: 'verified',
      contextCaching: true,
      parallelToolCalls: true,
      streaming: true,
    },
  },
  {
    id: 'claude-sonnet-4',
    name: 'Claude Sonnet 4',
    provider: 'Anthropic',
    gatewayRoute: 'litellm/anthropic/claude-sonnet-4',
    liveBackend: false,
    contextWindowK: 200,
    codingScore: 95,
    reasoningScore: 92,
    latencyMs: 890,
    costTier: 'frontier',
    available: true,
    capabilities: {
      toolCalling: 'verified',
      structuredOutputs: 'verified',
      contextCaching: true,
      parallelToolCalls: true,
      streaming: true,
    },
  },
  {
    id: 'gpt-5-codex',
    name: 'GPT-5 Codex',
    provider: 'OpenAI',
    gatewayRoute: 'litellm/openai/gpt-5-codex',
    liveBackend: false,
    contextWindowK: 400,
    codingScore: 94,
    reasoningScore: 95,
    latencyMs: 940,
    costTier: 'frontier',
    available: true,
    capabilities: {
      toolCalling: 'verified',
      structuredOutputs: 'verified',
      contextCaching: true,
      parallelToolCalls: true,
      streaming: true,
    },
  },
  {
    id: 'deepseek-r1',
    name: 'DeepSeek R1',
    provider: 'DeepSeek',
    gatewayRoute: 'litellm/deepseek/deepseek-reasoner',
    liveBackend: false,
    contextWindowK: 128,
    codingScore: 89,
    reasoningScore: 94,
    latencyMs: 1240,
    costTier: 'economy',
    available: true,
    capabilities: {
      toolCalling: 'partial',
      structuredOutputs: 'verified',
      contextCaching: true,
      parallelToolCalls: false,
      streaming: true,
    },
  },
  {
    id: 'qwen3-coder-plus',
    name: 'Qwen3 Coder Plus',
    provider: 'Qwen',
    gatewayRoute: 'litellm/dashscope/qwen3-coder-plus',
    liveBackend: false,
    contextWindowK: 256,
    codingScore: 90,
    reasoningScore: 87,
    latencyMs: 540,
    costTier: 'economy',
    available: true,
    capabilities: {
      toolCalling: 'verified',
      structuredOutputs: 'verified',
      contextCaching: true,
      parallelToolCalls: true,
      streaming: true,
    },
  },
  {
    id: 'ollama-qwen25-coder-32b',
    name: 'Qwen 2.5 Coder 32B (Local)',
    provider: 'Local (Ollama / vLLM)',
    gatewayRoute: 'ollama/qwen2.5-coder:32b',
    liveBackend: false,
    contextWindowK: 128,
    codingScore: 82,
    reasoningScore: 79,
    latencyMs: 410,
    costTier: 'local',
    available: true,
    capabilities: {
      toolCalling: 'partial',
      structuredOutputs: 'partial',
      contextCaching: false,
      parallelToolCalls: false,
      streaming: true,
    },
  },
];

export const DEFAULT_ROUTING_RULES: RoutingRule[] = [
  {
    category: 'simple_edit',
    label: 'Simple code changes',
    strategy: 'Fast, economical coding model',
    recommendedModelId: 'gemini-3.1-flash-lite',
    overrideModelId: null,
  },
  {
    category: 'repo_understanding',
    label: 'Repository understanding',
    strategy: 'Strong long-context model (1M window)',
    recommendedModelId: 'gemini-4-hydrogen',
    overrideModelId: null,
  },
  {
    category: 'complex_architecture',
    label: 'Complex architecture',
    strategy: 'High-reasoning model with structured planning',
    recommendedModelId: 'gpt-5-codex',
    overrideModelId: null,
  },
  {
    category: 'large_implementation',
    label: 'Large-scale implementation',
    strategy: 'Strong coding model with verified tool calling',
    recommendedModelId: 'claude-sonnet-4',
    overrideModelId: null,
  },
  {
    category: 'debugging',
    label: 'Debugging & root-cause',
    strategy: 'Reasoning model selected by error complexity',
    recommendedModelId: 'gemini-4-hydrogen',
    overrideModelId: null,
  },
  {
    category: 'code_review',
    label: 'Code review',
    strategy: 'Independent reviewer model (cross-provider)',
    recommendedModelId: 'qwen3-coder-plus',
    overrideModelId: null,
  },
  {
    category: 'security_analysis',
    label: 'Security analysis',
    strategy: 'High-reasoning security inspection model',
    recommendedModelId: 'deepseek-r1',
    overrideModelId: null,
  },
  {
    category: 'documentation',
    label: 'Documentation & specs',
    strategy: 'Economical low-latency model',
    recommendedModelId: 'gemini-3.1-flash-lite',
    overrideModelId: null,
  },
];

export interface ModelSelectionCriteria {
  requireVerifiedToolCalling?: boolean;
  requireLongContextK?: number;
  preferEconomy?: boolean;
  requireLiveBackend?: boolean;
  automaticRouting?: boolean;
}

export interface ModelSelectionDecision {
  model: ModelProfile;
  reason: string;
  usedOverride: boolean;
  fallbackApplied: boolean;
}

export function selectModelForTask(
  category: TaskCategory,
  rules: RoutingRule[],
  models: ModelProfile[],
  criteria: ModelSelectionCriteria = {}
): ModelSelectionDecision {
  const {
    requireVerifiedToolCalling = false,
    requireLongContextK = 0,
    preferEconomy = false,
    requireLiveBackend = false,
    automaticRouting = true,
  } = criteria;

  const isEligible = (m: ModelProfile) => {
    if (!m.available) return false;
    if (requireLiveBackend && !m.liveBackend) return false;
    if (requireVerifiedToolCalling && m.capabilities.toolCalling !== 'verified') return false;
    if (requireLongContextK > 0 && m.contextWindowK < requireLongContextK) return false;
    return true;
  };

  const rule = rules.find((r) => r.category === category);

  // 1. Respect explicit user override if eligible
  if (rule?.overrideModelId) {
    const overrideModel = models.find((m) => m.id === rule.overrideModelId);
    if (overrideModel && isEligible(overrideModel)) {
      return {
        model: overrideModel,
        reason: `Manual routing override applied for ${rule.label.toLowerCase()}.`,
        usedOverride: true,
        fallbackApplied: false,
      };
    }
  }

  // 2. If automatic routing is enabled and rule's recommended model matches criteria (unless preferEconomy overrides)
  if (automaticRouting && rule && !preferEconomy) {
    const recommended = models.find((m) => m.id === rule.recommendedModelId);
    if (recommended && isEligible(recommended)) {
      return {
        model: recommended,
        reason: `Matched automatic policy: ${rule.strategy}.`,
        usedOverride: false,
        fallbackApplied: false,
      };
    }
  }

  // 3. Score remaining eligible candidates dynamically
  const candidates = models.filter(isEligible);
  if (candidates.length === 0) {
    const fallback = models.find((m) => m.available) ?? models[0];
    return {
      model: fallback,
      reason: 'Fallback to default available model because strict constraints eliminated all candidates.',
      usedOverride: false,
      fallbackApplied: true,
    };
  }

  const scored = [...candidates].sort((a, b) => {
    const scoreModel = (m: ModelProfile) => {
      let score = 0;
      if (category === 'simple_edit' || category === 'documentation') {
        score += (1500 - m.latencyMs) / 20 + (m.costTier === 'economy' || m.costTier === 'local' ? 30 : 0);
      } else if (category === 'repo_understanding') {
        score += m.contextWindowK / 15 + m.codingScore;
      } else if (category === 'complex_architecture' || category === 'security_analysis') {
        score += m.reasoningScore * 1.4 + m.codingScore * 0.6;
      } else {
        score += m.codingScore * 1.3 + m.reasoningScore * 0.7;
      }
      if (preferEconomy) {
        if (m.costTier === 'economy' || m.costTier === 'local') score += 35;
        if (m.costTier === 'frontier') score -= 25;
      }
      if (m.capabilities.toolCalling === 'verified') score += 10;
      return score;
    };
    return scoreModel(b) - scoreModel(a);
  });

  return {
    model: scored[0],
    reason: preferEconomy
      ? `Selected lowest-cost eligible model (${scored[0].costTier} tier) meeting constraints.`
      : `Auto-routed by benchmark, context window (${scored[0].contextWindowK}k), and tool-call reliability.`,
    usedOverride: false,
    fallbackApplied: Boolean(rule && scored[0].id !== rule.recommendedModelId),
  };
}
