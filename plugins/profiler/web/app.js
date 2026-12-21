const $ = (id) => document.getElementById(id);
const canvas = $("graph");
const ctx = canvas.getContext("2d");
let historyData = historyBuffer(),
  frozen,
  cursor,
  partial = "",
  busy = false;
let polling = false,
  lastStatus = "",
  pending = "";
const memory = (kb) => (kb / 1024).toFixed(1) + " MiB";
const clock = (ms) => (ms / 1000).toFixed(1) + " s";

function render() {
  const seconds = Number($("range").value) || 60;
  const rows = frozen || historyData.window(seconds);
  const [start, end] = timeline(rows.at(-1)?.ms || 0, seconds);
  const time = start + (cursor ?? 1) * (end - start);
  const point =
    cursor == null
      ? rows.at(-1)
      : rows.reduce(
          (a, b) =>
            !a || Math.abs(b.ms - time) < Math.abs(a.ms - time) ? b : a,
          null,
        );
  $("rss").textContent = point ? memory(point.rss) : "—";
  $("cpu").textContent = point?.cpu == null ? "—" : point.cpu.toFixed(1) + "%";
  $("threads").textContent = point ? String(point.threads) : "—";
  $("peak").textContent = "Peak " + (point ? memory(historyData.peak) : "—");
  $("elapsed").textContent = point ? clock(point.ms) : "";
  $("empty").hidden = Boolean(point);
  $("freeze").disabled = !point;
  if (!ctx) return;
  const w = canvas.clientWidth,
    h = canvas.clientHeight,
    dpr = window.devicePixelRatio || 1;
  if (w < 1 || h < 22) return;
  canvas.width = w * dpr;
  canvas.height = h * dpr;
  ctx.scale(dpr, dpr);
  const style = getComputedStyle(document.body);
  const band = (h - 21) / 3;
  const x = (row) => ((row.ms - start) / (end - start)) * w;
  ctx.font = "11px system-ui";
  ctx.fillStyle = getComputedStyle($("sampleRate")).color;
  const steps = Math.min(
    Math.floor((end - start) / 1000),
    Math.max(2, Math.floor(w / 105)),
  );
  for (let i = 0; i <= steps; i++) {
    const offset = (w * i) / steps;
    ctx.globalAlpha = 0.18;
    ctx.fillRect(offset, 0, 1, h - 21);
    ctx.globalAlpha = 1;
    ctx.textAlign = i === 0 ? "left" : i === steps ? "right" : "center";
    ctx.fillText(
      Math.round((start + ((end - start) * i) / steps) / 1000) + "s",
      i === 0 ? 4 : offset,
      h - 6,
    );
  }
  for (const [i, key] of ["rss", "cpu", "threads"].entries()) {
    const base = (i + 1) * band;
    ctx.globalAlpha = 0.16;
    ctx.fillRect(0, base - 1, w, 1);
    ctx.globalAlpha = 1;
    const values = rows.filter((r) => r[key] != null);
    if (!values.length) continue;
    const max = Math.max(key === "cpu" ? 100 : 1, ...values.map((r) => r[key]));
    const y = (row) => base - 5 - ((band - 14) * row[key]) / max;
    const color = getComputedStyle($(key)).color;
    ctx.beginPath();
    for (const r of values) ctx.lineTo(x(r), y(r));
    ctx.lineWidth = 1.6;
    ctx.strokeStyle = color;
    ctx.stroke();
    ctx.lineTo(x(values.at(-1)), base);
    ctx.lineTo(x(values[0]), base);
    const gradient = ctx.createLinearGradient(0, base - band, 0, base);
    gradient.addColorStop(0, color);
    gradient.addColorStop(1, "transparent");
    ctx.fillStyle = gradient;
    ctx.globalAlpha = 0.25;
    ctx.fill();
    ctx.globalAlpha = 1;
    if (point[key] != null) {
      ctx.beginPath();
      ctx.arc(x(point), y(point), 3, 0, 2 * Math.PI);
      ctx.fillStyle = color;
      ctx.fill();
    }
  }
  if (point && cursor != null) {
    ctx.fillStyle = style.color;
    ctx.globalAlpha = 0.5;
    ctx.fillRect(x(point), 0, 1, h - 21);
  }
}

function controls() {
  $("start").disabled = busy || !$("setup").hidden || !$("target").value;
  $("start").hidden = busy && pending === "profile";
  $("stop").hidden = !$("start").hidden;
  $("target").disabled = busy || !$("setup").hidden;
  $("refresh").disabled = $("install").disabled = $("permissions").disabled = busy;
  $("status").textContent = lastStatus;
}
function request(action) {
  if (busy) return;
  pending = action.split(" ")[0];
  busy = true;
  partial = "";
  $("error").hidden = true;
  $("stop").disabled = false;
  lastStatus =
    pending === "profile"
      ? "Building release binary…"
      : pending === "list"
        ? "Finding Cargo binaries…"
        : "Setup";
  controls();
  openidea.postMessage(action);
}
function freeze(rows) {
  frozen = rows;
  $("freeze").textContent = frozen ? "Resume chart" : "Pause chart";
  $("range").disabled = Boolean(frozen);
  render();
}
function eventReceived(e) {
  if (e.targets) {
    const previous = $("target").value;
    $("target").replaceChildren();
    for (const t of e.targets) $("target").add(new Option(t, t));
    if (e.targets.includes(previous)) $("target").value = previous;
    $("setup").hidden = true;
    lastStatus = e.targets.length
      ? "Ready"
      : "No binary targets in this Cargo project";
  }
  if (e.pid) {
    historyData = historyBuffer();
    cursor = null;
    freeze(null);
    lastStatus = "Recording · PID " + e.pid;
  }
  if (e.sample) {
    historyData.push(e.sample);
    if (!frozen) render();
  }
  if (e.exit != null)
    lastStatus = e.exit < 0 ? "Terminated" : "Exited · code " + e.exit;
  if (e.stopped) lastStatus = "Stopped";
  if (e.error) {
    lastStatus = "Error";
    $("error").textContent = e.error;
    $("error").hidden = false;
  }
}

function receive(text) {
  try {
    const msg = JSON.parse(text);
    if (msg.setup || msg.helperPath) {
      $("setup").hidden = false;
      lastStatus = "Setup required";
      if (msg.helperPath) {
        $("instructions").textContent =
          "Approve this path under process:openidea-rust-profiler in Permissions, revoke chmod, then refresh.";
        $("path").hidden = false;
        $("path").value = msg.helperPath;
        $("install").hidden = true;
      } else $("setup").title = msg.setup;
      busy = false;
    } else if (msg.cancelled) {
      lastStatus = "Cancelled";
      busy = false;
    } else if (msg.error) {
      eventReceived(msg);
      busy = false;
    } else {
      const lines = (partial + (msg.out || "")).split("\n");
      partial = lines.pop();
      for (const line of lines) if (line) eventReceived(JSON.parse(line));
      if (msg.stderr) eventReceived({ error: msg.stderr });
      if (msg.done) {
        busy = false;
        if (msg.status || partial)
          eventReceived({ error: "The profiler helper stopped unexpectedly." });
      }
    }
  } catch {
    lastStatus = "Invalid profiler response";
    busy = false;
  }
  controls();
  if (busy && !polling) {
    polling = true;
    setTimeout(() => {
      polling = false;
      if (busy) openidea.postMessage("poll");
    }, 125);
  }
}
$("start").onclick = () => request("profile " + $("target").value);
$("refresh").onclick = () => request("list");
$("stop").onclick = () => {
  $("stop").disabled = true;
  lastStatus = "Stopping…";
  controls();
  openidea.postMessage("stop");
};
$("permissions").onclick = () => request("permissions");
$("install").onclick = () => request("install");
$("path").onclick = () => $("path").select();
$("freeze").onclick = () =>
  freeze(frozen ? null : historyData.window(Number($("range").value)));
$("range").onchange = render;
canvas.onpointermove = (e) => {
  cursor = e.offsetX / canvas.clientWidth;
  render();
};
canvas.onpointerleave = () => {
  cursor = null;
  render();
};
new ResizeObserver(render).observe(canvas);
if (window.openidea) {
  openidea.onMessage(receive);
  request("list");
}
