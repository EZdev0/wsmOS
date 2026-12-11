"use strict";
const $ = (id) => document.getElementById(id);
const encoder = new TextEncoder();
const decoder = new TextDecoder();
let instance = null;
let exportsRef = null;
let wasmBytes = 0;

function memory() { return new Uint8Array(exportsRef.memory.buffer); }

function writeString(text) {
  const bytes = encoder.encode(text);
  const ptr = exportsRef.aur_alloc(bytes.length);
  new Uint8Array(exportsRef.memory.buffer, ptr, bytes.length).set(bytes);
  return [ptr, bytes.length];
}

function readResult() {
  const ptr = exportsRef.result_ptr();
  const len = exportsRef.result_len();
  return decoder.decode(new Uint8Array(exportsRef.memory.buffer, ptr, len));
}

function callText(fn, text) {
  const [ptr, len] = writeString(text);
  return fn(ptr, len);
}

function exec(line) {
  const [ptr, len] = writeString(line);
  exportsRef.os_exec(ptr, len);
  return readResult();
}

function prompt() {
  return exportsRef.os_prompt() >= 0 ? readResult() : "user@aurora:/home/user$";
}

function refreshStats() {
  try {
    exportsRef.os_stats_json();
    const s = JSON.parse(readResult());
    $("stats").innerHTML = [
      ["Uptime", s.uptime + " s"],
      ["Ticks", s.ticks],
      ["Context switches", s.switches],
      ["Processes", s.procs.length],
      ["VFS entries", s.vfsEntries],
      ["Memory", s.memUsedKib + " / " + s.memTotalKib + " KiB"]
    ].map(([k, v]) => `<div class="stat"><b>${v}</b>${k}</div>`).join("");
  } catch (error) {
    $("stats").innerHTML = "";
  }
}

function append(text) {
  const out = $("out");
  out.textContent += text;
  out.scrollTop = out.scrollHeight;
}

function runCommand(line) {
  if (!line.trim()) return;
  append(prompt() + " " + line + "\n");
  const output = exec(line);
  if (output) append(output.endsWith("\n") ? output : output + "\n");
  $("prompt").textContent = prompt();
  persist();
  refreshStats();
}

function bootTerminal() {
  append("wsmOS Aurora " + readResultAfter(exportsRef.aur_version) + " - Rust core in WebAssembly\n");
  append("This is the shared no_std core, not the x86_64 kernel.\n\n");
  runCommand("uname -a");
  runCommand("help");
  $("prompt").textContent = prompt();
}

function readResultAfter(fn) {
  fn();
  return readResult();
}

function setTab(name) {
  document.querySelectorAll("nav button").forEach((b) => b.setAttribute("aria-selected", String(b.dataset.tab === name)));
  document.querySelectorAll("section").forEach((s) => s.classList.toggle("active", s.id === name));
  if (name === "files") listPath(currentPath);
  if (name === "render") renderPage(currentPage);
  if (name === "about") refreshStats();
}

let currentPath = "/";
let currentPage = "home";
let scroll = 0;

function listPath(path) {
  const [ptr, len] = writeString(path);
  const rc = exportsRef.fs_list(ptr, len);
  if (rc < 0) { $("fileview").textContent = "Cannot list " + path; return; }
  const entries = JSON.parse(readResult());
  currentPath = path;
  $("path").textContent = path;
  const list = $("list");
  list.innerHTML = "";
  entries.sort((a, b) => (b.dir - a.dir) || a.name.localeCompare(b.name));
  for (const entry of entries) {
    const row = document.createElement("div");
    row.className = "row";
    row.innerHTML = `<span class="kind">${entry.dir ? "dir" : "file"}</span><span>${entry.name}</span><span class="size">${entry.dir ? "" : entry.size + " B"}</span>`;
    row.onclick = () => {
      const next = (path === "/" ? "" : path) + "/" + entry.name;
      if (entry.dir) listPath(next);
      else readFile(next);
    };
    list.appendChild(row);
  }
  if (!entries.length) list.innerHTML = '<div class="row"><span class="kind">empty</span><span>No entries.</span></div>';
}

function readFile(path) {
  const [ptr, len] = writeString(path);
  const rc = exportsRef.fs_read(ptr, len);
  if (rc < 0) { $("fileview").textContent = "Cannot read " + path; return; }
  $("fileview").textContent = readResult();
}

function persist() {
  try {
    const len = exportsRef.fs_snapshot();
    const ptr = exportsRef.result_ptr();
    const bytes = new Uint8Array(exportsRef.memory.buffer, ptr, len);
    let binary = "";
    for (let i = 0; i < bytes.length; i += 1) binary += String.fromCharCode(bytes[i]);
    localStorage.setItem("wsmo.vfs.v1", btoa(binary));
    $("saved").textContent = "VFS saved in this browser (" + len + " bytes)";
  } catch (error) {
    $("saved").textContent = "Local storage is unavailable.";
  }
}

function restore() {
  try {
    const saved = localStorage.getItem("wsmo.vfs.v1");
    if (!saved) return false;
    const binary = atob(saved);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
    const ptr = exportsRef.aur_alloc(bytes.length);
    new Uint8Array(exportsRef.memory.buffer, ptr, bytes.length).set(bytes);
    return exportsRef.fs_restore(ptr, bytes.length) === 0;
  } catch (error) {
    return false;
  }
}

function renderPage(name) {
  currentPage = name;
  const builtin = callText(exportsRef.br_builtin, name);
  if (builtin < 0) return;
  const html = readResult();
  const id = exportsRef.br_new();
  const [up, ul] = writeString("about:" + name);
  const [hp, hl] = writeString(html);
  if (exportsRef.br_load_html(id, up, ul, hp, hl) !== 0) return;
  const width = 720;
  const height = 460;
  exportsRef.br_layout(id, width);
  const ptr = exportsRef.br_render(id, width, height, scroll);
  const rgba = new Uint8ClampedArray(exportsRef.memory.buffer.slice(ptr, ptr + width * height * 4));
  const context = $("canvas").getContext("2d");
  context.putImageData(new ImageData(rgba, width, height), 0, 0);
  exportsRef.br_title(id);
  $("docinfo").textContent = readResult() + " - " + width + "x" + height + ", scroll " + scroll + " - rendered by Rust, not the browser engine";
  exportsRef.br_free(id);
}

async function start() {
  try {
    const response = await fetch("aurora.wasm");
    const bytes = await response.arrayBuffer();
    wasmBytes = bytes.byteLength;
    const module = await WebAssembly.instantiate(bytes, {});
    instance = module.instance;
    exportsRef = instance.exports;
    $("note").innerHTML = "The Rust module is running (" + wasmBytes.toLocaleString() + " bytes). This is the shared <code>no_std</code> core, not the x86_64 kernel. It loads only its own files and makes no third-party request.";
    const restored = restore();
    if (restored) {
      $("note").textContent += " A saved VFS snapshot from this browser was restored.";
    }
    bootTerminal();
    listPath("/home/user");
    renderPage("home");
    refreshStats();
    setInterval(() => { exportsRef.os_tick(1); refreshStats(); }, 1000);
  } catch (error) {
    $("note").innerHTML = '<span class="err">The WebAssembly module did not load: ' + error + '. Build it with <code>make preview</code> and serve this folder over HTTP.</span>';
  }
}

document.querySelectorAll("nav button").forEach((b) => b.onclick = () => setTab(b.dataset.tab));
document.querySelectorAll("[data-cmd]").forEach((b) => b.onclick = () => runCommand(b.dataset.cmd));
document.querySelectorAll("[data-page]").forEach((b) => b.onclick = () => { scroll = 0; renderPage(b.dataset.page); });
$("form").onsubmit = (event) => {
  event.preventDefault();
  const line = $("cmd").value;
  $("cmd").value = "";
  runCommand(line);
};
$("up").onclick = () => {
  if (currentPath === "/") return;
  const parts = currentPath.split("/").filter(Boolean);
  parts.pop();
  listPath("/" + parts.join("/"));
};
$("home").onclick = () => listPath("/home/user");
$("save").onclick = () => {
  const [ptr, len] = writeString("/home/user/note.txt");
  const text = $("editor").value + "\n";
  const [dp, dl] = writeString(text);
  if (exportsRef.fs_write(ptr, len, dp, dl) === 0) {
    $("saved").textContent = "Saved /home/user/note.txt";
    persist();
    listPath(currentPath);
  } else {
    $("saved").textContent = "Cannot write /home/user/note.txt";
  }
};
$("scrollup").onclick = () => { scroll = Math.max(0, scroll - 160); renderPage(currentPage); };
$("scrolldown").onclick = () => { scroll += 160; renderPage(currentPage); };
start();
