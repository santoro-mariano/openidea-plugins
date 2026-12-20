let connected = "",
  busy = false,
  selected;
let profiles = {};
const serialProviders = ["esp", "arduino", "platformio"];
function configure() {
  const id = $("provider").value;
  const profile = profiles[id];
  const serial = serialProviders.includes(id);
  $("targetLabel").textContent =
    { arduino: "Sketch", platformio: "Environment", dfu: "DFU image" }[id] ||
    "Firmware";
  $("boardLabel").textContent = serial
    ? "Upload port"
    : id === "pico"
      ? "BOOTSEL device"
      : "USB device";
  $("setup").hidden = !profile?.missing;
  $("setup").textContent = profile?.missing
    ? "Install " +
      profile.missing +
      " on the project machine, add it to PATH and refresh."
    : "";
  const choices = profile?.targets || [];
  $("target").value = "";
  options(
    $("target"),
    choices.map((name) => [name, name]),
    choices.length ? "Choose a target" : "No matching target",
  );
  if (choices.length === 1) $("target").value = choices[0];
  const devices = Object.entries(profile?.devices || {}).map(([key, label]) => [
    key,
    serial ? label.split(" · ").slice(0, 2).join(" · ") : label,
  ]);
  $("board").value = "";
  options(
    $("board"),
    devices,
    devices.length ? "Choose a device" : "No device detected",
  );
  $("optionLabel").hidden = $("option").hidden = !["arduino", "dfu"].includes(
    id,
  );
  $("optionLabel").textContent =
    id === "arduino" ? "Board ID (FQBN)" : "DFU alternate setting";
  $("option").placeholder = id === "arduino" ? "arduino:avr:uno" : "0–255";
  $("option").value = "";
  const guidance = {
    arduino: "Open a project with an .ino sketch.",
    platformio: "Add an environment to platformio.ini.",
    esp: "Open a Cargo project or add an .elf file.",
    pico: "Open a Cargo project or add an .elf or .uf2 file.",
    dfu: "Add a .dfu file to the project.",
  }[id];
  $("hint").textContent = profile
    ? choices.length
      ? profile.hint
      : guidance
    : "Select an upload tool or use the serial monitor independently.";
  state();
}
function state() {
  const id = $("provider").value,
    profile = profiles[id],
    option = $("option").value.trim();
  const valid =
    id === "arduino"
      ? /^[A-Za-z0-9_][A-Za-z0-9_.-]*(:[A-Za-z0-9_.-]+){2}$/.test(option)
      : id === "dfu"
        ? /^[0-9]{1,3}$/.test(option) && Number(option) <= 255
        : true;
  const setupRequired = $("helperSetup").hidden === false;
  $("provider").disabled = busy;
  $("target").disabled = busy || !profile?.targets.length;
  $("board").disabled = busy || !Object.keys(profile?.devices || {}).length;
  $("option").disabled = busy;
  $("flash").disabled =
    busy ||
    setupRequired ||
    !profile ||
    !!profile.missing ||
    !valid ||
    !$("board").value ||
    !$("target").value;
  $("connect").disabled = busy || setupRequired || !(connected || $("port").value);
  const action = connected ? "Disconnect" : "Connect";
  $("connect").title = action;
  $("connect").setAttribute("aria-label", action);
  $("baud").disabled = $("port").disabled = busy || setupRequired || !!connected;
  $("refresh").disabled = busy;
  $("installHelper").disabled = $("permissions").disabled = busy;
  $("send").disabled = busy || !connected;
  $("line").disabled = !connected;
  $("signal").classList.toggle("active", Boolean(connected));
  $("signal").textContent = connected ? "Connected" : "Offline";
  $("signal").title = connected || "";
}
function print(text) {
  const out = $("console");
  const follow = out.scrollHeight - out.scrollTop - out.clientHeight < 18;
  out.textContent = (out.textContent + text).slice(-120000);
  if (follow) out.scrollTop = out.scrollHeight;
}
function report(msg) {
  if (msg.busy) {
    busy = true;
    $("status").textContent =
      msg.busy === "flash" ? "Building and flashing…" : "Working…";
  }
  if (msg.done) {
    busy = false;
    $("status").textContent = $("helperSetup").hidden ? "Ready" : "Setup required";
  }
  if (
    msg.error?.includes("openidea-board-helper") ||
    msg.error?.startsWith("Helper stopped.") ||
    msg.helperPath ||
    msg.preview
  ) {
    connected = "";
    $("port").value = "";
    $("helperSetup").hidden = false;
    $("upload").hidden = true;
  }
  if (msg.helperPath) {
    $("helperIntro").hidden = $("installHelper").hidden = true;
    $("helperTitle").textContent = "Approve the installed helper";
    $("helperApproval").textContent =
      "In Permissions, select Choose executable… under process:openidea-board-helper. Paste this path, approve it, then refresh.";
    $("helperPath").value = msg.helperPath;
    $("helperPath").hidden = false;
    $("permissions").classList.toggle("primary", true);
  }
  if (msg.ports) {
    $("helperSetup").hidden = true;
    $("upload").hidden = false;
    options(
      $("port"),
      Object.entries(msg.ports).map(([path, id]) => [
        path,
        path + (id ? " · " + id : ""),
      ]),
      Object.keys(msg.ports).length ? "Choose port" : "No serial port detected",
    );
    options(
      $("baud"),
      msg.baud.map((b) => [String(b), b]),
    );
  }
  if (msg.preview || msg.profiles) {
    profiles = msg.preview || msg.profiles;
    options(
      $("provider"),
      Object.entries(profiles).map(([key, p]) => [
        key,
        p.label + " · " + p.tool,
      ]),
      "Choose a tool",
    );
    const matching = Object.entries(profiles).filter(
      ([, p]) => p.targets.length,
    );
    if (!$("provider").value && matching.length === 1)
      $("provider").value = matching[0][0];
    configure();
  }
  if ("connected" in msg) {
    connected = msg.connected;
    if (connected) print("Connected to " + connected + "\n");
  }
  if (msg.error) print("Error · " + msg.error + "\n");
  if (msg.serial || msg.log) print(msg.serial || msg.log);
  state();
}
$("installHelper").onclick = () => request("installHelper");
$("permissions").onclick = () => request("permissions");
$("helperPath").onclick = () => $("helperPath").select();
$("refresh").onclick = () => request("scan");
$("clear").onclick = () => ($("console").textContent = "");
for (const id of ["board", "port", "target"]) $(id).onchange = state;
$("connect").onclick = () =>
  connected
    ? request("disconnect")
    : request("connect", {
        port: $("port").value,
        baud: Number($("baud").value),
      });
$("send").onclick = () => {
  if (request("send", { text: $("line").value })) $("line").value = "";
};
$("line").onkeydown = (e) => {
  if (e.key === "Enter") $("send").click();
};
$("provider").onchange = configure;
$("option").oninput = state;
$("flash").onclick = () => {
  const provider = $("provider").value,
    board = $("board").value;
  const profile = profiles[provider];
  selected = {
    provider,
    board,
    target: $("target").value,
    option: $("option").value.trim(),
    identity: profile.devices[board],
  };
  $("summary").textContent = [
    profile.label + " · " + profile.tool,
    selected.target,
    $("board").selectedOptions[0].textContent,
    selected.option
      ? $("optionLabel").textContent + " · " + selected.option
      : "",
    connected ? "The serial monitor will pause." : "",
    "This replaces the current firmware.",
  ]
    .filter(Boolean)
    .join("\n");
  $("confirm").showModal();
};
$("cancel").onclick = () => $("confirm").close();
$("write").onclick = () => {
  $("confirm").close();
  request("flash", { ...selected, confirmed: true });
};
if (window.openidea) {
  connectPanel(report);
  request("scan");
}
