function preferredVersion(row, dep) {
  return (
    row.latest ||
    dep?.version ||
    (atRoot() && dep?.req?.match(/^=?\d+\.\d+\.\d+$/)
      ? dep.req.replace(/^=/, "")
      : row.version)
  );
}
const versionButton = $("version");
const versionList = $("versionList");
let activeVersion = -1;
let versionPrefix = "",
  lastVersionKey = 0;

function versionLabel(node, version, publishedAt) {
  const number = document.createElement("span");
  number.textContent = version;
  node.replaceChildren(number);
  const time = Date.parse(publishedAt);
  if (Number.isFinite(time)) {
    const date = document.createElement("span");
    date.className = "versionDate";
    date.textContent = "(" + new Date(time).toISOString().slice(0, 10) + ")";
    node.append(date);
  }
  node.title = version;
}

function setVersion(value) {
  versionButton.value = value;
  const entry = versions.find((v) => v.version === value);
  versionLabel(versionButton, value, entry?.publishedAt);
  versions.forEach((v, i) => {
    versionList.children[i].setAttribute(
      "aria-selected",
      String(v.version === value),
    );
  });
}

function showVersions(info, preferred) {
  const installed = installedVersions(selection);
  versions = info.versions.filter(
    (v) => !v.excluded || installed.has(v.version),
  );
  versionList.replaceChildren(
    ...versions.map(({ version, publishedAt }, i) => {
      const option = document.createElement("div");
      option.id = "version-" + i;
      option.setAttribute("role", "option");
      versionLabel(option, version, publishedAt);
      option.onclick = () => {
        versionList.hidePopover();
        versionButton.focus({ preventScroll: true });
        if (version !== versionButton.value) {
          setVersion(version);
          features(true);
        }
      };
      return option;
    }),
  );
  const previous = versionButton.value;
  setVersion(
    versions.find((v) => v.version === preferred)?.version ??
      versions.find((v) => v.version === previous)?.version ??
      versions[0]?.version ??
      "",
  );
}

function highlightVersion(index) {
  const old = versionList.children[activeVersion];
  if (old) delete old.dataset.active;
  activeVersion = index;
  const option = versionList.children[index];
  if (!option) {
    versionButton.removeAttribute("aria-activedescendant");
    return;
  }
  option.dataset.active = "true";
  versionButton.setAttribute("aria-activedescendant", option.id);
  option.scrollIntoView({ block: "nearest" });
}

function placeVersions() {
  const rect = versionButton.getBoundingClientRect();
  const below = innerHeight - rect.bottom - 8;
  const above = rect.top - 8;
  const up =
    below < Math.min(220, versionList.scrollHeight + 2) && above > below;
  versionList.style.minWidth = rect.width + "px";
  versionList.style.maxHeight =
    Math.min(280, Math.max(0, up ? above : below)) + "px";
  versionList.style.left =
    Math.max(4, rect.right - versionList.offsetWidth) + "px";
  versionList.style.top =
    (up ? rect.top - versionList.offsetHeight - 4 : rect.bottom + 4) + "px";
}

versionList.onbeforetoggle = (event) => {
  const open = event.newState === "open";
  versionButton.setAttribute("aria-expanded", String(open));
  if (open)
    activeVersion = versions.findIndex(
      (v) => v.version === versionButton.value,
    );
  else {
    versionPrefix = "";
    highlightVersion(-1);
  }
};
versionList.ontoggle = (event) => {
  if (event.newState !== "open") return;
  placeVersions();
  highlightVersion(activeVersion);
};
window.addEventListener?.("resize", () => {
  if (activeVersion >= 0) placeVersions();
});
versionButton.onkeydown = (event) => {
  const key = event.key;
  if (event.isComposing || versionButton.disabled) return;
  if (
    !event.ctrlKey &&
    !event.metaKey &&
    !event.altKey &&
    /^[a-z0-9.+-]$/i.test(key)
  ) {
    event.preventDefault();
    if (event.timeStamp - lastVersionKey > 800) versionPrefix = "";
    lastVersionKey = event.timeStamp;
    versionPrefix += key.toLowerCase();
    const match = versions.findIndex((v) =>
      v.version.toLowerCase().startsWith(versionPrefix),
    );
    if (match >= 0) {
      if (activeVersion < 0) versionList.showPopover();
      highlightVersion(match);
    } else versionPrefix = "";
    return;
  }
  versionPrefix = "";
  if (key === "Escape" || key === "Tab") {
    if (activeVersion >= 0) {
      if (key === "Escape") event.preventDefault();
      versionList.hidePopover();
    }
    return;
  }
  if (key === "Enter" || key === " ") {
    if (activeVersion < 0) return;
    event.preventDefault();
    versionList.children[activeVersion].click();
    return;
  }
  if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(key)) return;
  event.preventDefault();
  if (activeVersion < 0) versionList.showPopover();
  const last = versions.length - 1;
  const next = {
    ArrowDown: Math.min(last, activeVersion + 1),
    ArrowUp: Math.max(0, activeVersion - 1),
    Home: 0,
    End: last,
  };
  highlightVersion(next[key]);
};
