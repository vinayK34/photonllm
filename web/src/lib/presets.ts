// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

import type { GenericSpec, Protocol } from "../api";

export interface Preset {
  name: string;
  protocol: Protocol;
  url: string;
  keyEnv?: string;
  note?: string;
  local?: boolean;
}

// Model ids change often, so presets only set the endpoint; type the model yourself.
export const PRESETS: Preset[] = [
  { name: "photonllm mock (local)", protocol: "openai", url: "http://127.0.0.1:8089/v1", local: true, note: "Run `photonllm mock` first." },
  { name: "OpenAI", protocol: "openai", url: "https://api.openai.com/v1", keyEnv: "OPENAI_API_KEY" },
  { name: "Anthropic", protocol: "anthropic", url: "https://api.anthropic.com", keyEnv: "ANTHROPIC_API_KEY" },
  { name: "Google Gemini", protocol: "gemini", url: "https://generativelanguage.googleapis.com/v1beta", keyEnv: "GEMINI_API_KEY" },
  { name: "Groq", protocol: "openai", url: "https://api.groq.com/openai/v1", keyEnv: "GROQ_API_KEY" },
  { name: "Together AI", protocol: "openai", url: "https://api.together.xyz/v1", keyEnv: "TOGETHER_API_KEY" },
  { name: "Fireworks AI", protocol: "openai", url: "https://api.fireworks.ai/inference/v1", keyEnv: "FIREWORKS_API_KEY" },
  { name: "OpenRouter", protocol: "openai", url: "https://openrouter.ai/api/v1", keyEnv: "OPENROUTER_API_KEY" },
  { name: "Mistral", protocol: "openai", url: "https://api.mistral.ai/v1", keyEnv: "MISTRAL_API_KEY" },
  { name: "DeepSeek", protocol: "openai", url: "https://api.deepseek.com/v1", keyEnv: "DEEPSEEK_API_KEY" },
  { name: "vLLM / SGLang (local)", protocol: "openai", url: "http://localhost:8000/v1", local: true, note: "Add extra body {\"ignore_eos\": true} for fixed output lengths." },
  { name: "Ollama (local)", protocol: "openai", url: "http://localhost:11434/v1", local: true },
  { name: "LM Studio (local)", protocol: "openai", url: "http://localhost:1234/v1", local: true },
  { name: "llama.cpp / TGI (local)", protocol: "openai", url: "http://localhost:8080/v1", local: true },
  { name: "Custom agent / HTTP endpoint", protocol: "generic", url: "http://localhost:3000/chat", local: true, note: "Describe the request body and response fields below." },
];

export const GENERIC_TEMPLATES: Record<string, GenericSpec> = {
  "OpenAI-style SSE stream": {
    method: "POST",
    body: { model: "{{model}}", messages: "{{messages}}", max_tokens: "{{max_tokens}}", stream: true },
    framing: "sse",
    content: "/choices/0/delta/content",
    reasoning: "/choices/0/delta/reasoning_content",
    tool_call: "/choices/0/delta/tool_calls/0/id",
    done_data: "[DONE]",
    error: "/error",
    usage: { input: "/usage/prompt_tokens", output: "/usage/completion_tokens" },
  },
  "Agent SSE events (type + delta)": {
    method: "POST",
    body: { input: "{{prompt}}", session_id: "{{request_id}}", stream: true },
    framing: "sse",
    event_type: "/type",
    content: "/delta",
    tool_call_events: ["tool_call", "tool_start"],
    step_events: ["step", "agent_step", "thought"],
    done_events: ["done", "end", "final"],
    error: "/error",
    usage: { input: "/usage/input_tokens", output: "/usage/output_tokens" },
  },
  "NDJSON stream": {
    method: "POST",
    body: { prompt: "{{prompt}}", stream: true },
    framing: "ndjson",
    content: "/response",
    done_events: [],
    error: "/error",
    usage: { input: "/prompt_eval_count", output: "/eval_count" },
  },
  "Plain JSON (non-streaming)": {
    method: "POST",
    body: { message: "{{prompt}}" },
    framing: "whole",
    content: "/answer",
    error: "/error",
    usage: {},
  },
};
