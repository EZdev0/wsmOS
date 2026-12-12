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
const ASSET_VERSION = "19";
let api = null;
let dirty = true;
let lastDraw = 0;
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
  }
  const pixels = new Uint8ClampedArray(api.memory.buffer, pointer, width * height * 4);
  context.putImageData(new ImageData(pixels, width, height), 0, 0);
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
  drawTimes.push(performance.now() - started);
  if (drawTimes.length > 600) drawTimes.shift();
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
    "PageUp", "PageDown", "Home", "End", " "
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
  let url = "";
  try {
    url = decoder.decode(new Uint8Array(api.memory.buffer, pointer, length));
    // A local site uses relative paths; resolve them against the preview URL
    // first, then allow only the two network schemes.
    const absolute = new URL(url, window.location.href).href;
    if (!/^https?:/i.test(absolute)) throw new Error("Only http and https addresses can be fetched");
    fetch(absolute, { credentials: "same-origin", redirect: "follow" })
      .then(async function (response) {
        if (!response.ok) {
          throw new Error("HTTP " + response.status + " " + response.statusText);
        }
        const body = new Uint8Array(await response.arrayBuffer());
        deliverFetch(id, true, body);
      })
      .catch(function (error) {
        const reason = error instanceof TypeError
          ? "Failed to fetch (network, CORS, TLS, DNS, or offline)"
          : (error && error.message) || "Failed to fetch (network, CORS, TLS, DNS, or offline)";
        deliverFetch(id, false, encoder.encode(reason));
      });
  } catch (error) {
    const reason = (error && error.message) || "Invalid address";
    deliverFetch(id, false, encoder.encode(reason));
  }
}

async function start() {
  try {
    resize();
    // A versioned URL avoids a stale module from a previous deployment in the
    // browser or CDN cache. It is still the same local file.
    const response = await fetch("aurora.wasm?v=" + ASSET_VERSION);
    if (!response.ok) throw new Error("HTTP " + response.status);
    const imports = { env: { host_fetch: hostFetch } };
    const module = await WebAssembly.instantiate(await response.arrayBuffer(), imports);
    api = module.instance.exports;
    for (const name of ["desktop_init", "desktop_tick", "desktop_render", "desktop_pointer", "desktop_key", "desktop_animating", "desktop_status_json", "desktop_browser_open", "aurora_fetch_result"]) {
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
  ready: function () {
    return started;
  },
  animating: function () {
    return api ? api.desktop_animating() : 0;
  },
  drawTimes: function () {
    return drawTimes.slice();
  }
};

start();
