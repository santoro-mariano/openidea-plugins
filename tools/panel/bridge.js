const $ = (id) => document.getElementById(id);
let request;
function connectPanel(report) {
  let partial = "",
    busy = false,
    streaming = false,
    polling = false;
  function finish() {
    busy = false;
    report({ done: true });
  }
  function poll() {
    polling = false;
    if (busy || streaming) openidea.postMessage("poll");
  }
  request = (op, fields = {}) => {
    if (busy) return false;
    busy = true;
    report({ busy: op });
    openidea.postMessage(JSON.stringify({ op, ...fields }));
    return true;
  };
  openidea.onMessage((text) => {
    if (text.startsWith("?")) {
      const event = JSON.parse(text.slice(1));
      report({ error: event.error });
      if (event.done) finish();
      return;
    }
    if (!text.startsWith(">") && !text.startsWith("!")) return;
    if (text.startsWith("!")) {
      partial = "";
      streaming = false;
      report({ error: text.slice(1) });
      finish();
      return;
    }
    partial += text.slice(1);
    const lines = partial.split("\n");
    partial = lines.pop();
    for (const line of lines) {
      const event = JSON.parse(line);
      if ("connected" in event) streaming = Boolean(event.connected);
      if (event.done) finish();
      else report(event);
    }
    if ((busy || streaming) && !polling) {
      polling = true;
      setTimeout(poll, text.length > 8192 ? 5 : 100);
    }
  });
}

function options(select, entries, placeholder) {
  const value = select.value;
  select.replaceChildren();
  if (placeholder) select.add(new Option(placeholder, ""));
  for (const [key, label] of entries) select.add(new Option(label, key));
  if ([...select.options].some((o) => o.value === value)) select.value = value;
}
