import { GoogleGenAI } from '@google/genai';
import type { ProviderReadiness } from '../types/platform';

export function getGeminiClient(): GoogleGenAI | null {
  const apiKey = process.env.GEMINI_API_KEY;
  if (!apiKey || apiKey === 'MY_GEMINI_API_KEY') {
    return null;
  }
  return new GoogleGenAI({
    apiKey,
    httpOptions: {
      headers: {
        'User-Agent': 'aistudio-build',
      },
    },
  });
}

export function getProviderReadiness(): ProviderReadiness {
  const hasVal = (k?: string) => Boolean(k && k.trim().length > 4 && !k.startsWith('MY_'));
  return {
    gemini: Boolean(getGeminiClient()),
    anthropic: hasVal(process.env.ANTHROPIC_API_KEY),
    openai: hasVal(process.env.OPENAI_API_KEY),
    deepseek: hasVal(process.env.DEEPSEEK_API_KEY),
    qwen: hasVal(process.env.QWEN_API_KEY),
    ollama: hasVal(process.env.OLLAMA_BASE_URL),
  };
}

export interface MultiProviderRequest {
  preferredModelId?: string;
  systemInstruction: string;
  prompt: string;
  jsonMode?: boolean;
}

export interface MultiProviderResponse {
  text: string;
  providerUsed: string;
  modelUsed: string;
  fallbackNote?: string;
}

/**
 * Live multi-provider server adapter supporting Gemini, Anthropic Claude, OpenAI GPT,
 * DeepSeek, Qwen, and Local Ollama using strictly server-side environment secrets.
 * Falls back cleanly to Gemini 4 Hydrogen when an optional external provider key is unset.
 */
export async function generateWithBestAdapter(
  req: MultiProviderRequest
): Promise<MultiProviderResponse> {
  const model = (req.preferredModelId || 'gemini-4-hydrogen').toLowerCase();
  const readiness = getProviderReadiness();

  // 1. Anthropic Claude Messages API
  if (model.includes('claude') && readiness.anthropic) {
    const apiModel = model.includes('sonnet') ? 'claude-sonnet-4-20250514' : 'claude-3-7-sonnet-latest';
    const res = await fetch('https://api.anthropic.com/v1/messages', {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        'x-api-key': process.env.ANTHROPIC_API_KEY!,
        'anthropic-version': '2023-06-01',
      },
      body: JSON.stringify({
        model: apiModel,
        max_tokens: 4096,
        system: req.systemInstruction,
        messages: [{ role: 'user', content: req.prompt }],
      }),
      signal: AbortSignal.timeout(45_000),
    });
    if (!res.ok) {
      throw new Error(`Anthropic API returned ${res.status}`);
    }
    const json = (await res.json()) as { content?: Array<{ text?: string }> };
    const text = json.content?.map((c) => c.text ?? '').join('\n').trim() ?? '';
    return { text, providerUsed: 'Anthropic', modelUsed: apiModel };
  }

  // 2. OpenAI Chat Completions API
  if ((model.includes('gpt') || model.includes('codex')) && readiness.openai) {
    const apiModel = 'gpt-4o';
    const res = await fetch('https://api.openai.com/v1/chat/completions', {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        Authorization: `Bearer ${process.env.OPENAI_API_KEY!}`,
      },
      body: JSON.stringify({
        model: apiModel,
        response_format: req.jsonMode ? { type: 'json_object' } : undefined,
        messages: [
          { role: 'system', content: req.systemInstruction },
          { role: 'user', content: req.prompt },
        ],
      }),
      signal: AbortSignal.timeout(45_000),
    });
    if (!res.ok) {
      throw new Error(`OpenAI API returned ${res.status}`);
    }
    const json = (await res.json()) as { choices?: Array<{ message?: { content?: string } }> };
    return {
      text: (json.choices?.[0]?.message?.content ?? '').trim(),
      providerUsed: 'OpenAI',
      modelUsed: apiModel,
    };
  }

  // 3. DeepSeek OpenAI-Compatible API
  if (model.includes('deepseek') && readiness.deepseek) {
    const apiModel = model.includes('r1') ? 'deepseek-reasoner' : 'deepseek-chat';
    const res = await fetch('https://api.deepseek.com/v1/chat/completions', {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        Authorization: `Bearer ${process.env.DEEPSEEK_API_KEY!}`,
      },
      body: JSON.stringify({
        model: apiModel,
        messages: [
          { role: 'system', content: req.systemInstruction },
          { role: 'user', content: req.prompt },
        ],
      }),
      signal: AbortSignal.timeout(45_000),
    });
    if (!res.ok) {
      throw new Error(`DeepSeek API returned ${res.status}`);
    }
    const json = (await res.json()) as { choices?: Array<{ message?: { content?: string } }> };
    return {
      text: (json.choices?.[0]?.message?.content ?? '').trim(),
      providerUsed: 'DeepSeek',
      modelUsed: apiModel,
    };
  }

  // 4. Qwen DashScope OpenAI-Compatible API
  if (model.includes('qwen') && readiness.qwen) {
    const apiModel = 'qwen-coder-plus';
    const res = await fetch(
      'https://dashscope-intl.aliyuncs.com/compatible-mode/v1/chat/completions',
      {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
          Authorization: `Bearer ${process.env.QWEN_API_KEY!}`,
        },
        body: JSON.stringify({
          model: apiModel,
          messages: [
            { role: 'system', content: req.systemInstruction },
            { role: 'user', content: req.prompt },
          ],
        }),
        signal: AbortSignal.timeout(45_000),
      }
    );
    if (!res.ok) {
      throw new Error(`Qwen API returned ${res.status}`);
    }
    const json = (await res.json()) as { choices?: Array<{ message?: { content?: string } }> };
    return {
      text: (json.choices?.[0]?.message?.content ?? '').trim(),
      providerUsed: 'Qwen',
      modelUsed: apiModel,
    };
  }

  // 5. Local Ollama
  if (model.includes('ollama') && readiness.ollama) {
    const base = process.env.OLLAMA_BASE_URL!.replace(/\/+$/, '');
    const apiModel = 'qwen2.5-coder:14b';
    const res = await fetch(`${base}/api/chat`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        model: apiModel,
        stream: false,
        messages: [
          { role: 'system', content: req.systemInstruction },
          { role: 'user', content: req.prompt },
        ],
      }),
      signal: AbortSignal.timeout(45_000),
    });
    if (!res.ok) {
      throw new Error(`Ollama returned ${res.status}`);
    }
    const json = (await res.json()) as { message?: { content?: string } };
    return {
      text: (json.message?.content ?? '').trim(),
      providerUsed: 'Local Ollama',
      modelUsed: apiModel,
    };
  }

  // 6. Primary / Fallback: Google Gemini (@google/genai)
  const ai = getGeminiClient();
  if (!ai) {
    throw new Error('No live LLM provider is configured. Set GEMINI_API_KEY in Settings > Secrets.');
  }
  const geminiModel = model.includes('flash-lite')
    ? 'gemini-3.1-flash-lite'
    : 'gemini-4-hydrogen';

  const response = await ai.models.generateContent({
    model: geminiModel,
    contents: req.prompt,
    config: {
      systemInstruction: req.systemInstruction,
      responseMimeType: req.jsonMode ? 'application/json' : undefined,
    },
  });

  const requestedExternal =
    model.includes('claude') ||
    model.includes('gpt') ||
    model.includes('deepseek') ||
    model.includes('qwen') ||
    model.includes('ollama');

  return {
    text: (response.text ?? '').trim(),
    providerUsed: 'Google Gemini',
    modelUsed: geminiModel,
    fallbackNote: requestedExternal
      ? `External provider key for "${req.preferredModelId}" is not configured on server; routed live to ${geminiModel}.`
      : undefined,
  };
}
