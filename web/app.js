// Main UI controller for the 100% client-side Kakusu WebAssembly demo.

const KIND_STYLES = {
  api_key: { label: "API KEY", border: "#f59e0b", fill: "rgba(245, 158, 11, 0.16)", chipBg: "#451a03", chipText: "#fde68a" },
  token: { label: "TOKEN", border: "#a855f7", fill: "rgba(168, 85, 247, 0.16)", chipBg: "#3b0764", chipText: "#e9d5ff" },
  private_key: { label: "PRIVATE KEY", border: "#f43f5e", fill: "rgba(244, 63, 94, 0.18)", chipBg: "#4c0519", chipText: "#fecdd3" },
  env_secret: { label: "SECRET", border: "#f97316", fill: "rgba(249, 115, 22, 0.16)", chipBg: "#431407", chipText: "#fed7aa" },
  email: { label: "EMAIL", border: "#38bdf8", fill: "rgba(56, 189, 248, 0.16)", chipBg: "#082f49", chipText: "#bae6fd" },
  network_address: { label: "IP / NET", border: "#10b981", fill: "rgba(16, 185, 129, 0.16)", chipBg: "#022c22", chipText: "#a7f3d0" },
  phone: { label: "PHONE", border: "#38bdf8", fill: "rgba(56, 189, 248, 0.16)", chipBg: "#082f49", chipText: "#bae6fd" },
  financial: { label: "CARD / IBAN", border: "#f43f5e", fill: "rgba(244, 63, 94, 0.18)", chipBg: "#4c0519", chipText: "#fecdd3" },
  government_id: { label: "ID", border: "#f43f5e", fill: "rgba(244, 63, 94, 0.18)", chipBg: "#4c0519", chipText: "#fecdd3" },
  host_path: { label: "PATH", border: "#94a3b8", fill: "rgba(148, 163, 184, 0.16)", chipBg: "#1e293b", chipText: "#e2e8f0" },
  high_entropy: { label: "ENTROPY", border: "#94a3b8", fill: "rgba(148, 163, 184, 0.16)", chipBg: "#1e293b", chipText: "#e2e8f0" },
  qr_code: { label: "QR CODE", border: "#d946ef", fill: "rgba(217, 70, 239, 0.18)", chipBg: "#4a044e", chipText: "#f5d0fe" },
  manual: { label: "REDACTED", border: "#94a3b8", fill: "rgba(148, 163, 184, 0.16)", chipBg: "#1e293b", chipText: "#e2e8f0" },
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
  btnCompare: document.getElementById("btn-compare"),
  btnReset: document.getElementById("btn-reset"),
  btnDownload: document.getElementById("btn-download"),
  btnCopy: document.getElementById("btn-copy"),
  selectStyle: document.getElementById("select-style"),
  selectPreset: document.getElementById("select-preset"),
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
  toast: document.getElementById("toast"),
};

const state = {
  engineReady: false,
  pendingImageBlob: null,
  width: 0,
  height: 0,
  originalRgba: null,
  detections: [],
  style: "blur",
  preset: "balanced",
  compareMode: false,
  splitRatio: 0.5,
  showBeforeHold: false,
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

function setDefaultHint() {
  els.hoverExplanation.innerHTML = state.compareMode
    ? "Drag the divider left/right to compare Before vs. After · Press <kbd>B</kbd> to return to boxes"
    : "Click any box to toggle · Drag on image to add a manual region · Right-click manual box to remove · Press <kbd>B</kbd> for Before/After";
}

function updateCountLabel() {
  const enabled = state.detections.filter((d) => d.enabled).length;
  const total = state.detections.length;
  els.countLabel.textContent =
    enabled === total
      ? `${enabled} item${enabled === 1 ? "" : "s"} hidden`
      : `${enabled} of ${total} hidden`;
}

function triggerScanline() {
  els.scanline.classList.add("hidden");
  void els.scanline.offsetWidth;
  els.scanline.classList.remove("hidden");
}

function renderOverlays() {
  els.overlayLayer.innerHTML = "";
  if (state.compareMode || state.showBeforeHold || !state.width || !state.height) {
    return;
  }

  state.detections.forEach((det, idx) => {
    const style = KIND_STYLES[det.kind] || KIND_STYLES.manual;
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
    chip.textContent = style.label;
    box.appendChild(chip);

    box.addEventListener("mouseenter", () => {
      const hint =
        det.kind === "manual"
          ? det.enabled
            ? "Click to skip · Right-click to delete"
            : "Click to re-hide · Right-click to delete"
          : det.enabled
          ? "Click to keep visible"
          : "Click to re-hide";
      els.hoverExplanation.textContent = `[${style.label}] ${det.reason} — ${hint}`;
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

function updateSplitView() {
  const showCompare = state.compareMode || state.showBeforeHold;
  els.beforeCanvas.classList.toggle("hidden", !showCompare);
  els.splitDivider.classList.toggle("hidden", !state.compareMode);
  els.btnCompare.classList.toggle("active", state.compareMode);

  if (state.compareMode) {
    const pct = Math.max(2, Math.min(98, state.splitRatio * 100));
    els.beforeCanvas.style.clipPath = `inset(0 ${100 - pct}% 0 0)`;
    els.splitDivider.style.left = `${pct}%`;
  } else if (state.showBeforeHold) {
    els.beforeCanvas.style.clipPath = "inset(0 0 0 0)";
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
  state.compareMode = false;
  state.showBeforeHold = false;

  drawImageData(els.beforeCanvas, state.originalRgba, width, height);
  drawImageData(els.previewCanvas, state.originalRgba, width, height);

  els.emptyState.classList.add("hidden");
  els.workspace.classList.remove("hidden");
  els.bottomBar.classList.remove("hidden");
  els.scanTiming.textContent = "Scanning…";
  updateSplitView();
  updateCountLabel();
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
  state.compareMode = false;
  state.showBeforeHold = false;
  els.overlayLayer.innerHTML = "";
  els.workspace.classList.add("hidden");
  els.bottomBar.classList.add("hidden");
  els.emptyState.classList.remove("hidden");
}

worker.onmessage = async (event) => {
  const msg = event.data;
  if (msg.type === "status") {
    els.engineStatus.textContent = msg.text;
  } else if (msg.type === "ready") {
    state.engineReady = true;
    els.engineStatus.textContent = `Offline engine ready (${msg.elapsedMs} ms)`;
    els.engineStatus.classList.add("ready");
    if (state.pendingImageBlob) {
      const queued = state.pendingImageBlob;
      state.pendingImageBlob = null;
      await loadImageBlob(queued);
    }
  } else if (msg.type === "scan_result") {
    if (msg.requestId !== state.activeScanId) return;
    state.detections = msg.detections;
    els.scanTiming.textContent = `${state.width}×${state.height} · scanned in ${msg.elapsedMs} ms`;
    updateCountLabel();
    renderOverlays();
    requestRedactedPreview();
  } else if (msg.type === "rescan_result") {
    if (msg.requestId !== state.activeScanId) return;
    const manualBoxes = state.detections.filter((d) => d.kind === "manual");
    state.detections = [...msg.detections, ...manualBoxes];
    els.scanTiming.textContent = `${state.width}×${state.height} · preset updated in ${msg.elapsedMs} ms`;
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
          showToast("Copied clean, metadata-free PNG to clipboard ✓");
        } else {
          triggerDownload(blob);
          showToast("Clipboard image write unavailable — downloaded clean PNG instead ✓");
        }
      } catch {
        triggerDownload(blob);
        showToast("Clipboard permission denied — downloaded clean PNG instead ✓");
      }
    } else {
      triggerDownload(blob);
      showToast("Saved clean, metadata-free PNG ✓");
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

// Paste anywhere on the page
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

// Buttons & selects
els.btnSample.addEventListener("click", loadSampleScreenshot);
els.btnEmptySample.addEventListener("click", loadSampleScreenshot);
els.btnOpen.addEventListener("click", () => els.fileInput.click());
els.btnEmptyOpen.addEventListener("click", () => els.fileInput.click());
els.fileInput.addEventListener("change", async (e) => {
  const file = e.target.files?.[0];
  if (file) {
    await loadImageBlob(file);
    e.target.value = "";
  }
});

els.selectStyle.addEventListener("change", (e) => {
  state.style = e.target.value;
  requestRedactedPreview();
});

els.selectPreset.addEventListener("change", (e) => {
  state.preset = e.target.value;
  if (!state.originalRgba || !state.engineReady) return;
  const reqId = ++state.requestSeq;
  state.activeScanId = reqId;
  worker.postMessage({ type: "rescan", requestId: reqId, preset: state.preset });
});

els.btnCompare.addEventListener("click", () => {
  state.compareMode = !state.compareMode;
  updateSplitView();
});

els.btnReset.addEventListener("click", resetWorkspace);
els.btnCopy.addEventListener("click", () => requestExport("copy"));
els.btnDownload.addEventListener("click", () => requestExport("download"));

// Manual region drawing & split slider dragging on the canvas stage
els.canvasStage.addEventListener("pointerdown", (e) => {
  if (e.button !== 0 || !state.width || !state.height) return;
  const rect = els.canvasStage.getBoundingClientRect();

  if (state.compareMode) {
    state.dragSplit = true;
    state.splitRatio = (e.clientX - rect.left) / rect.width;
    updateSplitView();
    els.canvasStage.setPointerCapture(e.pointerId);
    return;
  }

  // Ignore clicks starting on an existing detection box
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
    state.splitRatio = Math.max(0.02, Math.min(0.98, (e.clientX - rect.left) / rect.width));
    updateSplitView();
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
    reason: "Manual region added by user (right-click to remove)",
    enabled: true,
  });
  updateCountLabel();
  renderOverlays();
  requestRedactedPreview();
});

// Keyboard shortcuts matching the native GPUI desktop app
window.addEventListener("keydown", (e) => {
  if (!state.originalRgba) return;
  if (e.target.tagName === "SELECT" || e.target.tagName === "INPUT") return;

  if (e.key === "Enter") {
    e.preventDefault();
    requestExport("copy");
  } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "s") {
    e.preventDefault();
    requestExport("download");
  } else if (e.key.toLowerCase() === "b") {
    e.preventDefault();
    state.compareMode = !state.compareMode;
    updateSplitView();
  } else if (e.key === " ") {
    e.preventDefault();
    state.showBeforeHold = !state.showBeforeHold;
    updateSplitView();
  } else if (e.key === "Escape") {
    e.preventDefault();
    resetWorkspace();
  }
});
