function parseReview({ files = {}, preview }) {
  const plan = { files: [], commands: preview };
  const remaining = new Set(Object.keys(files));
  if (!remaining.size) return plan;
  const lines = preview.split("\n");
  let file, oldLine, newLine;
  plan.commands = "";
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (line.startsWith("$ cargo ")) {
      plan.commands = lines.slice(i).join("\n");
      break;
    }
    if (!line) continue;
    if (line.startsWith("--- ") && lines[i + 1] === "+++ " + line.slice(4)) {
      const path = line.slice(4);
      if (!remaining.delete(path)) throw Error("Unknown or duplicate manifest");
      file = { path, member: files[path], added: 0, removed: 0, lines: [] };
      plan.files.push(file);
      i++;
      oldLine = newLine = undefined;
      continue;
    }
    const hunk = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(line);
    if (hunk && file) {
      oldLine = Number(hunk[1]);
      newLine = Number(hunk[2]);
      if (file.lines.length) file.lines.push({ type: "gap" });
      continue;
    }
    if (!file || oldLine === undefined || !" +-".includes(line[0]))
      throw Error("Unexpected diff format");
    const added = line[0] === "+",
      removed = line[0] === "-";
    if (added) file.added++;
    if (removed) file.removed++;
    file.lines.push({
      type: added ? "added" : removed ? "removed" : "context",
      old: added ? null : oldLine++,
      new: removed ? null : newLine++,
      text: line.slice(1).replace(/\r$/, ""),
    });
  }
  if (remaining.size || plan.files.some((f) => !f.lines.length))
    throw Error("Incomplete diff");
  return plan;
}

function tomlLine(text, state) {
  const tokens = [];
  let pos = 0;
  function add(kind, end) {
    tokens.push({ kind, text: text.slice(pos, end) });
    pos = end;
  }
  const first = text.search(/\S/);
  const word = /\s+|[^\s"'#=[\]{},]+|./uy;
  while (pos < text.length) {
    const ch = text[pos];
    if (state.quote || ch === '"' || ch === "'") {
      const delimiter =
        state.quote || (text.startsWith(ch.repeat(3), pos) ? ch.repeat(3) : ch);
      let i = state.quote ? pos : pos + delimiter.length;
      state.quote = delimiter.length === 3 ? delimiter : "";
      while (i < text.length) {
        if (delimiter[0] === '"' && text[i] === "\\") {
          i += 2;
        } else if (text.startsWith(delimiter, i)) {
          i += delimiter.length;
          if (delimiter.length === 3) {
            for (let n = 0; n < 2 && text[i] === delimiter[0]; n++) i++;
          }
          state.quote = "";
          break;
        } else i++;
      }
      add(
        delimiter.length === 1 && /^\s*[=.]/.test(text.slice(i))
          ? "key"
          : "string",
        i,
      );
    } else if (ch === "#") {
      add("comment", text.length);
    } else if (ch === "[" && pos === first && !state.depth) {
      const section =
        /^\[\[?(?:[^"'#\]\r\n]|"(?:\\.|[^"\\])*"|'[^']*')+\]\]?/.exec(
          text.slice(pos),
        );
      if (section) add("section", pos + section[0].length);
      else {
        state.depth++;
        add("", pos + 1);
      }
    } else {
      word.lastIndex = pos;
      const value = word.exec(text)[0];
      if (value === "[") state.depth++;
      if (value === "]") state.depth = Math.max(0, state.depth - 1);
      let kind = "";
      if (/^[\w.-]+$/u.test(value) && /^\s*=/.test(text.slice(word.lastIndex)))
        kind = "key";
      else if (/^(true|false)$/.test(value)) kind = "boolean";
      else if (/^[+-]?(?:\d|inf$|nan$)/.test(value)) kind = "number";
      add(kind, word.lastIndex);
    }
  }
  return tokens;
}

function highlightToml(lines) {
  let before, after;
  return lines.map(({ type, text }) => {
    if (!before || type === "gap") {
      before = { quote: "", depth: 0 };
      after = { ...before };
    }
    if (type === "gap") return [];
    if (type === "removed") return tomlLine(text, before);
    if (type === "context") {
      if (before.quote === after.quote && before.depth === after.depth) {
        const tokens = tomlLine(text, after);
        before = { ...after };
        return tokens;
      }
      tomlLine(text, before);
    }
    return tomlLine(text, after);
  });
}

function highlightCargo(output) {
  const tokens = [];
  function add(text, kind = "") {
    if (text) tokens.push({ text, kind });
  }
  function command(line, prefix, verb) {
    add(prefix, "command");
    let previous = verb;
    for (const word of line.slice(prefix.length).split(/(\s+)/)) {
      if (!word.trim()) {
        add(word);
        continue;
      }
      if (word.startsWith("-")) {
        add(word, "command");
      } else if (previous === "--precise") {
        add(word, "new");
      } else if (
        previous === "-p" ||
        previous === "add" ||
        previous === "remove"
      ) {
        const spec = /^(\S+#)?([\w-]+)(?:(@=?)([\w.+-]+))?$/.exec(word);
        if (spec) {
          const [, source, name, separator, version] = spec;
          add(source);
          add(name, "crate");
          add(separator);
          add(version, verb === "add" ? "new" : "old");
        } else add(word);
      } else add(word);
      previous = word;
    }
  }
  for (const line of output.split(/(\r?\n)/)) {
    const invocation = /^\$ cargo\s+(\S+)/.exec(line);
    if (invocation) {
      command(line, invocation[0], invocation[1]);
      continue;
    }
    const diagnostic = /^(\s*)(warning|error|note|help)(?:\[[^\]]+\])?:/.exec(
      line,
    );
    if (diagnostic) {
      add(diagnostic[1]);
      add(diagnostic[0].slice(diagnostic[1].length), diagnostic[2]);
      add(line.slice(diagnostic[0].length));
      continue;
    }
    const status =
      /^(\s*)(Updating|Downgrading|Adding|Removing|Locking|Downloading|Downloaded|Checking|Compiling|Finished)\b/.exec(
        line,
      );
    if (!status) {
      add(line);
      continue;
    }
    const [, indent, action] = status;
    add(indent);
    add(action, "status");
    const rest = line.slice(status[0].length);
    const change =
      /^(\s+)([\w-]+)(\s+)(v\d[\w.+-]*)(?:(\s+->\s+)(v\d[\w.+-]*))?/.exec(rest);
    if (!change) {
      add(rest);
      continue;
    }
    const [matched, space, name, gap, version, arrow, next] = change;
    add(space);
    add(name, "crate");
    add(gap);
    add(version, next || action === "Removing" ? "old" : "new");
    add(arrow);
    add(next, "new");
    add(rest.slice(matched.length));
  }
  return tokens;
}

function startReview(api) {
  const $ = (id) => document.getElementById(id);
  function element(tag, text, className) {
    const el = document.createElement(tag);
    el.textContent = text ?? "";
    if (className) el.className = className;
    return el;
  }
  function appendTokens(parent, language, tokens) {
    for (const { kind, text } of tokens)
      parent.append(kind ? element("span", text, language + "-" + kind) : text);
  }
  function counts(file) {
    const stats = element("span", "", "stats");
    if (file.added) stats.append(element("span", "+" + file.added, "added"));
    if (file.removed)
      stats.append(element("span", "−" + file.removed, "removed"));
    return stats;
  }
  function show(button, title) {
    for (const item of $("files").querySelectorAll("button"))
      item.setAttribute("aria-pressed", String(item === button));
    $("path").textContent = title;
    $("path").title = title;
    $("content").replaceChildren();
    $("content").scrollTop = 0;
    $("content").scrollLeft = 0;
  }
  function showFile(button, file) {
    show(button, file.path);
    const rows = element("div", "", "diff");
    const highlighted = highlightToml(file.lines);
    for (const [index, line] of file.lines.entries()) {
      if (line.type === "gap") {
        rows.append(element("div", "⋯", "gap"));
        continue;
      }
      const row = element("div", "", "line " + line.type);
      const gutter = element("div", "", "gutter");
      gutter.append(
        element("span", line.old, "number"),
        element("span", line.new, "number"),
        element(
          "span",
          line.type === "added" ? "+" : line.type === "removed" ? "−" : "",
          "sign",
        ),
      );
      const code = element("code", "");
      appendTokens(code, "toml", highlighted[index]);
      row.append(gutter, code);
      rows.append(row);
    }
    $("content").append(rows);
  }
  function render(data) {
    const { files, commands } = parseReview(data);
    $("title").textContent = data.title || "Review dependency changes";
    $("summary").textContent =
      data.summary ||
      (data.inheritors?.length
        ? "Shared by " + data.inheritors.join(", ") + "."
        : "Review the Cargo dry run before applying changes.");
    $("count").textContent = "Changed files · " + files.length;
    $("files").hidden = !files.length;
    $("paths").replaceChildren();
    for (const file of files) {
      const button = element("button");
      const label = element(
        "span",
        file.member || (file.path === "Cargo.toml" ? "Workspace" : file.path),
        "label",
      );
      button.title = file.path;
      button.append(label, counts(file));
      button.onclick = () => showFile(button, file);
      $("paths").append(button);
    }
    $("command").hidden = !commands;
    $("command").onclick = () => {
      show(
        $("command"),
        files.length ? "After applying manifest changes" : "Cargo dry run",
      );
      const pre = element("pre", "");
      appendTokens(pre, "cargo", highlightCargo(commands));
      $("content").append(pre);
    };
    if (files.length) $("paths").firstElementChild.click();
    else $("command").click();
    const apply = $("apply");
    apply.textContent = data.confirmation || "Apply changes";
    apply.dataset.removal = String(!!data.confirmation);
    apply.onclick = () => {
      apply.disabled = true;
      api.postMessage("review:apply:" + data.token);
    };
    apply.disabled = false;
  }
  $("cancel").onclick = () => api.dialog.close();
  api.onMessage((message) => {
    if (message === "review:close") return api.dialog.close();
    if (!message.startsWith("review:data:")) return;
    try {
      render(JSON.parse(message.slice("review:data:".length)));
    } catch {
      $("apply").disabled = true;
      $("title").textContent = "Preview unavailable";
      $("summary").textContent = "Cancel and preview the changes again.";
    }
  });
  api.postMessage("review:ready");
}
if (window.openidea) startReview(window.openidea);
