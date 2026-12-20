// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

import { Link, NavLink, Route, Routes } from "react-router-dom";
import { useQuery } from "@tanstack/react-query";
import { api } from "./api";
import { getMode, setMode, useTokens } from "./lib/theme";
import RunsPage from "./pages/Runs";
import TargetsPage from "./pages/Targets";
import NewRunPage from "./pages/NewRun";
import RunDetailPage from "./pages/RunDetail";
import ComparePage from "./pages/Compare";
import MetricsPage from "./pages/Metrics";
import AboutPage from "./pages/About";

const REPO = "https://github.com/vinayK34/photonllm";

function GitHubIcon() {
  return (
    <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden fill="currentColor">
      <path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8Z" />
    </svg>
  );
}

function Header() {
  const t = useTokens();
  return (
    <header className="topbar">
      <div className="topbar-inner">
        <Link to="/" className="brand" aria-label="photonllm home">
          <span className="brand-dot" aria-hidden /> photonllm
        </Link>
        <nav className="topnav" aria-label="Main">
          <NavLink to="/" end>
            Runs
          </NavLink>
          <NavLink to="/targets">Targets</NavLink>
          <NavLink to="/compare">Compare</NavLink>
          <NavLink to="/metrics">Metrics</NavLink>
          <NavLink to="/about">About</NavLink>
        </nav>
        <div className="topbar-actions">
          <a className="icon-btn" href={REPO} target="_blank" rel="noreferrer" aria-label="Source on GitHub" title="Source on GitHub">
            <GitHubIcon />
          </a>
          <button
            className="icon-btn"
            onClick={() => setMode(getMode() === "dark" ? "light" : "dark")}
            aria-label={t.mode === "dark" ? "Switch to light mode" : "Switch to dark mode"}
            title={t.mode === "dark" ? "Light mode" : "Dark mode"}
          >
            {t.mode === "dark" ? "☀" : "☾"}
          </button>
          <Link to="/new" className="btn primary">
            ▶ New benchmark
          </Link>
        </div>
      </div>
    </header>
  );
}

function Footer() {
  const about = useQuery({ queryKey: ["about"], queryFn: api.about, staleTime: Infinity });
  return (
    <footer className="site-foot">
      <div className="site-foot-inner">
        <span>
          <b>photonllm</b> {about.data ? `v${about.data.version}` : ""} · latency, throughput & cost benchmarks for LLM APIs and agents
        </span>
        <span className="foot-links">
          <Link to="/about">© 2026 Vinay Kumar</Link>
          <Link to="/about">Apache-2.0</Link>
          <a href={REPO} target="_blank" rel="noreferrer">
            Source
          </a>
          <Link to="/metrics">Metric guide</Link>
        </span>
      </div>
    </footer>
  );
}

export default function App() {
  return (
    <div className="app">
      <Header />
      <main className="container">
        <Routes>
          <Route path="/" element={<RunsPage />} />
          <Route path="/new" element={<NewRunPage />} />
          <Route path="/targets" element={<TargetsPage />} />
          <Route path="/runs/:id" element={<RunDetailPage />} />
          <Route path="/compare" element={<ComparePage />} />
          <Route path="/metrics" element={<MetricsPage />} />
          <Route path="/about" element={<AboutPage />} />
          <Route path="*" element={<div className="empty">Page not found.</div>} />
        </Routes>
      </main>
      <Footer />
    </div>
  );
}
