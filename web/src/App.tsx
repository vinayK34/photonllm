// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

import { NavLink, Route, Routes } from "react-router-dom";
import { getMode, setMode, useTokens } from "./lib/theme";
import RunsPage from "./pages/Runs";
import TargetsPage from "./pages/Targets";
import NewRunPage from "./pages/NewRun";
import RunDetailPage from "./pages/RunDetail";
import ComparePage from "./pages/Compare";
import MetricsPage from "./pages/Metrics";
import AboutPage from "./pages/About";

export default function App() {
  const t = useTokens();
  return (
    <div className="layout">
      <nav className="nav" aria-label="Main">
        <div className="brand">
          <span className="brand-dot" aria-hidden /> photonllm
        </div>
        <NavLink to="/" end>
          Runs
        </NavLink>
        <NavLink to="/new">New benchmark</NavLink>
        <NavLink to="/targets">Targets</NavLink>
        <NavLink to="/compare">Compare</NavLink>
        <NavLink to="/metrics">Metric guide</NavLink>
        <NavLink to="/about">About</NavLink>
        <div className="spacer" />
        <button className="ghost small" onClick={() => setMode(getMode() === "dark" ? "light" : "dark")}>
          {t.mode === "dark" ? "☀ Light mode" : "☾ Dark mode"}
        </button>
        <footer className="nav-foot">
          <NavLink to="/about">© 2026 Vinay Kumar</NavLink>
          <span>Apache-2.0 ·{" "}
            <a href="https://github.com/vinayK34/photonllm" target="_blank" rel="noreferrer">
              source
            </a>
          </span>
        </footer>
      </nav>
      <main className="main">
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
    </div>
  );
}
