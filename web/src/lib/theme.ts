// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

// Chart color tokens: a colorblind-validated categorical palette with light and dark steps.
// Categorical slots are assigned in fixed order and follow the entity, never its rank.
import { useSyncExternalStore } from "react";

export type Mode = "light" | "dark";

export interface ChartTokens {
  mode: Mode;
  surface: string;
  textPrimary: string;
  textSecondary: string;
  grid: string;
  axis: string;
  series: string[];
  status: { good: string; warning: string; serious: string; critical: string };
}

const LIGHT: ChartTokens = {
  mode: "light",
  surface: "#ffffff",
  textPrimary: "#191919",
  textSecondary: "#666666",
  grid: "#ececec",
  axis: "#cfcfcf",
  series: ["#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac", "#008a17", "#6a4ce2", "#ec4647"],
  status: { good: "#0aac23", warning: "#fbb315", serious: "#f18a59", critical: "#dc3c3d" },
};

const DARK: ChartTokens = {
  mode: "dark",
  surface: "#141414",
  textPrimary: "#f2f2f2",
  textSecondary: "#9a9a9a",
  grid: "#262626",
  axis: "#3a3a3a",
  series: ["#338ced", "#e76624", "#00a888", "#d28e05", "#e24d8b", "#0aac23", "#9887ef", "#eb6263"],
  status: { good: "#0aac23", warning: "#fbb315", serious: "#f18a59", critical: "#dc3c3d" },
};

const listeners = new Set<() => void>();

export function getMode(): Mode {
  return document.documentElement.dataset.theme === "light" ? "light" : "dark";
}

export function setMode(m: Mode) {
  document.documentElement.dataset.theme = m;
  localStorage.setItem("photonllm-theme", m);
  listeners.forEach((l) => l());
}

export function initTheme() {
  // ?theme=light|dark wins (handy for shared links and screenshots), then the saved choice.
  const fromUrl = new URLSearchParams(location.search).get("theme");
  const saved = fromUrl ?? localStorage.getItem("photonllm-theme");
  if (saved === "light" || saved === "dark") document.documentElement.dataset.theme = saved;
}

export function useTokens(): ChartTokens {
  const mode = useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    getMode,
  );
  return mode === "light" ? LIGHT : DARK;
}
