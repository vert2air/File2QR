const { invoke } = window.__TAURI__.core;
const { getCurrentWebview } = window.__TAURI__.webview;

const $ = (id) => document.getElementById(id);
const radio = (name) => document.querySelector(`input[name="${name}"]:checked`).value;
const el = (tag, props = {}, ...children) => {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children);
  return node;
};

let tab = "encode";
let files = [];
const selected = new Set();

function showTab(name) {
  tab = name;
  for (const t of ["encode", "decode"]) {
    $(t).hidden = t !== name;
    $(`tab-${t}`).classList.toggle("active", t === name);
  }
}
$("tab-encode").onclick = () => showTab("encode");
$("tab-decode").onclick = () => showTab("decode");

// ── QRコード生成 ──
for (const r of document.querySelectorAll('input[name="mode"]')) {
  r.onchange = () => {
    $("file-input").hidden = radio("mode") !== "file";
    $("text-input").hidden = radio("mode") !== "text";
    $("encode-error").textContent = "";
  };
}
for (const id of ["path", "text"]) {
  $(id).oninput = () => ($("encode-error").textContent = "");
}

invoke("ec_levels").then((levels) => {
  for (const l of levels) {
    $("level").append(el("option", { value: l.label }, `${l.label} (最大 ${l.max_bytes} byte / QR)`));
  }
});

$("pick").onclick = async () => {
  const [path] = await invoke("pick_files", { multiple: false });
  if (path) {
    $("path").value = path;
    $("encode-error").textContent = "";
  }
};

$("generate").onclick = async () => {
  const isFile = radio("mode") === "file";
  $("encode-error").textContent = "";
  $("generate").disabled = true;
  try {
    await invoke("generate", {
      filePath: isFile ? $("path").value : null,
      text: isFile ? null : $("text").value,
      compress: $("compress").checked,
      ecLevel: $("level").value,
    });
  } catch (e) {
    $("encode-error").textContent = `❌ ${e}`;
  } finally {
    $("generate").disabled = false;
  }
};

// ── データ復元 ──
function outputDir() {
  const kind = radio("out");
  return kind === "custom" ? { kind, path: $("custom").value } : { kind };
}

function clearResult() {
  $("status").textContent = "";
  $("decode-error").textContent = "";
  $("open").hidden = true;
  $("texts").replaceChildren();
}

// 解析結果の hash -> ファイル名
let names = new Map();
let helpId = 0;

function updateRunButton() {
  $("run").disabled = selected.size === 0;
  updateNameHelp();
}

async function updateNameHelp() {
  const id = ++helpId;
  const chosen = [...selected].filter((hash) => names.get(hash) != null).map((hash) => [hash, names.get(hash)]);
  const help = await invoke("name_help", { selected: chosen, options: options() });
  if (id !== helpId) return;
  $("unsafe-label").title = help.allow_unsafe_name;
  $("strip-label").title = help.strip_path;
  $("fallback-label").title = help.fallback_name;
}

function options() {
  return {
    overwrite: $("overwrite").checked,
    allowUnsafeName: $("allow-unsafe").checked,
    stripPath: $("strip-path").checked,
    fallbackName: $("fallback-name").checked,
  };
}
for (const id of ["allow-unsafe", "strip-path", "fallback-name"]) {
  $(id).onchange = updateNameHelp;
}

let analysisId = 0;
async function refresh() {
  clearResult();
  $("files").replaceChildren(...files.map((f, i) => {
    const remove = el("button", { onclick: () => { files.splice(i, 1); refresh(); } }, "✕");
    return el("li", {}, remove, ` ${f}`);
  }));
  if (files.length === 0) {
    $("files").append(el("li", { className: "muted" }, "（ファイルが追加されていません）"));
  }

  const id = ++analysisId;
  const { entries, errors } = await invoke("analyze", { files });
  if (id !== analysisId) return; // 後から実行した解析を優先する

  for (const hash of selected) {
    if (!entries.some((e) => e.hash === hash && e.complete)) selected.delete(hash);
  }
  names = new Map(entries.map((e) => [e.hash, e.filename]));
  $("entries").replaceChildren(...entries.map((e) => {
    const check = el("input", { type: "checkbox", disabled: !e.complete, checked: selected.has(e.hash) });
    check.onchange = () => {
      check.checked ? selected.add(e.hash) : selected.delete(e.hash);
      updateRunButton();
    };
    const compressed = e.compressed === null ? "--" : e.compressed ? "ON" : "OFF";
    const state = e.missing.length
      ? el("div", { className: "warn" }, `⚠ 不足フラグメント: ${e.missing.join(", ")}`)
      : e.complete
        ? el("div", { className: "ok" }, "✅ 全フラグメント揃っています")
        : el("div", { className: "warn" }, "⚠ 1番目のフラグメントが不足しています");
    return el("div", { className: "card" },
      el("label", {}, check, ` hash: ${e.hash}`),
      el("div", {}, `ファイル名: ${e.label ?? "(unknown)"}`),
      el("div", {}, `xz圧縮: ${compressed}`),
      state);
  }));
  if (entries.length === 0) {
    $("entries").append(el("div", { className: "muted" }, "（入力ファイルを指定するとここに解析結果が表示されます）"));
  }
  $("decode-error").textContent = errors.map((e) => `❌ ${e}`).join("\n");
  updateRunButton();
}

function addFiles(paths) {
  for (const p of paths) {
    if (p && !files.includes(p)) files.push(p);
  }
  refresh();
}

$("add").onclick = () => {
  addFiles([$("add-path").value]);
  $("add-path").value = "";
};
$("pick-many").onclick = async () => addFiles(await invoke("pick_files", { multiple: true }));

for (const r of document.querySelectorAll('input[name="out"]')) {
  r.onchange = () => {
    $("custom-row").hidden = radio("out") !== "custom";
    $("open").hidden = true;
  };
}
$("pick-folder").onclick = async () => {
  const dir = await invoke("pick_folder");
  if (dir) $("custom").value = dir;
};

$("run").onclick = async () => {
  clearResult();
  const args = { files: [...files], output: outputDir() };
  try {
    const { saved, changed, renamed, overwritten, texts, errors } = await invoke("decode", { ...args, hashes: [...selected], options: options() });
    const done = [];
    if (saved) done.push(`${saved}件のファイルを復元しました`);
    if (changed.length) done.push(`名前を変えて保存: ${changed.join(", ")}`);
    if (renamed.length) done.push(`同名のファイルがあるため別名で保存: ${renamed.join(", ")}`);
    if (overwritten.length) done.push(`上書き: ${overwritten.join(", ")}`);
    if (texts.length) done.push("テキストを復元しました");
    $("status").textContent = done.length ? `✅ ${done.join(" / ")}` : "";
    $("decode-error").textContent = errors.map((e) => `❌ ${e}`).join("\n");
    $("open").hidden = saved === 0;
    $("open").onclick = () => invoke("open_folder", args);
    $("texts").replaceChildren(...texts.map((t) =>
      el("div", {}, el("div", {}, "📝 復元されたテキスト:"), el("textarea", { readOnly: true, value: t }))));
  } catch (e) {
    $("decode-error").textContent = `❌ ${e}`;
  }
};

getCurrentWebview().onDragDropEvent(({ payload }) => {
  if (payload.type !== "drop" || payload.paths.length === 0) return;
  if (tab === "decode") {
    addFiles(payload.paths);
  } else {
    document.querySelector('input[name="mode"][value="file"]').click();
    $("path").value = payload.paths[0];
    $("encode-error").textContent = "";
  }
});

refresh();
