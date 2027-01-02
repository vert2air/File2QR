const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const { getCurrentWindow } = window.__TAURI__.window;

const $ = (id) => document.getElementById(id);
const view = { rows: 2, cols: 3, scale: 2, page: 0 };
let info = null;
let cache = new Map(); // "番号:実効倍率" -> Promise<blob URL>

// 実効倍率 = ベース倍率 × DPIスケーリング (四捨五入)
const effectiveScale = () => Math.max(1, Math.round(view.scale * window.devicePixelRatio));
const perPage = () => view.rows * view.cols;
const totalPages = () => Math.max(1, Math.ceil(info.total / perPage()));

function image(index, scale) {
  const key = `${index}:${scale}`;
  if (!cache.has(key)) {
    const url = invoke("qr_image", { index, scale }).then((png) =>
      URL.createObjectURL(new Blob([new Uint8Array(png)], { type: "image/png" })));
    cache.set(key, url);
  }
  return cache.get(key);
}

// blob URL は明示的に解放するまでメモリに残る
function clearCache() {
  for (const url of cache.values()) url.then(URL.revokeObjectURL, () => {});
  cache = new Map();
}

// 表示していないページの分も裏で生成しておく
let prefetchId = 0;
async function prefetch() {
  const id = ++prefetchId;
  const scale = effectiveScale();
  for (let i = 0; i < info.total && id === prefetchId; i++) {
    await image(i, scale).catch(() => {});
  }
}

function render() {
  view.page = Math.min(view.page, totalPages() - 1);
  $("title").textContent = `QRコード表示  ページ ${view.page + 1}/${totalPages()} (全${info.total}枚)`;
  for (const key of ["rows", "cols"]) $(key).textContent = view[key];
  $("scale").textContent = `${view.scale}x`;
  $("prev").disabled = view.page === 0;
  $("next").disabled = view.page + 1 >= totalPages();

  const scale = effectiveScale();
  const start = view.page * perPage();
  const cells = [];
  for (let i = start; i < Math.min(start + perPage(), info.total); i++) {
    const figure = document.createElement("figure");
    const img = document.createElement("img");
    const caption = document.createElement("figcaption");
    caption.textContent = `${i + 1} / ${info.total}`;
    // 画像の 1px を画面の物理 1px に合わせ、ドットを均一な正方形にする
    img.onload = () => (img.style.width = `${img.naturalWidth / window.devicePixelRatio}px`);
    image(i, scale).then(
      (url) => (img.src = url),
      (e) => ($("error").textContent = `❌ ${e}`),
    );
    figure.append(img, caption);
    cells.push(figure);
  }
  $("grid").style.gridTemplateColumns = `repeat(${view.cols}, max-content)`;
  $("grid").replaceChildren(...cells);
}

// 新しい生成結果を読み込む (行数・列数・拡大率は保つ)
async function load(first = false) {
  info = await invoke("qr_info");
  if (first) view.scale = info.default_scale;
  view.page = 0;
  clearCache();
  $("error").textContent = "";
  render();
  prefetch();
}

function turn(step) {
  const page = view.page + step;
  if (info && page >= 0 && page < totalPages()) {
    view.page = page;
    render();
  }
}

async function toggleFullscreen() {
  const win = getCurrentWindow();
  await win.setFullscreen(!(await win.isFullscreen()));
}

$("prev").onclick = () => turn(-1);
$("next").onclick = () => turn(1);
$("close").onclick = () => getCurrentWindow().close();
$("full").onclick = toggleFullscreen;

for (const button of document.querySelectorAll("button[data-key]")) {
  button.onclick = () => {
    const { key, step } = button.dataset;
    const max = key === "scale" ? 8 : 20;
    view[key] = Math.min(max, Math.max(1, view[key] + Number(step)));
    render();
    if (key === "scale") prefetch();
  };
}

window.addEventListener("keydown", (e) => {
  const step = { ArrowLeft: -1, ArrowRight: 1, " ": 1 }[e.key];
  if (step) {
    e.preventDefault(); // フォーカス中のボタンが押されないようにする
    turn(step);
  } else if (e.key === "F11") {
    e.preventDefault();
    toggleFullscreen();
  }
});
window.addEventListener("keyup", (e) => e.key === " " && e.preventDefault());

// 別の DPI のモニターへ移動したら描き直す
function watchDpi() {
  matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`).addEventListener("change", () => {
    if (info) {
      render();
      prefetch();
    }
    watchDpi();
  }, { once: true });
}

listen("qr-updated", () => load());
watchDpi();
load(true).catch((e) => ($("error").textContent = `❌ ${e}`));
