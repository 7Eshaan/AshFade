// Main UI controller for the 100% client-side Kakusu WebAssembly demo (Sumi Dark & Washi Light).

const KIND_STYLES_DARK = {
  api_key: { label: "API KEY", border: "#e5482b", fill: "rgba(229, 72, 43, 0.16)", chipBg: "#3a140d", chipText: "#fdc9be" },
  private_key: { label: "PRIVATE KEY", border: "#e5482b", fill: "rgba(229, 72, 43, 0.18)", chipBg: "#3a140d", chipText: "#fdc9be" },
  token: { label: "TOKEN", border: "#d98a2b", fill: "rgba(217, 138, 43, 0.15)", chipBg: "#36220a", chipText: "#fde1b8" },
  env_secret: { label: "SECRET", border: "#d98a2b", fill: "rgba(217, 138, 43, 0.15)", chipBg: "#36220a", chipText: "#fde1b8" },
  financial: { label: "CARD / IBAN", border: "#d94362", fill: "rgba(217, 67, 98, 0.16)", chipBg: "#3a111b", chipText: "#fdc7d3" },
  government_id: { label: "ID", border: "#d94362", fill: "rgba(217, 67, 98, 0.16)", chipBg: "#3a111b", chipText: "#fdc7d3" },
  email: { label: "EMAIL", border: "#3d8bd6", fill: "rgba(61, 139, 214, 0.15)", chipBg: "#0f253b", chipText: "#c7e2fc" },
  phone: { label: "PHONE", border: "#3d8bd6", fill: "rgba(61, 139, 214, 0.15)", chipBg: "#0f253b", chipText: "#c7e2fc" },
  network_address: { label: "IP / NET", border: "#2e9e6b", fill: "rgba(46, 158, 107, 0.15)", chipBg: "#0d291c", chipText: "#b5edd1" },
  qr_code: { label: "QR CODE", border: "#e05d44", fill: "rgba(224, 93, 68, 0.16)", chipBg: "#3b1811", chipText: "#fdd2c9" },
  host_path: { label: "PATH", border: "#9a968b", fill: "rgba(154, 150, 139, 0.14)", chipBg: "#272622", chipText: "#e6e3da" },
  high_entropy: { label: "ENTROPY", border: "#9a968b", fill: "rgba(154, 150, 139, 0.14)", chipBg: "#272622", chipText: "#e6e3da" },
  manual: { label: "REDACTED", border: "#9a968b", fill: "rgba(154, 150, 139, 0.14)", chipBg: "#272622", chipText: "#e6e3da" },
};

const KIND_STYLES_LIGHT = {
  api_key: { label: "API KEY", border: "#c93b20", fill: "rgba(201, 59, 32, 0.12)", chipBg: "#c93b20", chipText: "#faf9f5" },
  private_key: { label: "PRIVATE KEY", border: "#c93b20", fill: "rgba(201, 59, 32, 0.14)", chipBg: "#c93b20", chipText: "#faf9f5" },
  token: { label: "TOKEN", border: "#b86d14", fill: "rgba(184, 109, 20, 0.12)", chipBg: "#b86d14", chipText: "#faf9f5" },
  env_secret: { label: "SECRET", border: "#b86d14", fill: "rgba(184, 109, 20, 0.12)", chipBg: "#b86d14", chipText: "#faf9f5" },
  financial: { label: "CARD / IBAN", border: "#be2b4c", fill: "rgba(190, 43, 76, 0.12)", chipBg: "#be2b4c", chipText: "#faf9f5" },
  government_id: { label: "ID", border: "#be2b4c", fill: "rgba(190, 43, 76, 0.12)", chipBg: "#be2b4c", chipText: "#faf9f5" },
  email: { label: "EMAIL", border: "#1f6bb3", fill: "rgba(31, 107, 179, 0.12)", chipBg: "#1f6bb3", chipText: "#faf9f5" },
  phone: { label: "PHONE", border: "#1f6bb3", fill: "rgba(31, 107, 179, 0.12)", chipBg: "#1f6bb3", chipText: "#faf9f5" },
  network_address: { label: "IP / NET", border: "#1a7f52", fill: "rgba(26, 127, 82, 0.12)", chipBg: "#1a7f52", chipText: "#faf9f5" },
  qr_code: { label: "QR CODE", border: "#c2432b", fill: "rgba(194, 67, 43, 0.12)", chipBg: "#c2432b", chipText: "#faf9f5" },
  host_path: { label: "PATH", border: "#5c5950", fill: "rgba(92, 89, 80, 0.10)", chipBg: "#3d3b35", chipText: "#faf9f5" },
  high_entropy: { label: "ENTROPY", border: "#5c5950", fill: "rgba(92, 89, 80, 0.10)", chipBg: "#3d3b35", chipText: "#faf9f5" },
  manual: { label: "REDACTED", border: "#5c5950", fill: "rgba(92, 89, 80, 0.10)", chipBg: "#3d3b35", chipText: "#faf9f5" },
};

const els = {
  engineStatus: document.getElementById("engine-status"),
  emptyState: document.getElementById("empty-state"),
  dropzone: document.getElementById("dropzone"),
  workspace: document.getElementById("workspace"),
  bottomBar: document.getElementById("bottom-bar"),
  fileInput: document.getElementById("file-input"),
  btnSample: document.getElementById("btn-sample"),
  btnEmptySample: document.getElementById("btn-empty-sample"),
  btnOpen: document.getElementById("btn-open"),
  btnEmptyOpen: document.getElementById("btn-empty-open"),
  btnTheme: document.getElementById("btn-theme"),
  btnReset: document.getElementById("btn-reset"),
  btnDownload: document.getElementById("btn-download"),
  btnCopy: document.getElementById("btn-copy"),
  modeSegmented: document.getElementById("mode-segmented"),
  modeThumb: document.getElementById("mode-thumb"),
  styleSegmented: document.getElementById("style-segmented"),
  styleThumb: document.getElementById("style-thumb"),
  presetSegmented: document.getElementById("preset-segmented"),
  presetThumb: document.getElementById("preset-thumb"),
  countLabel: document.getElementById("count-label"),
  hoverExplanation: document.getElementById("hover-explanation"),
  scanTiming: document.getElementById("scan-timing"),
  canvasStage: document.getElementById("canvas-stage"),
  previewCanvas: document.getElementById("preview-canvas"),
  beforeCanvas: document.getElementById("before-canvas"),
  overlayLayer: document.getElementById("overlay-layer"),
  manualDraft: document.getElementById("manual-draft"),
  scanline: document.getElementById("scanline"),
  splitDivider: document.getElementById("split-divider"),
  stampBefore: document.getElementById("stamp-before"),
  stampAfter: document.getElementById("stamp-after"),
  toast: document.getElementById("toast"),
};

const state = {
  theme: "dark",
  engineReady: false,
  pendingImageBlob: null,
  width: 0,
  height: 0,
  originalRgba: null,
  detections: [],
  viewMode: "redacted",
  style: "blur",
  preset: "balanced",
  splitRatio: 0.5,
  requestSeq: 0,
  activeScanId: 0,
  activeRedactId: 0,
  dragDraw: null,
  dragSplit: false,
};

const worker = new Worker("./worker.js", { type: "module" });
worker.postMessage({ type: "init" });

let toastTimer = null;
function showToast(message, isError = false) {
  els.toast.textContent = message;
  els.toast.classList.toggle("error", isError);
  els.toast.classList.remove("hidden");
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => els.toast.classList.add("hidden"), 2400);
}

let copyConfirmTimer = null;
function flashCopyButton() {
  els.btnCopy.classList.add("copied");
  els.btnCopy.textContent = "Copied ✓";
  clearTimeout(copyConfirmTimer);
  copyConfirmTimer = setTimeout(() => {
    els.btnCopy.classList.remove("copied");
    els.btnCopy.innerHTML = 'Copy clean image <span class="btn-key">⏎</span>';
  }, 1800);
}

function positionThumb(container, thumb) {
  const active = container.querySelector(".seg-btn.active");
  if (!active || container.classList.contains("hidden")) return;
  const x = active.offsetLeft - 3;
  thumb.style.width = `${active.offsetWidth}px`;
  thumb.style.transform = `translateX(${x}px)`;
}

function syncAllThumbs() {
  requestAnimationFrame(() => {
    positionThumb(els.modeSegmented, els.modeThumb);
    positionThumb(els.styleSegmented, els.styleThumb);
    positionThumb(els.presetSegmented, els.presetThumb);
  });
}

function setDefaultHint() {
  els.hoverExplanation.innerHTML =
    state.viewMode === "split"
      ? "Drag left or right across the screenshot to compare Before vs. After · Press <kbd>B</kbd> to return"
      : "Hover any box to inspect · Click to toggle · Drag to redact manually · Press <kbd>B</kbd> for Split view";
}

function updateCountLabel() {
  const enabled = state.detections.filter((d) => d.enabled).length;
  const total = state.detections.length;
  els.countLabel.textContent =
    enabled === total ? `${enabled} hidden` : `${enabled} of ${total} hidden`;
}

function triggerScanline() {
  els.scanline.classList.add("hidden");
  void els.scanline.offsetWidth;
  els.scanline.classList.remove("hidden");
}

function renderOverlays() {
  els.overlayLayer.innerHTML = "";
  if (state.viewMode === "split" || !state.width || !state.height) {
    return;
  }

  const palette = state.theme === "light" ? KIND_STYLES_LIGHT : KIND_STYLES_DARK;
  state.detections.forEach((det, idx) => {
    const style = palette[det.kind] || palette.manual;
    const box = document.createElement("div");
    box.className = `det-box${det.enabled ? "" : " disabled"}`;
    box.style.left = `${(det.rect.x / state.width) * 100}%`;
    box.style.top = `${(det.rect.y / state.height) * 100}%`;
    box.style.width = `${(det.rect.width / state.width) * 100}%`;
    box.style.height = `${(det.rect.height / state.height) * 100}%`;
    box.style.setProperty("--box-border", style.border);
    box.style.setProperty("--box-fill", style.fill);
    box.style.setProperty("--chip-bg", style.chipBg);
    box.style.setProperty("--chip-text", style.chipText);

    const chip = document.createElement("span");
    chip.className = "det-chip";
    chip.textContent = det.enabled ? style.label : "SKIPPED";
    box.appendChild(chip);

    box.addEventListener("mouseenter", () => {
      const hint =
        det.kind === "manual"
          ? det.enabled
            ? "Click to skip · Right-click to remove"
            : "Click to hide · Right-click to remove"
          : det.enabled
          ? "Click to keep visible"
          : "Skipped · Click to re-hide";
      els.hoverExplanation.textContent = `[${style.label}] ${det.reason} · ${hint}`;
    });
    box.addEventListener("mouseleave", setDefaultHint);

    box.addEventListener("click", (e) => {
      e.stopPropagation();
      det.enabled = !det.enabled;
      updateCountLabel();
      renderOverlays();
      requestRedactedPreview();
    });

    box.addEventListener("contextmenu", (e) => {
      if (det.kind !== "manual") return;
      e.preventDefault();
      e.stopPropagation();
      state.detections.splice(idx, 1);
      setDefaultHint();
      updateCountLabel();
      renderOverlays();
      requestRedactedPreview();
    });

    els.overlayLayer.appendChild(box);
  });
}

function updateViewMode(mode) {
  state.viewMode = mode;
  els.modeSegmented.querySelectorAll(".seg-btn").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.mode === mode);
  });
  positionThumb(els.modeSegmented, els.modeThumb);

  const isSplit = mode === "split";
  const isOriginal = mode === "original";
  els.beforeCanvas.classList.toggle("hidden", !(isSplit || isOriginal));
  els.splitDivider.classList.toggle("hidden", !isSplit);
  els.stampBefore.classList.toggle("hidden", !isSplit);
  els.stampAfter.classList.toggle("hidden", !isSplit);

  if (isSplit) {
    const pct = Math.max(3, Math.min(97, state.splitRatio * 100));
    els.beforeCanvas.style.clipPath = `inset(0 ${100 - pct}% 0 0)`;
    els.splitDivider.style.left = `${pct}%`;
    els.canvasStage.style.cursor = "col-resize";
  } else {
    els.beforeCanvas.style.clipPath = "inset(0 0 0 0)";
    els.canvasStage.style.cursor = "crosshair";
  }

  renderOverlays();
  setDefaultHint();
}

function requestRedactedPreview() {
  if (!state.originalRgba || !state.engineReady) return;
  const reqId = ++state.requestSeq;
  state.activeRedactId = reqId;
  const copy = new Uint8Array(state.originalRgba);
  worker.postMessage(
    {
      type: "redact_rgba",
      requestId: reqId,
      width: state.width,
      height: state.height,
      rgba: copy.buffer,
      detections: state.detections,
      style: state.style,
    },
    [copy.buffer]
  );
}

function drawImageData(canvas, rgbaBytes, width, height) {
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d");
  const imgData = new ImageData(new Uint8ClampedArray(rgbaBytes), width, height);
  ctx.putImageData(imgData, 0, 0);
}

async function loadImageBlob(blob) {
  if (!state.engineReady) {
    state.pendingImageBlob = blob;
    showToast("Queued image — waiting for offline models to finish loading…");
    return;
  }

  const bitmap = await createImageBitmap(blob);
  const width = bitmap.width;
  const height = bitmap.height;

  const scratch = document.createElement("canvas");
  scratch.width = width;
  scratch.height = height;
  const ctx = scratch.getContext("2d", { willReadFrequently: true });
  ctx.drawImage(bitmap, 0, 0);
  bitmap.close();

  const imgData = ctx.getImageData(0, 0, width, height);
  state.width = width;
  state.height = height;
  state.originalRgba = new Uint8Array(imgData.data.buffer.slice(0));
  state.detections = [];

  drawImageData(els.beforeCanvas, state.originalRgba, width, height);
  drawImageData(els.previewCanvas, state.originalRgba, width, height);

  els.emptyState.classList.add("hidden");
  els.workspace.classList.remove("hidden");
  els.bottomBar.classList.remove("hidden");
  els.modeSegmented.classList.remove("hidden");
  els.scanTiming.textContent = "Scanning…";
  updateViewMode("redacted");
  updateCountLabel();
  syncAllThumbs();
  triggerScanline();

  const reqId = ++state.requestSeq;
  state.activeScanId = reqId;
  const copy = new Uint8Array(state.originalRgba);
  worker.postMessage(
    {
      type: "scan",
      requestId: reqId,
      width,
      height,
      rgba: copy.buffer,
      preset: state.preset,
    },
    [copy.buffer]
  );
}

async function loadSampleScreenshot() {
  try {
    const resp = await fetch("./demo/before.png");
    if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
    const blob = await resp.blob();
    await loadImageBlob(blob);
  } catch (err) {
    showToast(`Could not load sample image: ${err.message}`, true);
  }
}

function requestExport(action) {
  if (!state.originalRgba || !state.engineReady) return;
  const reqId = ++state.requestSeq;
  const copy = new Uint8Array(state.originalRgba);
  worker.postMessage(
    {
      type: "redact_png",
      requestId: reqId,
      action,
      width: state.width,
      height: state.height,
      rgba: copy.buffer,
      detections: state.detections,
      style: state.style,
    },
    [copy.buffer]
  );
}

function resetWorkspace() {
  state.originalRgba = null;
  state.detections = [];
  state.width = 0;
  state.height = 0;
  els.overlayLayer.innerHTML = "";
  els.workspace.classList.add("hidden");
  els.bottomBar.classList.add("hidden");
  els.modeSegmented.classList.add("hidden");
  els.emptyState.classList.remove("hidden");
}

function toggleTheme() {
  state.theme = state.theme === "dark" ? "light" : "dark";
  document.documentElement.setAttribute("data-theme", state.theme);
  els.btnTheme.textContent = state.theme === "dark" ? "☀ Light" : "☾ Dark";
  renderOverlays();
}

worker.onmessage = async (event) => {
  const msg = event.data;
  if (msg.type === "status") {
    els.engineStatus.textContent = msg.text;
  } else if (msg.type === "ready") {
    state.engineReady = true;
    els.engineStatus.textContent = `Ready · ${msg.elapsedMs} ms`;
    els.engineStatus.classList.add("ready");
    if (state.pendingImageBlob) {
      const queued = state.pendingImageBlob;
      state.pendingImageBlob = null;
      await loadImageBlob(queued);
    }
  } else if (msg.type === "scan_result") {
    if (msg.requestId !== state.activeScanId) return;
    state.detections = msg.detections;
    els.scanTiming.textContent = `${state.width}×${state.height} · ${msg.elapsedMs} ms`;
    updateCountLabel();
    renderOverlays();
    requestRedactedPreview();
  } else if (msg.type === "rescan_result") {
    if (msg.requestId !== state.activeScanId) return;
    const manualBoxes = state.detections.filter((d) => d.kind === "manual");
    state.detections = [...msg.detections, ...manualBoxes];
    els.scanTiming.textContent = `${state.width}×${state.height} · ${msg.elapsedMs} ms`;
    updateCountLabel();
    renderOverlays();
    requestRedactedPreview();
  } else if (msg.type === "redact_rgba_result") {
    if (msg.requestId !== state.activeRedactId) return;
    drawImageData(els.previewCanvas, msg.rgba, msg.width, msg.height);
  } else if (msg.type === "redact_png_result") {
    const blob = new Blob([msg.png], { type: "image/png" });
    if (msg.action === "copy") {
      try {
        if (navigator.clipboard && window.ClipboardItem) {
          await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
          flashCopyButton();
          showToast("Copied clean PNG · metadata stripped");
        } else {
          triggerDownload(blob);
          showToast("Clipboard image write unavailable — saved clean PNG instead");
        }
      } catch {
        triggerDownload(blob);
        showToast("Clipboard permission denied — saved clean PNG instead");
      }
    } else {
      triggerDownload(blob);
      showToast("Saved clean PNG · metadata stripped");
    }
  } else if (msg.type === "error") {
    els.engineStatus.classList.add("error");
    showToast(`Error: ${msg.message}`, true);
  }
};

function triggerDownload(blob) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = "kakusu-redacted.png";
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

// Segmented controls click wiring
els.modeSegmented.addEventListener("click", (e) => {
  const btn = e.target.closest(".seg-btn");
  if (!btn || !state.originalRgba) return;
  updateViewMode(btn.dataset.mode);
});

els.styleSegmented.addEventListener("click", (e) => {
  const btn = e.target.closest(".seg-btn");
  if (!btn) return;
  state.style = btn.dataset.style;
  els.styleSegmented.querySelectorAll(".seg-btn").forEach((b) => {
    b.classList.toggle("active", b === btn);
  });
  positionThumb(els.styleSegmented, els.styleThumb);
  requestRedactedPreview();
});

els.presetSegmented.addEventListener("click", (e) => {
  const btn = e.target.closest(".seg-btn");
  if (!btn) return;
  state.preset = btn.dataset.preset;
  els.presetSegmented.querySelectorAll(".seg-btn").forEach((b) => {
    b.classList.toggle("active", b === btn);
  });
  positionThumb(els.presetSegmented, els.presetThumb);
  if (!state.originalRgba || !state.engineReady) return;
  const reqId = ++state.requestSeq;
  state.activeScanId = reqId;
  worker.postMessage({ type: "rescan", requestId: reqId, preset: state.preset });
});

window.addEventListener("resize", syncAllThumbs);

// Paste anywhere
window.addEventListener("paste", async (e) => {
  const items = e.clipboardData?.items;
  if (!items) return;
  for (const item of items) {
    if (item.type.startsWith("image/")) {
      const file = item.getAsFile();
      if (file) {
        e.preventDefault();
        await loadImageBlob(file);
        return;
      }
    }
  }
});

// Drag and drop anywhere
window.addEventListener("dragover", (e) => {
  e.preventDefault();
  els.dropzone.classList.add("drag-over");
});
window.addEventListener("dragleave", () => {
  els.dropzone.classList.remove("drag-over");
});
window.addEventListener("drop", async (e) => {
  e.preventDefault();
  els.dropzone.classList.remove("drag-over");
  const file = e.dataTransfer?.files?.[0];
  if (file && file.type.startsWith("image/")) {
    await loadImageBlob(file);
  }
});

// Topbar & bottom bar buttons
els.btnSample.addEventListener("click", loadSampleScreenshot);
els.btnEmptySample.addEventListener("click", loadSampleScreenshot);
els.btnOpen.addEventListener("click", () => els.fileInput.click());
els.btnEmptyOpen.addEventListener("click", () => els.fileInput.click());
els.btnTheme.addEventListener("click", toggleTheme);
els.btnReset.addEventListener("click", resetWorkspace);
els.btnCopy.addEventListener("click", () => requestExport("copy"));
els.btnDownload.addEventListener("click", () => requestExport("download"));

els.fileInput.addEventListener("change", async (e) => {
  const file = e.target.files?.[0];
  if (file) {
    await loadImageBlob(file);
    e.target.value = "";
  }
});

// Manual drag redaction & Split slider dragging
els.canvasStage.addEventListener("pointerdown", (e) => {
  if (e.button !== 0 || !state.width || !state.height) return;
  const rect = els.canvasStage.getBoundingClientRect();

  if (state.viewMode === "split") {
    state.dragSplit = true;
    state.splitRatio = (e.clientX - rect.left) / rect.width;
    updateViewMode("split");
    els.canvasStage.setPointerCapture(e.pointerId);
    return;
  }

  if (e.target.closest(".det-box")) return;

  state.dragDraw = {
    startX: e.clientX - rect.left,
    startY: e.clientY - rect.top,
    curX: e.clientX - rect.left,
    curY: e.clientY - rect.top,
    rect,
  };
  els.canvasStage.setPointerCapture(e.pointerId);
});

els.canvasStage.addEventListener("pointermove", (e) => {
  if (state.dragSplit) {
    const rect = els.canvasStage.getBoundingClientRect();
    state.splitRatio = Math.max(0.03, Math.min(0.97, (e.clientX - rect.left) / rect.width));
    updateViewMode("split");
    return;
  }

  if (!state.dragDraw) return;
  const { rect } = state.dragDraw;
  state.dragDraw.curX = Math.max(0, Math.min(rect.width, e.clientX - rect.left));
  state.dragDraw.curY = Math.max(0, Math.min(rect.height, e.clientY - rect.top));

  const x = Math.min(state.dragDraw.startX, state.dragDraw.curX);
  const y = Math.min(state.dragDraw.startY, state.dragDraw.curY);
  const w = Math.abs(state.dragDraw.curX - state.dragDraw.startX);
  const h = Math.abs(state.dragDraw.curY - state.dragDraw.startY);

  els.manualDraft.style.left = `${x}px`;
  els.manualDraft.style.top = `${y}px`;
  els.manualDraft.style.width = `${w}px`;
  els.manualDraft.style.height = `${h}px`;
  els.manualDraft.classList.remove("hidden");
});

els.canvasStage.addEventListener("pointerup", () => {
  if (state.dragSplit) {
    state.dragSplit = false;
    return;
  }

  if (!state.dragDraw) return;
  const { startX, startY, curX, curY, rect } = state.dragDraw;
  state.dragDraw = null;
  els.manualDraft.classList.add("hidden");

  const dx = Math.abs(curX - startX);
  const dy = Math.abs(curY - startY);
  if (dx < 8 || dy < 8) return;

  const scaleX = state.width / rect.width;
  const scaleY = state.height / rect.height;
  const x = Math.round(Math.min(startX, curX) * scaleX);
  const y = Math.round(Math.min(startY, curY) * scaleY);
  const width = Math.round(dx * scaleX);
  const height = Math.round(dy * scaleY);

  state.detections.push({
    kind: "manual",
    confidence: "high",
    rect: { x, y, width, height },
    reason: "Manual region added by user",
    enabled: true,
  });
  updateCountLabel();
  renderOverlays();
  requestRedactedPreview();
});

// Keyboard shortcuts matching the native GPUI app
window.addEventListener("keydown", (e) => {
  if (!state.originalRgba) return;
  if (e.target.tagName === "INPUT" || e.target.tagName === "TEXTAREA") return;

  if (e.key === "Enter") {
    e.preventDefault();
    requestExport("copy");
  } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "s") {
    e.preventDefault();
    requestExport("download");
  } else if (e.key.toLowerCase() === "b") {
    e.preventDefault();
    updateViewMode(state.viewMode === "split" ? "redacted" : "split");
  } else if (e.key === " ") {
    e.preventDefault();
    updateViewMode(state.viewMode === "original" ? "redacted" : "original");
  } else if (e.key === "Escape") {
    e.preventDefault();
    resetWorkspace();
  }
});
