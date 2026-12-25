// A sample backend for the flows: it stands in for OpenIDEA and the plugin, so the
// shipped page runs in a plain browser. It is not part of the package.
(() => {
  const cbs = [];
  // The review is a frame of the panel here, not an app dialog.
  if (window.parent !== window) {
    window.openidea = { onMessage: (c) => cbs.push(c), postMessage: (m) => parent.postMessage(m, "*"), dialog: { close: () => parent.postMessage("dialog:close", "*") } };
    addEventListener("keydown", (e) => { if (e.key === "Escape") parent.postMessage("dialog:close", "*"); });
    addEventListener("message", (e) => cbs.forEach((c) => c(e.data)));
    return;
  }
  const send = (t, ms = 5) => setTimeout(() => cbs.forEach((c) => c(t)), ms);
  const mem = ["app", "firmware", "protocol", "simulator"];
  const I = { anyhow: ["Flexible concrete Error type built on std::error::Error.", ["1.0.98"], ["default", "std", "backtrace"], ["std"], ["rust-patterns"], 390e6],
    "embassy-executor": ["async/await executor designed for embedded usage.", ["0.7.0"], ["arch-cortex-m", "executor-thread", "defmt"], [], ["embedded", "no-std"], 2.4e6],
    "embassy-rp": ["Embassy hardware abstraction layer for RP2040 and RP235x.", ["0.7.1", "0.6.0", "0.4.0"], ["rp235xa", "time-driver", "critical-section-impl", "defmt", "unstable-pac"], [], ["embedded", "no-std"], 9e5],
    heapless: ["Data structures that need no dynamic memory allocation.", ["0.8.0", "0.7.17"], ["serde", "defmt-03", "ufmt"], [], ["data-structures", "no-std"], 68e6],
    serde: ["Generic serialization and deserialization framework.", ["1.0.229", "1.0.219"], ["default", "std", "derive", "alloc", "rc"], ["std"], ["encoding", "no-std"], 560e6],
    tokio: ["An event-driven, non-blocking I/O platform for writing asynchronous applications.", ["1.46.0", "1.45.1", "1.44.2", "1.43.0"], ["full", "fs", "io-util", "macros", "net", "rt", "rt-multi-thread", "signal", "sync", "time", "tracing"], [], ["asynchronous", "network-programming"], 412e6],
    tracing: ["Application-level tracing for Rust.", ["0.1.41"], ["default", "attributes", "std", "log"], ["attributes", "std"], ["development-tools"], 340e6] };
  const popular = "syn rand bitflags hashbrown libc proc-macro2 quote itoa cfg-if regex memchr log once_cell autocfg ryu smallvec parking_lot indexmap either unicode-ident semver thiserror base64 bytes futures clap url chrono uuid lazy_static nom rayon crossbeam-utils num-traits time hyper http tower axum reqwest rustls socket2 mio slab pin-project ahash dashmap toml serde_json serde_yaml anstyle strsim textwrap heck itertools".split(" ");
  const ver = (n) => (I[n] ? I[n][1][0] : n.length % 3 ? "1." + n.length + ".2" : "0." + n.length + ".4");
  let S = { ws: { anyhow: { v: "1.0.98" }, "embassy-executor": { v: "0.7.0", f: ["arch-cortex-m"] }, "embassy-rp": { v: "0.4.0", f: ["rp235xa", "time-driver"] }, heapless: { v: "0.8.0" }, "lcd-panel": { v: "0.3.0", git: "https://github.com/example/lcd-panel" }, serde: { v: "1.0.219", f: ["derive"] }, tokio: { v: "1.43.0", f: ["macros", "net", "rt-multi-thread", "time"] }, tracing: { v: "0.1.41", own: "0.1.40" } },
    m: { app: { anyhow: 1, serde: 1, tokio: 1, tracing: 1, protocol: { v: "0.1.0", path: "../protocol" } }, firmware: { "embassy-executor": 1, "embassy-rp": 1, heapless: 1, "lcd-panel": 1, protocol: { v: "0.1.0", path: "../protocol" } }, protocol: { serde: 1, heapless: { v: "0.7.17", f: ["serde"] } }, simulator: { serde: 1, tokio: 1, tracing: 1 } } };
  let plan, seq = 0; const past = [];
  const copy = (x) => JSON.parse(JSON.stringify(x));
  const flags = (d) => ({ version: d.v, registry: !d.git && !d.path, git: !!d.git, features: d.f || [], defaults: true, optional: false, target: null });
  const req = (d) => (d.git ? "Git" : d.path ? "Local" : d.own || d.v.split(".").slice(0, d.v[0] === "0" ? 2 : 1).join("."));
  const workspace = () => {
    const deps = []; for (const m of mem) for (const [k, u] of Object.entries(S.m[m])) { const d = u === 1 ? S.ws[k] : u; deps.push({ name: k, key: k, member: m, kind: "normal", req: "^" + req(d), shared: u === 1, ...flags(d) }); }
    return { members: Object.fromEntries(mem.map((m) => [m, "crates/" + m + "/Cargo.toml"])), hasWorkspace: true, resolved: true, deps,
      workspaceDeps: Object.entries(S.ws).map(([k, d]) => ({ key: k, name: k, shared: true, req: req(d), ...flags(d), inheritors: mem.filter((m) => S.m[m][k] === 1), protected: Object.fromEntries(mem.filter((m) => S.m[m][k] && S.m[m][k] !== 1).map((m) => [m, "Direct"])) })),
      transitive: [["mio", "1.0.3", "tokio"], ["serde_derive", "1.0.219", "serde"], ["critical-section", "1.2.0", "heapless"]].map(([name, version, parent]) => ({ name, version, parent, registry: true, git: false, members: mem })),
      workspaceVersions: Object.fromEntries(Object.entries(S.ws).map(([k, d]) => [k, d.git ? null : req(d)])), authors: {}, audit: { "tokio@1.43.0": ["RUSTSEC-2025-0023 · Broadcast channel calls clone in parallel"] }, cooldown: "", canUndo: past.length > 0 };
  };
  const spec = (k, u) => (u === 1 ? k + ".workspace = true" : k + " = " + (u.git || u.path ? "{ " + (u.git ? 'git = "' + u.git + '"' : 'path = "' + u.path + '"') + (u.ref?.[0] ? ", " + u.ref[0] + ' = "' + u.ref[1] + '"' : "") + " }" : u.f?.length ? '{ version = "' + req(u) + '", features = [' + u.f.map((x) => '"' + x + '"').join(", ") + "] }" : '"' + req(u) + '"'));
  const diff = (a, b) => {
    let text = ""; const files = {};
    const one = (path, head, x, y) => { const L = []; for (const k of [...new Set([...Object.keys(x), ...Object.keys(y)])].sort()) { const p = x[k] && spec(k, x[k]), q = y[k] && spec(k, y[k]); if (p !== q) { if (p) L.push("-" + p); if (q) L.push("+" + q); } } if (!L.length) return; files[path] = path === "Cargo.toml" ? "" : path.split("/")[1]; text += "--- " + path + "\n+++ " + path + "\n@@ -8,3 +8,3 @@\n " + head + "\n" + L.join("\n") + "\n"; };
    one("Cargo.toml", "[workspace.dependencies]", a.ws, b.ws); for (const m of mem) one("crates/" + m + "/Cargo.toml", "[dependencies]", a.m[m], b.m[m]);
    return { files, text };
  };
  const change = (r) => {
    const n = copy(S), k = r.key || r.name, d = n.ws[k], root = r.destination === "root", f = r.features || [];
    if (r.action === "remove") { if (root) { delete n.ws[k]; for (const m of mem) if (n.m[m][k] === 1) delete n.m[m][k]; } else for (const m of r.members) delete n.m[m][k]; }
    else if (r.action === "updateAll") for (const s of r.specs) { const x = s.slice(0, s.lastIndexOf("@")); const v = best(x, n.ws[x]?.v); if (n.ws[x] && v) n.ws[x].v = v; }
    else if (r.action === "membership") for (const [m, on] of Object.entries(r.changes)) { if (on) n.m[m][k] = 1; else delete n.m[m][k]; }
    else if (r.action === "workspace" || (r.action === "add" && r.destination === "workspace")) { n.ws[k] ||= { v: r.version, f }; for (const m of r.members) n.m[m][k] = 1; }
    else if (root) { if (d) d.v = r.version; else n.ws[k] = { v: r.version, f }; }
    else for (const m of r.members) { if (n.m[m][k] === 1) { if (r.version) d.v = r.version; else d.f = [...new Set([...(d.f || []), ...f])]; } else n.m[m][k] = { v: r.version || n.m[m][k].v, own: r.version || n.m[m][k].own, f: [...new Set([...(n.m[m][k]?.f || []), ...f])] }; }
    return n;
  };
  const line = (v) => (v[0] === "0" ? v.split(".").slice(0, 2).join(".") : v.split(".")[0]);
  const best = (n, v) => v && I[n]?.[1].find((x) => line(x) === line(v) && x !== v && I[n][1].indexOf(x) < I[n][1].indexOf(v));
  const next = (n, v) => best(n, v) || (I[n] && I[n][1].indexOf(v) > 0 ? I[n][1][0] : "");
  const ops = {
    workspace, eligible: (r) => ({ eligible: { name: r.name, version: ver(r.name), stable: ver(r.name), newerThan: r.current, dates: Object.fromEntries(r.current.map((v) => [v, "2026-03-0" + ((v.length % 8) + 1)])) } }),
    updates: () => { const w = workspace(), rows = []; for (const d of [...w.deps, ...w.workspaceDeps.filter((x) => !x.inheritors.length)]) { const latest = d.registry && next(d.name, d.version); if (latest) rows.push({ ...d, latest, installedAt: "2026-0" + (d.name.length % 8 + 1) + "-05" }); } return { updates: rows }; },
    search: (r) => { const at = Number(r.cursor || 0), all = [...popular, ...Object.keys(I)].filter((n) => (!r.query || r.query.split(" ").every((t) => n.includes(t))) && (!r.categories?.length || (I[n] && r.categories.every((c) => I[n][4].includes(c))))); return { results: all.slice(at, at + 25).map((name) => ({ name, version: ver(name), description: I[name]?.[0] || "" })), nextCursor: at + 25 < all.length ? String(at + 25) : undefined }; },
    details: (r) => { const i = I[r.name] || ["", [ver(r.name)], ["default", "std"], ["std"], [], 21e6]; return { details: { name: r.name, description: i[0], docs: "https://docs.rs/" + r.name, homepage: "", repository: "https://github.com/example/" + r.name, categories: i[4], downloads: i[5], versions: i[1].map((version, n) => ({ version, publishedAt: new Date(Date.UTC(2026, 11 - n * 2, 9)).toISOString(), license: "MIT OR Apache-2.0", downloads: Math.round(i[5] / 40), features: i[2], defaults: i[3], publishedBy: "example" })) } }; },
    preview: (r) => {
      const old = S.ws[r.key || r.name]?.v;
      const quick = !["remove", "updateAll", "membership"].includes(r.action) && (!r.version || !old || line(old) === line(r.version)); // The plugin refuses a member change past a shared requirement.
      if (r.action === "update" && r.destination === "member" && r.version && line(old) !== line(r.version)) return { error: "Change this shared requirement in the workspace Cargo.toml.", sharedRequirement: true };
      if (window.FAIL) { window.FAIL = 0; throw Error("Cargo could not resolve the update."); } const n = change(r), d = diff(S, n); plan = { n, d }; const members = mem.filter((m) => S.m[m][r.name] === 1); return plan.review = { quick, moves: "", token: String(++seq), title: { remove: "Remove ", updateAll: "Update workspace lockfile", membership: "Change members for " }[r.action] === "Update workspace lockfile" ? "Update workspace lockfile" : ({ remove: "Remove ", membership: "Change members for " }[r.action] || "Update ") + r.name + (r.action === "remove" ? "?" : r.version ? " · " + r.version : ""), summary: r.action === "update" && r.destination === "root" ? "Update Cargo.lock for " + members.join(", ") : r.action === "remove" && r.destination === "root" ? "Removes the shared declaration and inherited uses in " + members.length + " members." : "", inheritors: r.action === "remove" && r.destination === "root" ? members : [], confirmation: r.action === "remove" && r.destination === "root" ? "Remove from workspace" : null, files: d.files, preview: d.text + "$ cargo tree --workspace --depth 0" }; },
    apply: () => { past.push(S); S = plan.n; return { diff: plan.d.text || "Cargo.lock updated", error: null, moves: "", undo: "" }; },
    undo: () => { if (past.length) S = past.pop(); return { diff: "Restored", undone: true }; }, cancel: () => { plan = null; return {}; },
  };
  let dialog;
  const close = () => { if (!dialog) return; dialog.remove(); dialog = null; send("review:closed"); };
  addEventListener("message", ({ data }) => { if (typeof data !== "string") return; if (data === "dialog:close") return close(); if (!data.startsWith("review:")) return; if (data === "review:ready") return dialog?.contentWindow.postMessage("review:data:" + JSON.stringify(plan?.review ?? null), "*"); send(data); if (data.startsWith("review:apply:")) close(); });
  window.openidea = { onMessage: (c) => cbs.push(c), postMessage(m) {
    if (m === "review:open") {
      dialog = document.createElement("iframe");
      dialog.id = "dialogWindow";
      dialog.src = "review.html";
      dialog.style = "position:fixed;inset:0;margin:auto;width:96vw;height:96vh;z-index:9";
      return void document.body.append(dialog);
    }
    if (m[0] !== "{") return; const r = JSON.parse(m); window.LAST = r;
    let reply; try { reply = ops[r.op](r); } catch (error) { return send("!" + error.message, 15); }
    send(">" + JSON.stringify(reply) + "\n" + '{"done":true}\n', r.op === "search" ? 120 : 15);
  } };
})();
