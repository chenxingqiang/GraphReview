use crate::ReviewReport;
use anyhow::Result;

pub fn render_html(report: &ReviewReport) -> Result<String> {
    let payload = serde_json::to_string(report)?.replace('<', "\\u003c");
    Ok(format!(
        r##"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>GraphReview report</title>
  <style>
    :root {{
      --bg: #0b1220;
      --panel: #121a2b;
      --text: #e8eefc;
      --muted: #93a0b8;
      --red: #ef4444;
      --amber: #f59e0b;
      --green: #22c55e;
      --line: #243049;
    }}
    * {{ box-sizing: border-box; }}
    body {{
      margin: 0;
      font-family: ui-sans-serif, system-ui, sans-serif;
      background: var(--bg);
      color: var(--text);
    }}
    header {{
      padding: 24px 32px;
      border-bottom: 1px solid var(--line);
    }}
    h1 {{ margin: 0 0 8px; font-size: 28px; }}
    .muted {{ color: var(--muted); }}
    main {{
      display: grid;
      grid-template-columns: 1.2fr 0.8fr;
      gap: 20px;
      padding: 20px 32px 40px;
    }}
    .card {{
      background: var(--panel);
      border: 1px solid var(--line);
      border-radius: 16px;
      padding: 16px;
    }}
    table {{ width: 100%; border-collapse: collapse; }}
    td, th {{ padding: 8px 6px; border-bottom: 1px solid var(--line); text-align: left; }}
    td.num, th.num {{ text-align: right; }}
    #graph {{
      width: 100%;
      height: 520px;
      background: #0e1626;
      border-radius: 12px;
    }}
    @media (max-width: 960px) {{
      #graph {{ height: 420px; }}
    }}
    .finding {{
      border: 1px solid var(--line);
      border-radius: 12px;
      padding: 12px;
      margin-bottom: 10px;
      cursor: pointer;
    }}
    .finding.verified {{ border-color: var(--red); }}
    .pill {{
      display: inline-block;
      padding: 2px 8px;
      border-radius: 999px;
      font-size: 12px;
      margin-right: 6px;
    }}
    .high {{ background: #7f1d1d; }}
    .ok {{ background: #14532d; }}
    @media (max-width: 960px) {{
      main {{ grid-template-columns: 1fr; }}
    }}
  </style>
</head>
<body>
  <header>
    <h1>GraphReview</h1>
    <div class="muted">See what your code changes actually affect.</div>
  </header>
  <main>
    <section class="card">
      <h2>Impact graph</h2>
      <canvas id="graph"></canvas>
      <div id="legend" class="muted" style="margin-top: 10px;"></div>
    </section>
    <section>
      <div class="card" style="margin-bottom: 20px;">
        <h2>Review dashboard</h2>
        <table id="metrics"></table>
      </div>
      <div class="card" style="margin-bottom: 20px;">
        <h2>Formal verification</h2>
        <div id="formal"></div>
      </div>
      <div class="card">
        <h2>Findings and evidence</h2>
        <div id="findings"></div>
      </div>
    </section>
  </main>
  <script>
    const report = {payload};
    const metrics = [
      ["Changed files", report.metrics.changed_files],
      ["Modified functions", report.metrics.modified_functions],
      ["Potentially affected functions", report.metrics.potentially_affected_functions],
      ["Selected tests", report.metrics.selected_tests],
      ["Passed", report.metrics.passed],
      ["Failed", report.metrics.failed],
      ["Candidate findings", report.metrics.candidate_findings],
      ["Verified regressions", report.metrics.verified_regressions],
      ["Formal checks", report.metrics.formal_checks],
      ["Formal counterexamples", report.metrics.formal_counterexamples],
      ["Formal proved", report.metrics.formal_proved],
      ["Review time", report.metrics.review_time_ms + " ms"]
    ];
    document.getElementById("metrics").innerHTML = metrics.map(([k,v]) =>
      `<tr><td>${{k}}</td><td class="num">${{v}}</td></tr>`
    ).join("");

    const formal = document.getElementById("formal");
    const checks = (report.formal && report.formal.checks) || [];
    formal.innerHTML = checks.map(check => `
      <article class="finding ${{check.status === "counterexample" ? "verified" : ""}}">
        <div><span class="pill ${{check.status === "counterexample" ? "high" : "ok"}}">${{check.status}}</span>
        <strong>${{check.id}}</strong> · ${{check.function}} · ${{check.property}}</div>
        <p>${{check.detail}}</p>
      </article>
    `).join("") || "<p class='muted'>No formal checks.</p>";

    const findings = document.getElementById("findings");
    findings.innerHTML = report.evidence.map(item => `
      <article class="finding ${{item.verified ? "verified" : ""}}">
        <div><span class="pill ${{item.verified ? "high" : "ok"}}">${{item.verified ? "verified" : "candidate"}}</span>
        <strong>${{item.finding_id}}</strong> · ${{item.title}}</div>
        <p class="muted">${{item.file}}:${{item.line}}</p>
        <p>Impact path: <code>${{(item.impact_path || []).join(" → ")}}</code></p>
        <p>${{item.conclusion}}</p>
      </article>
    `).join("") || "<p class='muted'>No findings.</p>";

    const canvas = document.getElementById("graph");
    const ctx = canvas.getContext("2d");
    const nodes = report.impact.nodes || [];
    const edges = report.impact.edges || [];
    function resize() {{
      canvas.width = canvas.clientWidth * devicePixelRatio;
      canvas.height = canvas.clientHeight * devicePixelRatio;
      ctx.setTransform(devicePixelRatio, 0, 0, devicePixelRatio, 0, 0);
      draw();
    }}
    function color(role) {{
      if (role === "modified") return "#ef4444";
      if (role === "test") return "#22c55e";
      if (role === "direct_caller" || role === "transitive_caller") return "#f59e0b";
      return "#64748b";
    }}
    function layout() {{
      const w = canvas.clientWidth, h = canvas.clientHeight;
      return nodes.map((node, i) => {{
        const angle = (Math.PI * 2 * i) / Math.max(nodes.length, 1) - Math.PI / 2;
        const radius = Math.min(w, h) * (w < 520 ? 0.28 : 0.34);
        return {{
          ...node,
          x: w / 2 + Math.cos(angle) * radius,
          y: h / 2 + Math.sin(angle) * radius
        }};
      }});
    }}
    function draw() {{
      const w = canvas.clientWidth, h = canvas.clientHeight;
      ctx.clearRect(0, 0, w, h);
      const placed = layout();
      const byId = Object.fromEntries(placed.map(n => [n.id, n]));
      ctx.strokeStyle = "#334155";
      ctx.lineWidth = 1.5;
      edges.forEach(edge => {{
        const from = byId[edge.from];
        const to = byId[edge.to];
        if (!from || !to) return;
        ctx.beginPath();
        ctx.moveTo(from.x, from.y);
        ctx.lineTo(to.x, to.y);
        ctx.stroke();
      }});
      placed.forEach(node => {{
        ctx.beginPath();
        ctx.fillStyle = color(node.role);
        ctx.arc(node.x, node.y, 16, 0, Math.PI * 2);
        ctx.fill();
        if (w >= 520) {{
          ctx.fillStyle = "#e8eefc";
          ctx.font = "12px ui-sans-serif, system-ui, sans-serif";
          const label = node.name;
          const width = ctx.measureText(label).width;
          ctx.fillText(label, node.x - width / 2, node.y + 30);
        }}
      }});
      document.getElementById("legend").textContent = placed.map(node => node.name).join(" · ");
    }}
    window.addEventListener("resize", resize);
    resize();
  </script>
</body>
</html>
"##
    ))
}
