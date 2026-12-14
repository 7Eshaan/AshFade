// Dedicated ES Module Web Worker running Kakusu's pure-Rust WASM OCR + detection + redaction engine.
// Models are fetched once from same-origin static assets and verified against pinned SHA-256 hashes.
// Zero images or detections ever leave the browser.

import init, { KakusuWasmEngine } from "./pkg/kakusu_wasm.js";

const MODELS = [
  {
    name: "text-detection.onnx",
    url: "./models/text-detection.onnx",
    sha256: "a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe",
  },
  {
    name: "text-recognition.onnx",
    url: "./models/text-recognition.onnx",
    sha256: "86c145c2edb96c8caed5b1ebb8f44d706408922211451c309c625157dd6061c5",
  },
];

let engine = null;

async function sha256Hex(buffer) {
  const hash = await crypto.subtle.digest("SHA-256", buffer);
  return Array.from(new Uint8Array(hash))
    .map((b) => b.toString(16).padStart(2, "0"))
    .join("");
}

async function fetchVerifiedModel(spec) {
  self.postMessage({ type: "status", text: `Loading ${spec.name}…` });
  const resp = await fetch(spec.url);
  if (!resp.ok) {
    throw new Error(`Failed to fetch ${spec.name}: HTTP ${resp.status}`);
  }
  const buf = await resp.arrayBuffer();
  const actual = await sha256Hex(buf);
  if (actual !== spec.sha256) {
    throw new Error(
      `SHA-256 mismatch for ${spec.name}: expected ${spec.sha256.slice(0, 12)}, got ${actual.slice(0, 12)}`
    );
  }
  return new Uint8Array(buf);
}

async function initializeEngine() {
  const started = performance.now();
  self.postMessage({ type: "status", text: "Initializing WebAssembly…" });
  await init();

  const [detBytes, recBytes] = await Promise.all(MODELS.map(fetchVerifiedModel));
  self.postMessage({ type: "status", text: "Warming offline OCR engine…" });
  engine = new KakusuWasmEngine(detBytes, recBytes);

  const elapsedMs = Math.round(performance.now() - started);
  self.postMessage({ type: "ready", elapsedMs });
}

self.onmessage = async (event) => {
  const msg = event.data;
  try {
    if (msg.type === "init") {
      await initializeEngine();
      return;
    }

    if (!engine) {
      throw new Error("WASM engine is still initializing — please wait a second.");
    }

    if (msg.type === "scan") {
      const started = performance.now();
      const rgba = new Uint8Array(msg.rgba);
      const rawJson = engine.scan_rgba(rgba, msg.width, msg.height, msg.preset);
      const parsed = JSON.parse(rawJson);
      const elapsedMs = Math.round(performance.now() - started);
      self.postMessage({
        type: "scan_result",
        requestId: msg.requestId,
        width: parsed.width,
        height: parsed.height,
        detections: parsed.detections,
        elapsedMs,
      });
    } else if (msg.type === "rescan") {
      const started = performance.now();
      const rawJson = engine.rescan_preset(msg.preset);
      const parsed = JSON.parse(rawJson);
      const elapsedMs = Math.round(performance.now() - started);
      self.postMessage({
        type: "rescan_result",
        requestId: msg.requestId,
        detections: parsed.detections,
        elapsedMs,
      });
    } else if (msg.type === "redact_rgba") {
      const rgba = new Uint8Array(msg.rgba);
      const out = engine.redact_to_rgba(
        rgba,
        msg.width,
        msg.height,
        JSON.stringify(msg.detections),
        msg.style
      );
      self.postMessage(
        {
          type: "redact_rgba_result",
          requestId: msg.requestId,
          width: msg.width,
          height: msg.height,
          rgba: out.buffer,
        },
        [out.buffer]
      );
    } else if (msg.type === "redact_png") {
      const rgba = new Uint8Array(msg.rgba);
      const png = engine.redact_to_png(
        rgba,
        msg.width,
        msg.height,
        JSON.stringify(msg.detections),
        msg.style
      );
      self.postMessage(
        {
          type: "redact_png_result",
          requestId: msg.requestId,
          action: msg.action,
          png: png.buffer,
        },
        [png.buffer]
      );
    }
  } catch (err) {
    self.postMessage({
      type: "error",
      requestId: msg.requestId,
      message: err instanceof Error ? err.message : String(err),
    });
  }
};
