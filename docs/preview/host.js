"use strict";
/*
 * wsmOS Aurora WebAssembly host.
 *
 * The Rust core owns the desktop: wallpaper, icons, clock, window chrome,
 * app pages, hit-testing, focus, and drag rules. This file has three jobs:
 * copy the RGBA framebuffer into one canvas, forward pointer/key events,
 * and persist the VFS and theme in localStorage. It paints no user interface.
 */
const canvas = document.getElementById("screen");
const boot = document.getElementById("boot");
const context = canvas.getContext("2d", { alpha: false });
const encoder = new TextEncoder();
const decoder = new TextDecoder();
const VFS_KEY = "wsmo.vfs.v1";
const THEME_KEY = "wsmo.theme.v1";
const ASSET_VERSION = "35";
const PROXY_KEY = "wsmo.proxy.v1";
const RELAYS_KEY = "wsmo.relays.v1";
const DIRECT_TIMEOUT_MS = 10000;
const RELAY_TIMEOUT_MS = 20000;
const TOTAL_BUDGET_MS = 30000;
const MAX_BYTES = 6 * 1024 * 1024;
let api = null;
let dirty = true;
let lastDraw = 0;
let frameImage = null;
let frameBuffer = null;
let lastTheme = "";
let persistTimer = 0;
let booted = false;
let started = false;

function writeString(text) {
  const bytes = encoder.encode(text);
  const pointer = api.aur_alloc(Math.max(1, bytes.length));
  new Uint8Array(api.memory.buffer, pointer, bytes.length).set(bytes);
  return [pointer, bytes.length];
}

function readResult() {
  const pointer = api.result_ptr();
  const length = api.result_len();
  return decoder.decode(new Uint8Array(api.memory.buffer, pointer, length));
}

function withString(text, fn) {
  const [pointer, length] = writeString(text);
  try {
    return fn(pointer, length);
  } finally {
    api.aur_free(pointer, length);
  }
}

function callString(fn, text) {
  return withString(text, function (pointer, length) {
    return fn(pointer, length);
  });
}

function status() {
  api.desktop_status_json();
  return readResult();
}

function themeState() {
  api.desktop_theme_state();
  return readResult();
}

function clockText() {
  const now = new Date();
  return String(now.getHours()).padStart(2, "0") + ":" + String(now.getMinutes()).padStart(2, "0");
}

function logicalSize() {
  const width = Math.max(280, Math.floor(document.documentElement.clientWidth || window.innerWidth));
  const height = Math.max(240, Math.floor(document.documentElement.clientHeight || window.innerHeight));
  return [width, height];
}

function resize() {
  const [width, height] = logicalSize();
  if (canvas.width !== width || canvas.height !== height) {
    canvas.width = width;
    canvas.height = height;
  }
  if (api) {
    api.desktop_resize(width, height);
    dirty = true;
  }
}

const drawTimes = [];
const externalOpens = [];
const stats = {
  peakHeapBytes: 0,
  peakWasmBytes: 0,
  maxFrameMs: 0,
  frames: 0,
  firstFrame: true,
  paused: false,
  skipFrame: false,
  phase: "boot",
  slowFrames: []
};

function proxyBase() {
  const query = new URLSearchParams(window.location.search);
  let value = query.get("proxy");
  if (value === null) {
    try {
      value = localStorage.getItem(PROXY_KEY);
    } catch (error) {
      value = null;
    }
  }
  if (!value || value === "none" || value === "off") return "";
  try {
    const resolved = new URL(value, window.location.href);
    if (!/^https?:/i.test(resolved.protocol)) return "";
    return resolved.href.replace(/\/+$/, "");
  } catch (error) {
    return "";
  }
}

function proxyEndpoint(absolute, kind) {
  const base = proxyBase();
  if (!base) return "";
  const route = kind === "asset" ? "/asset?url=" : "/fetch?url=";
  return base + route + encodeURIComponent(absolute);
}

function queryLimit(name, fallback, low, high) {
  let raw = null;
  try {
    raw = new URLSearchParams(window.location.search).get(name);
  } catch (error) {
    raw = null;
  }
  const value = Number(raw);
  if (raw === null || raw === "" || !Number.isFinite(value)) return fallback;
  return Math.min(high, Math.max(low, Math.floor(value)));
}

function relaysEnabled() {
  let mode = null;
  try {
    mode = new URLSearchParams(window.location.search).get("relays");
  } catch (error) {
    mode = null;
  }
  if (mode === null) {
    try {
      mode = localStorage.getItem(RELAYS_KEY);
    } catch (error) {
      mode = null;
    }
  }
  if (mode !== null && mode !== "") {
    return !/^(off|0|false|no)$/i.test(String(mode).trim());
  }
  if (api && typeof api.desktop_relays === "function") {
    return api.desktop_relays() !== 0;
  }
  return true;
}

function fetchPolicy() {
  return {
    directTimeout: queryLimit("directTimeout", DIRECT_TIMEOUT_MS, 10, 60000),
    relayTimeout: queryLimit("relayTimeout", RELAY_TIMEOUT_MS, 10, 60000),
    budget: queryLimit("budget", TOTAL_BUDGET_MS, 20, 120000),
    maxBytes: queryLimit("maxBytes", MAX_BYTES, 1, MAX_BYTES),
    relays: relaysEnabled()
  };
}

const hostStats = { lastFetch: null };

function hostLog(line) {
  const text = String(line).replace(/\s+/g, " ").trim().slice(0, 400);
  try {
    if (api && typeof api.desktop_log === "function") {
      callString(api.desktop_log, text);
    }
  } catch (error) {
    /* Logging must never break a fetch. */
  }
}

function transportList(absolute, kind, policy) {
  const list = [];
  const base = proxyBase();
  if (base) {
    list.push({
      name: "local proxy",
      url: proxyEndpoint(absolute, kind),
      timeout: policy.relayTimeout,
      relay: false
    });
  }
  list.push({
    name: "direct",
    url: absolute,
    timeout: policy.directTimeout,
    direct: true,
    relay: false
  });
  if (policy.relays) {
    list.push({
      name: "proxy.cors.dev",
      url: "https://proxy.cors.dev/" + absolute,
      timeout: policy.relayTimeout,
      relay: true
    });
    list.push({
      name: "cors.page",
      url: "https://cors.page/" + absolute,
      timeout: policy.relayTimeout,
      relay: true
    });
    list.push({
      name: "allorigins",
      url: "https://api.allorigins.win/get?url=" + encodeURIComponent(absolute),
      timeout: policy.relayTimeout,
      json: true,
      relay: true
    });
  }
  return list;
}

function fetchFailure(kind, message, terminal) {
  const error = new Error(message);
  error.fetchKind = kind;
  error.terminal = Boolean(terminal);
  return error;
}

async function readBounded(response, maxBytes) {
  const declared = Number(response.headers.get("content-length"));
  if (Number.isFinite(declared) && declared > maxBytes) {
    try {
      if (response.body && response.body.cancel) response.body.cancel();
    } catch (error) {
      /* The stream may already be closed. */
    }
    throw fetchFailure("too-large", "Too large: body exceeds " + maxBytes + " bytes", false);
  }
  if (response.body && response.body.getReader) {
    const reader = response.body.getReader();
    const chunks = [];
    let total = 0;
    for (;;) {
      const part = await reader.read();
      if (part.done) break;
      total += part.value.length;
      if (total > maxBytes) {
        try {
          await reader.cancel();
        } catch (error) {
          /* Cancelling a finished stream is harmless. */
        }
        throw fetchFailure("too-large", "Too large: body exceeds " + maxBytes + " bytes", false);
      }
      chunks.push(part.value);
    }
    const bytes = new Uint8Array(total);
    let offset = 0;
    for (const chunk of chunks) {
      bytes.set(chunk, offset);
      offset += chunk.length;
    }
    return bytes;
  }
  const bytes = new Uint8Array(await response.arrayBuffer());
  if (bytes.length > maxBytes) {
    throw fetchFailure("too-large", "Too large: body exceeds " + maxBytes + " bytes", false);
  }
  return bytes;
}

async function fetchTransport(transport, timeoutMs, maxBytes) {
  const controller = typeof AbortController === "function" ? new AbortController() : null;
  let timedOut = false;
  let timer = 0;
  if (controller) {
    timer = setTimeout(function () {
      timedOut = true;
      controller.abort();
    }, Math.max(1, timeoutMs));
  }
  try {
    // GET only. No cookies, no credentials, no Authorization header.
    const response = await fetch(transport.url, {
      method: "GET",
      credentials: "omit",
      referrerPolicy: "no-referrer",
      redirect: "follow",
      signal: controller ? controller.signal : undefined
    });
    if (!response.ok) {
      throw fetchFailure(
        "http",
        "HTTP " + response.status + " " + (response.statusText || ""),
        transport.direct
      );
    }
    if (transport.json) {
      // AllOrigins wraps the body in JSON: { contents, status: { http_code } }.
      const raw = await readBounded(response, Math.min(maxBytes * 2 + 65536, MAX_BYTES * 2));
      const text = decoder.decode(raw);
      let payload;
      try {
        payload = JSON.parse(text);
      } catch (error) {
        throw fetchFailure("bad-response", "invalid relay JSON", false);
      }
      const code = payload && payload.status ? Number(payload.status.http_code) : 0;
      if (code >= 400) {
        throw fetchFailure("http", "HTTP " + code + " from origin", false);
      }
      if (!payload || typeof payload.contents !== "string") {
        throw fetchFailure("bad-response", "relay returned no contents", false);
      }
      const bytes = encoder.encode(payload.contents);
      if (bytes.length > maxBytes) {
        throw fetchFailure("too-large", "Too large: body exceeds " + maxBytes + " bytes", false);
      }
      return { bytes: bytes, status: code || response.status };
    }
    const bytes = await readBounded(response, maxBytes);
    return { bytes: bytes, status: response.status };
  } catch (error) {
    if (timedOut || (error && error.name === "AbortError")) {
      throw fetchFailure("timeout", "Timeout after " + Math.round(timeoutMs) + " ms", false);
    }
    if (error && error.fetchKind) throw error;
    const message = (error && error.message) || "network error";
    throw fetchFailure("network", message, false);
  } finally {
    clearTimeout(timer);
  }
}

async function runTransportChain(id, absolute, kind) {
  const policy = fetchPolicy();
  const started = performance.now();
  const deadline = started + policy.budget;
  const list = transportList(absolute, kind, policy);
  const attempts = [];
  let sawTimeout = false;
  let sawTooLarge = false;
  let sawRelay = false;
  let lastMessage = "no transport answered";
  let lastTransport = "none";
  for (const transport of list) {
    const remaining = deadline - performance.now();
    if (remaining <= 1) {
      attempts.push(transport.name + ": budget exhausted");
      break;
    }
    const timeout = Math.min(transport.timeout, remaining);
    const t0 = performance.now();
    try {
      const result = await fetchTransport(transport, timeout, policy.maxBytes);
      const ms = Math.round(performance.now() - t0);
      const line = "fetch " + absolute + " via " + transport.name + " HTTP " + result.status +
        " " + ms + "ms " + result.bytes.length + "B";
      hostLog(line);
      hostStats.lastFetch = {
        url: absolute,
        ok: true,
        transport: transport.name,
        status: result.status,
        ms: ms,
        bytes: result.bytes.length,
        totalMs: Math.round(performance.now() - started)
      };
      deliverFetch(id, true, result.bytes);
      return;
    } catch (error) {
      const ms = Math.round(performance.now() - t0);
      const message = (error && error.message) || "transport failed";
      const fetchKind = (error && error.fetchKind) || "network";
      lastMessage = message;
      lastTransport = transport.name;
      if (transport.relay) sawRelay = true;
      if (fetchKind === "timeout") sawTimeout = true;
      if (fetchKind === "too-large") sawTooLarge = true;
      if (transport.direct && error && error.terminal) {
        const reason = "HTTP error: " + message.trim();
        hostLog("fetch " + absolute + " failed via direct (" + ms + "ms): " + message);
        hostStats.lastFetch = {
          url: absolute,
          ok: false,
          transport: "direct",
          status: 0,
          ms: ms,
          bytes: 0,
          totalMs: Math.round(performance.now() - started),
          reason: reason
        };
        deliverFetch(id, false, encoder.encode(reason));
        return;
      }
      attempts.push(transport.name + ": " + message + " (" + ms + "ms)");
      hostLog("fetch " + absolute + " transport " + transport.name + " failed (" +
        ms + "ms): " + message);
    }
  }
  let reason;
  if (sawTooLarge) {
    reason = "Too large: " + lastMessage;
  } else if (sawTimeout) {
    reason = "Timeout: " + (attempts.length ? attempts.join("; ") : "all transports timed out");
  } else if (sawRelay) {
    reason = "All relays failed: " + (attempts.length ? attempts.join("; ") : lastMessage);
  } else {
    reason = "Network error: " + (attempts.length ? attempts.join("; ") : lastMessage);
  }
  if (reason.length > 400) reason = reason.slice(0, 397) + "...";
  const ms = Math.round(performance.now() - started);
  hostLog("fetch " + absolute + " failed after " + ms + "ms via " + lastTransport + ": " + reason);
  hostStats.lastFetch = {
    url: absolute,
    ok: false,
    transport: lastTransport,
    status: 0,
    ms: ms,
    bytes: 0,
    totalMs: ms,
    reason: reason,
    attempts: attempts.slice()
  };
  deliverFetch(id, false, encoder.encode(reason));
}

function fetchKind(absolute) {
  try {
    const path = new URL(absolute).pathname.toLowerCase();
    if (/\.(css|png|jpe?g|gif|svg|webp|bmp|ico|woff2?|ttf)$/.test(path)) return "asset";
  } catch (error) {
    /* The URL parser is the same one that created this address. */
  }
  return "fetch";
}

function draw(now) {
  if (!api) return;
  const started = performance.now();
  callString(api.desktop_clock, clockText());
  const pointer = api.desktop_render();
  const width = api.desktop_width();
  const height = api.desktop_height();
  if (canvas.width !== width || canvas.height !== height) {
    canvas.width = width;
    canvas.height = height;
    frameImage = null;
  }
  // Reuse the ImageData and its wasm-memory view. Creating a fresh 5 MB view
  // every frame added JavaScript garbage and periodic GC pauses. A memory
  // growth detaches the old buffer, so the cache is invalidated on identity.
  const buffer = api.memory.buffer;
  if (!frameImage || frameBuffer !== buffer) {
    const pixels = new Uint8ClampedArray(buffer, pointer, width * height * 4);
    frameImage = new ImageData(pixels, width, height);
    frameBuffer = buffer;
  }
  context.putImageData(frameImage, 0, 0);
  const theme = themeState();
  if (theme !== lastTheme) {
    lastTheme = theme;
    try {
      localStorage.setItem(THEME_KEY, theme);
    } catch (error) {
      /* Storage can be disabled; the desktop still runs. */
    }
  }
  if (!booted) {
    booted = true;
    boot.classList.add("gone");
  }
  lastDraw = now;
  // Time spent producing one frame: Rust render plus the canvas copy.
  const frameCost = performance.now() - started;
  drawTimes.push(frameCost);
  if (drawTimes.length > 600) drawTimes.shift();
  // The first paint allocates the canvas image buffer; steady-state frames
  // are the meaningful guard. Peak memory is recorded for the whole run.
  if (stats.firstFrame || stats.paused || stats.skipFrame) {
    stats.firstFrame = false;
    stats.skipFrame = false;
  } else {
    stats.maxFrameMs = Math.max(stats.maxFrameMs, frameCost);
    stats.frames += 1;
    if (frameCost > 33 && stats.slowFrames.length < 20) {
      stats.slowFrames.push({
        ms: Number(frameCost.toFixed(2)),
        at: Math.round(performance.now()),
        wasmBytes: api.memory.buffer.byteLength,
        phase: stats.phase
      });
    }
  }
  stats.peakWasmBytes = Math.max(stats.peakWasmBytes, api.memory.buffer.byteLength);
  if (performance.memory) {
    stats.peakHeapBytes = Math.max(stats.peakHeapBytes, performance.memory.usedJSHeapSize);
  }
}

function schedule() {
  requestAnimationFrame(function tick(now) {
    // The Rust shell owns the motion clock. `desktop_animating` is set while
    // the boot screen, the window opening, or the launcher needs the next
    // frame; after that the host repaints twice a second for the wallpaper.
    api.desktop_tick(Math.round(now));
    if (dirty || api.desktop_animating() !== 0 || now - lastDraw > 500) {
      draw(now);
      dirty = false;
    }
    requestAnimationFrame(tick);
  });
}

function pointer(kind, event) {
  if (!api) return;
  const rect = canvas.getBoundingClientRect();
  const width = api.desktop_width();
  const height = api.desktop_height();
  const x = Math.round((event.clientX - rect.left) * (width / Math.max(1, rect.width)));
  const y = Math.round((event.clientY - rect.top) * (height / Math.max(1, rect.height)));
  if (api.desktop_pointer(kind, x, y) !== 0 || kind === 0) dirty = true;
  if (kind === 2) persistSoon();
}

function persistSoon() {
  clearTimeout(persistTimer);
  persistTimer = setTimeout(persist, 300);
}

function persist() {
  try {
    const length = api.fs_snapshot();
    const pointer = api.result_ptr();
    const bytes = new Uint8Array(api.memory.buffer, pointer, length);
    let binary = "";
    for (let i = 0; i < bytes.length; i += 4096) {
      binary += String.fromCharCode.apply(null, bytes.subarray(i, i + 4096));
    }
    localStorage.setItem(VFS_KEY, btoa(binary));
  } catch (error) {
    /* Storage can be disabled; files stay in memory for this session. */
  }
}

function restoreFiles() {
  try {
    const saved = localStorage.getItem(VFS_KEY);
    if (!saved) return false;
    const binary = atob(saved);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
    const pointer = api.aur_alloc(Math.max(1, bytes.length));
    new Uint8Array(api.memory.buffer, pointer, bytes.length).set(bytes);
    try {
      return api.fs_restore(pointer, bytes.length) === 0;
    } finally {
      api.aur_free(pointer, bytes.length);
    }
  } catch (error) {
    return false;
  }
}

function restoreTheme() {
  try {
    const saved = localStorage.getItem(THEME_KEY);
    if (saved) callString(api.desktop_apply_theme, saved);
  } catch (error) {
    /* Ignore a bad stored value. */
  }
}

function keyEvent(event) {
  if (!api) return;
  const mod = event.ctrlKey || event.metaKey;
  const alt = event.altKey;
  const shift = event.shiftKey;
  let named = "";
  let character = 0;
  if (event.key.length === 1) {
    // Ctrl/Alt combinations are shortcuts, not text. A plain space is text.
    if (mod || (alt && event.key !== " ")) {
      named = event.key;
    } else {
      character = event.key.codePointAt(0);
      if (event.key === " ") named = " ";
    }
  } else {
    named = event.key;
  }
  // The desktop owns these keys; keep the page from scrolling or tabbing.
  const reserved = [
    "Tab", "Escape", "Enter", "Backspace", "ArrowUp", "ArrowDown", "ArrowLeft",
    "ArrowRight", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10",
    "PageUp", "PageDown", "Home", "End", "Delete", " "
  ];
  if (reserved.includes(event.key) || mod || alt) {
    // F5 and Ctrl+R stay available so a reload can prove persistence.
    if (event.key !== "F5" && !(mod && !shift && event.key.toLowerCase() === "r")) {
      event.preventDefault();
    }
  }
  const handled = withString(named, function (pointer, length) {
    return api.desktop_key(pointer, length, character, mod ? 1 : 0, alt ? 1 : 0, shift ? 1 : 0);
  });
  if (handled !== 0) {
    dirty = true;
    persistSoon();
  }
}

function installInput() {
  canvas.addEventListener("pointerdown", function (event) {
    event.preventDefault();
    canvas.focus({ preventScroll: true });
    try {
      canvas.setPointerCapture(event.pointerId);
    } catch (error) {
      /* Older engines may not support capture; dragging still reports moves. */
    }
    pointer(0, event);
  });
  canvas.addEventListener("pointermove", function (event) {
    // Mouse moves without a button drive the dock hover; the core ignores the
    // event unless the highlighted slot changes.
    pointer(1, event);
  });
  canvas.addEventListener("pointerup", function (event) {
    pointer(2, event);
  });
  canvas.addEventListener("pointercancel", function (event) {
    pointer(2, event);
  });
  canvas.addEventListener("wheel", function (event) {
    event.preventDefault();
    if (api.desktop_wheel(event.deltaY > 0 ? 72 : -72) !== 0) dirty = true;
  }, { passive: false });
  // Listen on the document so Ctrl+K and Alt+Tab work before the first click.
  // The Rust session still rejects text unless a window has focus.
  window.addEventListener("keydown", keyEvent);
  canvas.addEventListener("contextmenu", function (event) {
    event.preventDefault();
  });
  window.addEventListener("resize", resize);
  window.addEventListener("orientationchange", resize);
  window.addEventListener("pagehide", persist);
  document.addEventListener("visibilitychange", function () {
    if (document.visibilityState === "hidden") persist();
  });
  window.addEventListener("focus", function () {
    canvas.focus({ preventScroll: true });
  });
}

function deliverFetch(id, ok, bytes) {
  const pointer = api.aur_alloc(Math.max(1, bytes.length));
  try {
    new Uint8Array(api.memory.buffer, pointer, bytes.length).set(bytes);
    api.aurora_fetch_result(id, ok ? 1 : 0, pointer, bytes.length);
  } finally {
    api.aur_free(pointer, Math.max(1, bytes.length));
  }
  dirty = true;
}

// The Rust core asks for a page, stylesheet, or image; this function performs
// the only network access in the system. A CORS, TLS, offline, or HTTP failure
// is delivered as a reason, so the core can show its error page.
function hostFetch(id, pointer, length) {
  let absolute = "";
  try {
    const url = decoder.decode(new Uint8Array(api.memory.buffer, pointer, length));
    // A local site uses relative paths; resolve them against the preview URL
    // first, then allow only the two network schemes.
    absolute = new URL(url, window.location.href).href;
    if (!/^https?:/i.test(absolute)) {
      throw new Error("Address invalid: only http and https addresses can be fetched");
    }
  } catch (error) {
    const reason = "Address invalid: " + ((error && error.message) || "bad URL");
    hostLog("fetch failed: " + reason);
    hostStats.lastFetch = { url: String(absolute), ok: false, transport: "none", status: 0, ms: 0, bytes: 0, reason: reason };
    deliverFetch(id, false, encoder.encode(reason));
    return;
  }
  runTransportChain(id, absolute, fetchKind(absolute)).catch(function (error) {
    const reason = "Network error: " + ((error && error.message) || "unexpected fetch failure");
    hostLog("fetch " + absolute + " failed: " + reason);
    deliverFetch(id, false, encoder.encode(reason));
  });
}

// Called by the Rust core from inside a real pointer or key event. Opening the
// URL here keeps the browser's user-gesture rule satisfied. `noopener` hides
// the new window object but still starts a normal browser tab.
function hostOpenExternal(pointer, length) {
  try {
    const url = decoder.decode(new Uint8Array(api.memory.buffer, pointer, length));
    if (!/^https?:/i.test(url)) return;
    externalOpens.push(url);
    window.open(url, "_blank", "noopener,noreferrer");
  } catch (error) {
    /* A blocked popup must not break the desktop. */
  }
}

async function start() {
  try {
    resize();
    // A versioned URL avoids a stale module from a previous deployment in the
    // browser or CDN cache. It is still the same local file.
    const response = await fetch("aurora.wasm?v=" + ASSET_VERSION);
    if (!response.ok) throw new Error("HTTP " + response.status);
    const imports = { env: { host_fetch: hostFetch, host_open_external: hostOpenExternal } };
    const module = await WebAssembly.instantiate(await response.arrayBuffer(), imports);
    api = module.instance.exports;
    for (const name of ["desktop_init", "desktop_tick", "desktop_render", "desktop_pointer", "desktop_key", "desktop_animating", "desktop_status_json", "desktop_browser_html", "desktop_browser_open", "desktop_log", "desktop_relays", "aurora_fetch_result"]) {
      if (typeof api[name] !== "function") throw new Error("the module is missing " + name + "; run make preview");
    }
    api.desktop_init(canvas.width, canvas.height);
    started = true;
    restoreFiles();
    restoreTheme();
    try {
      if (window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
        callString(api.desktop_apply_theme, "motion=off");
      }
    } catch (error) {
      /* The switch is optional; motion stays on. */
    }
    api.os_tick(50);
    installInput();
    canvas.focus({ preventScroll: true });
    schedule();
  } catch (error) {
    api = null;
    boot.textContent = "The desktop did not start: " + error.message +
      ". Build it with make preview and serve this folder over HTTP.";
    boot.style.color = "#ff9acb";
  }
}

// Read-only hook for automated browser checks; it does not render anything.
window.__wsmo = {
  status: function () {
    return status();
  },
  browserHtml: function () {
    if (!api || !api.desktop_browser_html) return "";
    const length = api.desktop_browser_html();
    return decoder.decode(new Uint8Array(api.memory.buffer, api.result_ptr(), length));
  },
  ready: function () {
    return started;
  },
  animating: function () {
    return api ? api.desktop_animating() : 0;
  },
  drawTimes: function () {
    return drawTimes.slice();
  },
  stats: function () {
    return {
      peakHeapBytes: stats.peakHeapBytes,
      peakWasmBytes: stats.peakWasmBytes,
      maxFrameMs: Number(stats.maxFrameMs.toFixed(2)),
      frames: stats.frames,
      slowFrames: stats.slowFrames.slice()
    };
  },
  resetStats: function () {
    stats.peakHeapBytes = 0;
    stats.peakWasmBytes = 0;
    stats.maxFrameMs = 0;
    stats.frames = 0;
    stats.firstFrame = true;
    stats.paused = false;
    stats.skipFrame = false;
    stats.slowFrames = [];
  },
  // Keep the run's peak memory but start a new frame-cost window after a
  // one-time app warm-up. Cold JIT frames are not steady-state interaction.
  resetFrameStats: function () {
    stats.maxFrameMs = 0;
    stats.frames = 0;
    stats.firstFrame = true;
    stats.paused = false;
    stats.skipFrame = false;
    stats.slowFrames = [];
  },
  markPhase: function (name) {
    stats.phase = String(name);
  },
  pauseStats: function () {
    stats.paused = true;
  },
  resumeStats: function () {
    stats.paused = false;
    // The next paint may still be delayed by the screenshot tool. Skip it,
    // then measure normal frames again.
    stats.skipFrame = true;
  },
  externalOpens: function () {
    return externalOpens.slice();
  },
  lastFetch: function () {
    return hostStats.lastFetch ? JSON.parse(JSON.stringify(hostStats.lastFetch)) : null;
  }
};

start();
