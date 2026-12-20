// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

import { useQuery } from "@tanstack/react-query";
import { api } from "../api";
import { Card, ErrorBox } from "../components/ui";

export default function AboutPage() {
  const about = useQuery({ queryKey: ["about"], queryFn: api.about, staleTime: Infinity });
  const a = about.data;
  return (
    <>
      <div className="page-head">
        <div>
          <h1>About photonllm</h1>
          <div className="sub">Latency, throughput and cost benchmarking for LLM APIs and agents.</div>
        </div>
      </div>
      <ErrorBox error={about.error} />
      {a && (
        <>
          <Card>
            <dl className="kv">
              <dt>Version</dt>
              <dd>{a.version}</dd>
              <dt>Copyright</dt>
              <dd>{a.copyright}</dd>
              <dt>Author</dt>
              <dd>{a.authors}</dd>
              <dt>License</dt>
              <dd>
                <a href="https://www.apache.org/licenses/LICENSE-2.0" target="_blank" rel="noreferrer">
                  Apache License, Version 2.0
                </a>
              </dd>
              <dt>Source</dt>
              <dd>
                <a href={a.repository} target="_blank" rel="noreferrer">
                  {a.repository}
                </a>
              </dd>
            </dl>
          </Card>
          <Card title="Using or redistributing photonllm">
            <p className="muted" style={{ margin: "0 0 12px", lineHeight: 1.6 }}>
              You are free to use, modify and share photonllm, including commercially. If you redistribute it or a derived work,
              the license requires you to include the LICENSE, keep the NOTICE and all copyright notices (including this page and
              the attribution in the UI), and mark the files you changed. Derived works must not present themselves as the original
              project.
            </p>
            <pre className="code" style={{ whiteSpace: "pre-wrap" }}>{a.notice}</pre>
          </Card>
          <Card title="License text">
            <details>
              <summary className="muted">Show the full Apache License 2.0</summary>
              <pre className="code" style={{ whiteSpace: "pre-wrap", marginTop: 12 }}>{a.license_text}</pre>
            </details>
          </Card>
        </>
      )}
    </>
  );
}
