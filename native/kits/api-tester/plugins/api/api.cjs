"use strict";
/*
 * An API tester, as a plugin for the Lean editor.
 *
 * A plugin is an ordinary program. It never draws anything. It reads one JSON message per line
 * from its input (what the person did) and writes one JSON message per line to its output (what
 * to show). The editor does the drawing.
 *
 * This plugin fills two blocks:
 *
 *   requests   the saved requests, on the left
 *   reply      a Send button and what the server answered, on the right
 *
 * A request is written in the editor block, in the plain text format that other tools use too
 * (a .http file). One file may hold several requests, parted by a line that starts with ###:
 *
 *     @host = https://api.example.com
 *
 *     ### Make a user
 *     POST {{host}}/users
 *     Content-Type: application/json
 *
 *     { "name": "Ravi" }
 *
 * "Saved requests" are simply those files: in the folder that is open, or, when the tester is
 * used as an app of its own, in the folder the editor gives this plugin to keep things in.
 * Nothing is sent anywhere until Send is pressed.
 *
 * The file ends in .cjs so that Node reads it the same way wherever the kit is put (a .js file
 * is read differently when a folder above it happens to hold a package.json that says so).
 */

const crypto = require("node:crypto");
const fs = require("node:fs");
const http = require("node:http");
const os = require("node:os");
const path = require("node:path");
const readline = require("node:readline");

const PATIENCE = 30_000; // how long a server gets to answer, in milliseconds
const MOST_BYTES = 10 * 1024 * 1024; // more of a reply than this is not read
const MOST_LINES = 1500; // more lines of a reply than this are not put on screen
const MOST_FILES = 200; // more request files than this are not listed
const MOST_LOOKED = 5000; // more folder entries than this are not looked at
const DEEPEST = 5; // folders inside folders, this far down
const SKIPPED = new Set(["node_modules", "target", "dist", "build", "venv", "__pycache__"]);

// ---------------------------------------------------------------- reading a .http file

/**
 * Reads the text of a .http file.
 *
 * Returns { requests, variables }. A request is
 * { name, line, method, url, headers: [[name, value]], body, problem }, with `line` counted
 * from 1. `variables` are the "@name = value" lines of the file.
 */
function parse(text) {
  const variables = {};
  const requests = [];
  const fresh = (name) => ({ name, line: 0, method: "", url: "", headers: [], bodyLines: [], inBody: false, problem: "" });
  let now = fresh("");
  const finish = () => {
    if (now.url) {
      const lines = now.bodyLines;
      while (lines.length && lines[lines.length - 1].trim() === "") lines.pop();
      requests.push({ name: now.name, line: now.line, method: now.method, url: now.url, headers: now.headers, body: lines.join("\n"), problem: now.problem });
    }
  };

  text.split(/\r?\n/).forEach((raw, index) => {
    const line = raw.trim();
    // "###" ends one request and begins the next; what follows on the line is its name.
    if (line.startsWith("###")) {
      finish();
      now = fresh(line.slice(3).trim());
      return;
    }
    if (now.inBody) {
      now.bodyLines.push(raw);
      return;
    }
    const isComment = line.startsWith("#") || line.startsWith("//");
    if (!now.url) {
      // Before the request itself: empty lines, comments, and "@name = value".
      const variable = /^@([\w.-]+)\s*=\s*(.*)$/.exec(line);
      const named = /^(?:#|\/\/)\s*@name\s+(.+)$/.exec(line);
      if (variable) variables[variable[1]] = variable[2].trim();
      else if (named) now.name = named[1].trim();
      else if (line !== "" && !isComment) {
        // The request line: "POST https://...", or only the address, which means GET.
        const words = line.split(/\s+/);
        const hasMethod = words.length > 1 && /^[A-Za-z]+$/.test(words[0]);
        now.method = hasMethod ? words[0].toUpperCase() : "GET";
        now.url = hasMethod ? words[1] : words[0];
        now.line = index + 1;
      }
      return;
    }
    // After the request line: headers, up to the first empty line. Then comes the body.
    if (line === "") now.inBody = true;
    else if (isComment) return;
    else if (/^[?&]/.test(line)) now.url += line; // a long address, carried on over lines
    else if (line.indexOf(":") > 0) now.headers.push([line.slice(0, line.indexOf(":")).trim(), line.slice(line.indexOf(":") + 1).trim()]);
    else if (!now.problem) now.problem = `Line ${index + 1} is not a header. A header looks like "Accept: application/json".`;
  });
  finish();
  return { requests, variables };
}

/** Reads "NAME=value" lines, as in a .env file: a place for keys that do not belong in a request file. */
function parseEnv(text) {
  const variables = {};
  for (const raw of text.split(/\r?\n/)) {
    const found = /^\s*(?:export\s+)?([\w.-]+)\s*=\s*(.*)$/.exec(raw);
    if (!found || raw.trim().startsWith("#")) continue;
    const value = found[2].trim();
    const quoted = /^(["'])(.*)\1$/.exec(value);
    variables[found[1]] = quoted ? quoted[2] : value;
  }
  return variables;
}

/**
 * Puts values in the place of every {{name}}. Names that have no value are added to `missing`
 * and left as they are.
 */
function fill(text, variables, missing, depth = 0) {
  return text.replace(/\{\{\s*([^{}]+?)\s*\}\}/g, (whole, name) => {
    if (name === "$timestamp") return String(Math.floor(Date.now() / 1000));
    if (name === "$guid") return crypto.randomUUID();
    if (Object.hasOwn(variables, name) && depth < 10) {
      // A value may itself use other names: "@users = {{host}}/users".
      return fill(String(variables[name]), variables, missing, depth + 1);
    }
    missing.add(name);
    return whole;
  });
}

/**
 * Makes a request ready to send: names filled in, the address checked.
 * Returns { method, url, headers, body } or { problem }.
 */
function ready(request, variables) {
  if (request.problem) return { problem: request.problem };
  const missing = new Set();
  let url = fill(request.url, variables, missing);
  const headers = request.headers.map(([name, value]) => [fill(name, variables, missing), fill(value, variables, missing)]);
  const body = fill(request.body, variables, missing);
  if (missing.size) {
    const names = [...missing];
    return { problem: `${names.map((name) => `{{${name}}}`).join(", ")} ${names.length === 1 ? "has" : "have"} no value. Add a line like "@${names[0]} = ..." at the top of the file.` };
  }
  // An address without "https://" is given one; a server on this computer is spoken to plainly.
  if (!/^[a-z][a-z0-9+.-]*:\/\//i.test(url)) url = (/^(localhost|127\.|\[::1\])/i.test(url) ? "http://" : "https://") + url;
  let address;
  try {
    address = new URL(url);
  } catch {
    return { problem: `This is not an address: ${url}` };
  }
  if (address.protocol !== "http:" && address.protocol !== "https:") return { problem: `Only http and https addresses can be asked: ${url}` };
  return { method: request.method, url: address.href, headers, body };
}

// ---------------------------------------------------------------- reading a reply

/** The size of something in bytes, said the way people say it. */
function sizeOf(bytes) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

/**
 * Turns the bytes of a reply into lines to show. JSON is laid out with one field per line.
 * Returns { lines, ending } for text ("json", "html", "xml" or "txt"), or { lines: null } when
 * the bytes are not text (a picture, a download).
 */
function readable(bytes, type) {
  let text;
  try {
    const charset = /charset=["']?([\w-]+)/i.exec(type);
    text = new TextDecoder(charset ? charset[1] : "utf-8", { fatal: true }).decode(bytes);
  } catch {
    return { lines: null, ending: "bin" };
  }
  if (text.includes("\u0000")) return { lines: null, ending: "bin" };
  let ending = "txt";
  if (type.includes("json") || /^\s*[{[]/.test(text)) {
    try {
      text = JSON.stringify(JSON.parse(text), null, 2);
      ending = "json";
    } catch {
      // It only looked like JSON: shown as it came.
    }
  } else if (type.includes("html")) ending = "html";
  else if (type.includes("xml")) ending = "xml";
  return { lines: text.split(/\r?\n/), ending, text };
}

/** Why a request got no reply, in words that help. */
function why(problem, reason) {
  if (reason === "stopped") return "Stopped.";
  if (reason === "late") return `No reply after ${PATIENCE / 1000} seconds.`;
  const cause = problem && problem.cause;
  if (cause && cause.code === "ENOTFOUND") return `There is no server with that name: ${cause.hostname || ""}`.trim();
  if (cause && cause.code === "ECONNREFUSED") return "Nothing answers at that address (the connection was refused). Is the server running?";
  if (cause && cause.message) return `Could not reach the server: ${cause.message}`;
  return `Could not send: ${problem && problem.message ? problem.message : problem}`;
}

/** Sends one request and returns what came of it. `stopper` can end the wait. */
async function ask(made, stopper) {
  const began = performance.now();
  const headers = new Headers();
  for (const [name, value] of made.headers) headers.append(name, value);
  const response = await fetch(made.url, { method: made.method, headers, body: made.body === "" ? undefined : made.body, redirect: "follow", signal: stopper.signal });
  // The reply is read up to a size; a download without end must not fill the memory.
  const chunks = [];
  let size = 0;
  let cut = false;
  if (response.body) {
    const reader = response.body.getReader();
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      chunks.push(value);
      size += value.length;
      if (size > MOST_BYTES) {
        cut = true;
        await reader.cancel().catch(() => {});
        break;
      }
    }
  }
  const bytes = Buffer.concat(chunks).subarray(0, MOST_BYTES);
  const type = (response.headers.get("content-type") || "").toLowerCase();
  return {
    status: `${response.status} ${response.statusText || http.STATUS_CODES[response.status] || ""}`.trim(),
    took: Math.round(performance.now() - began),
    size: bytes.length,
    cut,
    type: type.split(";")[0],
    movedTo: response.redirected ? response.url : "",
    headers: [...response.headers.entries()],
    bytes,
    ...readable(bytes, type),
  };
}

// ---------------------------------------------------------------- the plugin itself

function main() {
  let home = null; // the folder the request files are in; null until the editor has said
  let data = null; // the folder that belongs to this plugin
  const started = new Set(); // the blocks that are on screen
  let files = []; // [{ file, requests, variables }]: every request file and what is in it
  let listed = []; // [{ file, request, variables }]: every request; a list item's id counts through these
  let chosen = null; // { file, number }: the request that Send sends
  const replies = new Map(); // what each request was last answered, by file and number
  let sending = null; // { key, stopper, reason } while a reply is waited for
  let showHeaders = false;
  let trouble = "";
  let over = false; // the editor has closed the conversation

  /** Sends one message to the editor: one line of JSON. */
  const say = (message) => process.stdout.write(JSON.stringify(message) + "\n");
  /** Ends the program, once everything said so far has been written out. */
  const leave = () => process.stdout.write("", () => process.exit(0));
  const keyOf = (pick) => (pick ? `${pick.file}#${pick.number}` : "");
  const tilde = (folder) => (folder.startsWith(os.homedir() + path.sep) ? "~" + folder.slice(os.homedir().length) : folder);
  const real = (file) => {
    try {
      return fs.realpathSync(file);
    } catch {
      return path.resolve(file);
    }
  };

  /** Every request file under the folder, in the order of their names. */
  function findFiles() {
    const found = [];
    let looked = 0;
    const visit = (folder, depth) => {
      let entries;
      try {
        entries = fs.readdirSync(folder, { withFileTypes: true });
      } catch {
        return;
      }
      entries.sort((a, b) => a.name.localeCompare(b.name));
      for (const entry of entries) {
        if (++looked > MOST_LOOKED || found.length >= MOST_FILES) return;
        if (entry.name.startsWith(".")) continue;
        const full = path.join(folder, entry.name);
        if (entry.isDirectory()) {
          if (depth < DEEPEST && !SKIPPED.has(entry.name)) visit(full, depth + 1);
        } else if (entry.isFile() && /\.(http|rest)$/i.test(entry.name)) found.push(full);
      }
    };
    if (home) visit(home, 0);
    return found;
  }

  /** Reads the request files again. The chosen request stays chosen when it is still there. */
  function load() {
    files = [];
    listed = [];
    for (const file of findFiles()) {
      let text;
      try {
        if (fs.statSync(file).size > 1024 * 1024) continue;
        text = fs.readFileSync(file, "utf8");
      } catch {
        continue;
      }
      const { requests, variables } = parse(text);
      files.push({ file, requests, variables });
      requests.forEach((request, number) => listed.push({ file, number, request, variables }));
    }
    if (chosen && !listed.some((one) => one.file === chosen.file && one.number === chosen.number)) {
      // Its file is gone or holds fewer requests now: the first one of that file, if any.
      const sameFile = listed.find((one) => one.file === chosen.file);
      chosen = sameFile ? { file: sameFile.file, number: sameFile.number } : null;
    }
    if (!chosen && listed.length) chosen = { file: listed[0].file, number: listed[0].number };
  }

  const chosenOne = () => (chosen ? listed.find((one) => one.file === chosen.file && one.number === chosen.number) : undefined);

  /** How a request is named in the list: its method, then its name or its address. */
  function label(request) {
    const address = request.url.replace(/^[a-z]+:\/\//i, "");
    return `${request.method}  ${request.name || (address.length > 60 ? address.slice(0, 59) + "…" : address)}`;
  }

  function showRequests(emptyTheInput) {
    if (!started.has("requests")) return;
    const fresh = { input: "Name of a new request…", id: "new" };
    if (emptyTheInput) fresh.value = ""; // without "value", what the person has typed so far stays
    const shapes = [{ row: [fresh, { button: "New", id: "create" }] }];
    const items = [];
    files.forEach((entry, position) => {
      items.push({ item: path.relative(home, entry.file), icon: "file", id: `file-${position}` });
      if (!entry.requests.length) items.push({ text: "No request in this file yet.", quiet: true });
      listed.forEach((one, number) => {
        if (one.file !== entry.file) return;
        const isChosen = chosen && chosen.file === one.file && chosen.number === one.number;
        items.push({ item: label(one.request), icon: isChosen ? "play" : "dot", id: number });
      });
    });
    if (items.length) shapes.push({ list: items });
    else shapes.push({ text: "No requests yet. Type a name above and press Enter.", quiet: true });
    if (home) shapes.push({ text: `Kept as .http files in ${tilde(home)}`, quiet: true });
    say({ show: shapes, block: "requests" });
  }

  function showReply() {
    if (!started.has("reply")) return;
    const one = chosenOne();
    if (typeof fetch !== "function") {
      say({ show: [{ text: `Sending needs Node 18 or newer. This is Node ${process.versions.node}.` }], block: "reply" });
      return;
    }
    if (!one) {
      say({ show: [{ text: "Pick a request on the left, or make a new one.", quiet: true }], block: "reply" });
      return;
    }
    const asked = `${one.request.method} ${one.request.url}`;
    const shapes = [{ row: [{ button: sending ? "Stop" : "Send", id: "send" }] }, { text: asked }];
    const reply = replies.get(keyOf(chosen));
    if (sending && sending.key === keyOf(chosen)) shapes.push({ text: "Waiting for the reply…", quiet: true });
    else if (sending) shapes.push({ text: "Another request is still waiting for its reply.", quiet: true });
    else if (!reply) shapes.push({ text: "Not sent yet. Save the file, then press Send.", quiet: true });
    else if (reply.problem) shapes.push({ text: reply.problem });
    else {
      shapes.push({ text: `${reply.status}  ·  ${reply.took} ms  ·  ${sizeOf(reply.size)}${reply.type ? "  ·  " + reply.type : ""}` });
      if (reply.movedTo) shapes.push({ text: `Sent on to ${reply.movedTo}`, quiet: true });
      const buttons = [{ button: showHeaders ? "Show the body" : `Show the headers (${reply.headers.length})`, id: "view" }];
      if (reply.size) buttons.push({ button: reply.lines ? "Open in the editor" : "Save to a file", id: "keep" });
      shapes.push({ row: buttons });
      if (showHeaders) shapes.push({ list: reply.headers.map(([name, value]) => ({ text: `${name}: ${value}` })) });
      else if (!reply.size) shapes.push({ text: "The reply has no body.", quiet: true });
      else if (!reply.lines) shapes.push({ text: "The body is not text, so it is not shown here.", quiet: true });
      else {
        // An empty line is shown as a space, so that it keeps its height.
        const lines = reply.lines.slice(0, MOST_LINES).map((line) => ({ text: line.replace(/\t/g, "    ").slice(0, 2000) || " " }));
        shapes.push({ list: lines });
        if (reply.lines.length > MOST_LINES) shapes.push({ text: `${reply.lines.length - MOST_LINES} more lines are not shown. "Open in the editor" has all of them.`, quiet: true });
      }
      if (reply.cut) shapes.push({ text: `Only the first ${sizeOf(MOST_BYTES)} of the reply were read.`, quiet: true });
      if (reply.asked !== asked) shapes.push({ text: "This reply is from before the request was changed.", quiet: true });
    }
    say({ show: shapes, block: "reply" });
  }

  function showAll(emptyTheInput = false) {
    showRequests(emptyTheInput);
    showReply();
    const count = listed.length;
    say({ status: trouble || (count ? `${count} request${count === 1 ? "" : "s"}` : "") });
  }

  /** Makes a new request file with that name and opens it; a file that is there already is only opened. */
  function create(name) {
    name = name.trim();
    if (!name) return false;
    if (!home) {
      trouble = "There is no folder to keep requests in.";
      return false;
    }
    let fileName = name.replace(/[/\\:*?"<>|\u0000-\u001f]/g, " ").trim().replace(/^\.+/, "").replace(/\s+/g, "-").slice(0, 80) || "request";
    if (!/\.(http|rest)$/i.test(fileName)) fileName += ".http";
    const file = path.join(home, fileName);
    try {
      fs.mkdirSync(home, { recursive: true });
      // "wx": only when there is no such file yet. A file of that name is never written over.
      fs.writeFileSync(file, `### ${name}\nGET https://example.com\n`, { flag: "wx" });
    } catch (problem) {
      if (problem.code !== "EEXIST") {
        trouble = `Could not make the file: ${problem.message}`;
        return false;
      }
    }
    load();
    const first = listed.find((one) => one.file === file);
    if (first) chosen = { file, number: first.number };
    say({ open: file, line: first ? first.request.line : 1 });
    return true;
  }

  /** Sends the chosen request, as it is in its file on disk. */
  async function send() {
    load(); // the file may have been saved since it was last read
    const one = chosenOne();
    if (!one) return showAll();
    const key = keyOf(chosen);
    // Keys and tokens are best kept out of request files: a .env file next to them is read too.
    let kept = {};
    for (const folder of new Set([home, path.dirname(one.file)])) {
      try {
        kept = { ...parseEnv(fs.readFileSync(path.join(folder, ".env"), "utf8")), ...kept };
      } catch {
        // No such file: nothing kept there.
      }
    }
    const made = ready(one.request, { ...kept, ...one.variables });
    if (made.problem) {
      replies.set(key, { problem: made.problem });
      return showAll();
    }
    const mine = { key, stopper: new AbortController(), reason: "" };
    sending = mine;
    const alarm = setTimeout(() => {
      mine.reason = "late";
      mine.stopper.abort();
    }, PATIENCE);
    showAll();
    let reply;
    try {
      reply = await ask(made, mine.stopper);
      reply.asked = `${one.request.method} ${one.request.url}`;
    } catch (problem) {
      reply = { problem: why(problem, mine.reason) };
    }
    clearTimeout(alarm);
    sending = null;
    // Replies are kept for as long as the tester is open, but not without end: the oldest go.
    replies.delete(key);
    replies.set(key, reply);
    while (replies.size > 20) replies.delete(replies.keys().next().value);
    showHeaders = false;
    showAll();
    if (over) leave();
  }

  /** Writes the last reply to a file. Text is then opened in the editor block. */
  function keep() {
    const reply = replies.get(keyOf(chosen));
    if (!reply || reply.problem) return;
    const folder = data || os.tmpdir();
    const file = path.join(folder, `reply.${reply.ending}`);
    try {
      fs.mkdirSync(folder, { recursive: true });
      fs.writeFileSync(file, reply.lines ? reply.text : reply.bytes);
    } catch (problem) {
      trouble = `Could not write the reply: ${problem.message}`;
      return;
    }
    if (reply.lines) say({ open: file });
    else trouble = `The reply is in ${tilde(file)}`;
  }

  function handle(event) {
    const kind = event.event;
    const id = event.id;
    trouble = "";
    if (kind === "start") {
      if (!started.size) {
        data = event.data || null;
        // The folder that is open holds the requests. Opened on no folder in particular (the
        // whole disk, or the home folder), the tester keeps them in its own folder.
        const project = event.project ? real(event.project) : "";
        const isAPlace = project && project !== path.parse(project).root && project !== real(os.homedir());
        home = isAPlace ? project : data ? real(data) : null;
      }
      started.add(event.block);
      load();
    } else if (kind === "input" && id === "new") {
      return showAll(create(event.text || ""));
    } else if (kind === "click" && id === "create") {
      return showAll(create((event.inputs || {}).new || ""));
    } else if (kind === "click" && id === "send") {
      if (sending) {
        sending.reason = "stopped";
        sending.stopper.abort();
        return;
      }
      send();
      return;
    } else if (kind === "click" && id === "view") {
      showHeaders = !showHeaders;
    } else if (kind === "click" && id === "keep") {
      keep();
    } else if (kind === "click" && typeof id === "number" && listed[id]) {
      // A request in the list: it is the one Send sends now, and the editor shows where it is.
      chosen = { file: listed[id].file, number: listed[id].number };
      showHeaders = false;
      say({ open: chosen.file, line: listed[id].request.line });
    } else if (kind === "click" && typeof id === "string" && id.startsWith("file-") && files[Number(id.slice(5))]) {
      say({ open: files[Number(id.slice(5))].file });
    } else if (kind === "save") {
      const saved = real(String(event.file || ""));
      if (!/\.(http|rest)$/i.test(saved)) return;
      load();
      // The file just saved is the one being worked on: Send means a request of that file.
      const first = listed.find((one) => one.file === saved);
      if (first && (!chosen || chosen.file !== saved)) chosen = { file: saved, number: first.number };
    } else {
      return; // an event this plugin has no use for
    }
    showAll();
  }

  const input = readline.createInterface({ input: process.stdin });
  input.on("line", (line) => {
    let event;
    try {
      event = JSON.parse(line);
    } catch {
      return;
    }
    if (event && typeof event === "object") handle(event);
  });
  // The editor closing the conversation ends the program, after a reply that is on its way.
  input.on("close", () => {
    over = true;
    if (!sending) leave();
  });
}

if (require.main === module) main();
else module.exports = { parse, parseEnv, fill, ready, readable, sizeOf, why };
