/**
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

// Compares the shell lookup and the environment of a login shell of both
// builds with the same steps (specs/011-main-shell-env/research.md, R7 and R8).
//
// usage (from the repo root): node specs/011-main-shell-env/measure-shell-env.mjs <mode> [runs]
//   lookup       the answers of look-up-terminal-shell to the seven texts of
//                R7, compared by digest, and the times of 20 requests of the
//                default shell, a shell by name and one by path, per run and
//                build (SC-001, SC-002); runs defaults to 5
//   environment  the environment of a login shell of zsh, bash, fish when it
//                is installed, and four shells that fail, as the Tauri build
//                dumps it and as the Electron build's Shell.getEnvironment()
//                gives it; and the Tauri log and data directory searched for
//                the values the startup files export (SC-006, SC-007)
// env: ELECTRON_APP (default freelens/dist/mac-arm64/Freelens.app),
//      TAURI_APP (default the dmg of freelens-tauri/src-tauri/target/release/bundle/dmg),
//      BUILDS (default "electron,tauri"),
//      CASES (environment only, default every case: zsh,bash,fish,missing,exit-1,no-marks,hangs)
//
// Every run has a data directory of its own whose user store syncs no
// kubeconfig, and both builds start with KUBECONFIG="".

import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import os from "node:os";
import path from "node:path";

const require = createRequire(path.resolve("freelens/package.json"));
const { chromium, _electron } = require("playwright");

const [mode, runsArg] = process.argv.slice(2);
if (!["lookup", "environment"].includes(mode)) {
  console.error("usage: measure-shell-env.mjs <lookup|environment> [runs]");
  process.exit(2);
}
const runs = Number(runsArg ?? 5);
const builds = (process.env.BUILDS ?? "electron,tauri").split(",");
const electronApp = path.resolve(process.env.ELECTRON_APP ?? "freelens/dist/mac-arm64/Freelens.app");
const tauriSource =
  process.env.TAURI_APP ??
  path.join(
    "freelens-tauri/src-tauri/target/release/bundle/dmg",
    readdirSync("freelens-tauri/src-tauri/target/release/bundle/dmg").find((name) => name.endsWith(".dmg")) ?? "",
  );
const workdir = mkdtempSync(path.join(os.tmpdir(), "measure-shell-env-"));
console.log(`workdir=${workdir}`);

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const median = (values) => {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.floor(sorted.length / 2)];
};
async function until(fn, timeoutMs, what) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    const value = await Promise.resolve()
      .then(fn)
      .catch(() => undefined);
    if (value) return value;
    await sleep(50);
  }
  throw new Error(`timeout: ${what}`);
}

/** The texts of research R7, in its order; the Tauri page holds the same. */
const TEXTS = ["", "zsh", "/bin/zsh", "freelens-no-such-shell", "/etc/hosts", "/usr/bin", "/nonexistent/freelens-sh"];
const TIMED = [
  ["d", ""],
  ["n", "zsh"],
  ["p", "/bin/zsh"],
];
const SAMPLES = 20;

/** The digest of research R7, the same function as `answerDigest` of the Tauri page. */
function answerDigest(answer) {
  const text = JSON.stringify([answer.shell, answer.path ?? null, Object.keys(answer).sort()]);
  let hash = 0x811c9dc5;
  for (const byte of new TextEncoder().encode(text)) {
    hash ^= byte;
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return hash.toString(16).padStart(8, "0");
}

const userStore = (preferences = {}) => JSON.stringify({ preferences: { syncKubeconfigEntries: [], ...preferences } });

/** A copy of the Tauri app, from its dmg or its bundle. */
let tauriCopy;
function tauriBundle() {
  if (tauriCopy) return tauriCopy;
  if (!tauriSource.endsWith(".dmg")) return (tauriCopy = path.resolve(tauriSource));
  const mount = path.join(workdir, "mnt");
  mkdirSync(mount);
  execFileSync("hdiutil", ["attach", "-nobrowse", "-readonly", "-mountpoint", mount, tauriSource]);
  const app = readdirSync(mount).find((name) => name.endsWith(".app"));
  tauriCopy = path.join(workdir, app);
  execFileSync("ditto", [path.join(mount, app), tauriCopy]);
  execFileSync("hdiutil", ["detach", mount]);
  return tauriCopy;
}

// ---------------------------------------------------------------------------
// The builds

/** Starts the Tauri build; `marks` maps a mark's name to its wall clock, `lines` holds its output. */
function startTauri(dir, { args = [], env = {}, preferences = {} } = {}) {
  const data = path.join(dir, "data");
  mkdirSync(data, { recursive: true });
  writeFileSync(path.join(data, "lens-user-store.json"), userStore(preferences));
  const marks = new Map();
  const lines = [];
  const child = spawn(path.join(tauriBundle(), "Contents/MacOS/freelens-spike"), [`--data-dir=${data}`, ...args], {
    stdio: ["ignore", "pipe", "pipe"],
    env: { ...process.env, KUBECONFIG: "", ...env },
  });
  let buffer = "";
  const read = (chunk) => {
    buffer += chunk;
    const parts = buffer.split("\n");
    buffer = parts.pop();
    for (const line of parts) {
      lines.push(line);
      const mark = /^Mark "(.+)-(\d{13})"$/.exec(line);
      if (mark && !marks.has(mark[1])) marks.set(mark[1], Number(mark[2]));
    }
  };
  child.stdout.on("data", read);
  child.stderr.on("data", read);
  return { child, data, lines, marks, stop: async () => (child.kill(), sleep(1500)) };
}

/** Starts the Electron build and reaches its main window over CDP, as spec 010's script does. */
async function startElectron(dir) {
  const data = path.join(dir, "data");
  mkdirSync(path.join(data, "Freelens"), { recursive: true });
  writeFileSync(path.join(data, "Freelens/lens-user-store.json"), userStore());
  const port = 9300 + Math.floor(Math.random() * 500);
  const child = spawn(
    path.join(electronApp, "Contents/MacOS/Freelens"),
    [`--user-data-dir=${data}/userdata`, `--remote-debugging-port=${port}`],
    { env: { ...process.env, FREELENS_INTEGRATION_TESTING_DIR: data, KUBECONFIG: "" }, stdio: "ignore" },
  );
  const browser = await until(() => chromium.connectOverCDP(`http://127.0.0.1:${port}`), 30_000, "electron CDP");
  const page = await until(
    async () =>
      browser
        .contexts()
        .flatMap((context) => context.pages())
        .find((candidate) => candidate.url().startsWith("https://renderer.freelens.app")),
    60_000,
    "electron page",
  );
  await page.waitForFunction(() => Boolean(window.freelensViewBridge?.ipcRenderer), undefined, { timeout: 60_000 });
  return {
    page,
    stop: async () => {
      await browser.close().catch(() => {});
      child.kill();
      await sleep(3000);
      try {
        execFileSync("pkill", ["-9", "-f", "--", `${data}/`]);
      } catch {
        // nothing left to kill
      }
    },
  };
}

// ---------------------------------------------------------------------------
// lookup (SC-001, SC-002)

/** The requests of the Tauri page's scenario, sent through the Electron build's renderer IPC. */
async function electronLookup(page) {
  return page.evaluate(
    async ({ texts, timed, samples }) => {
      const invoke = (text) => window.freelensViewBridge.ipcRenderer.invoke("look-up-terminal-shell", text);
      await invoke("");
      const answers = [];
      for (const text of texts) {
        answers.push(await invoke(text).catch((error) => ({ error: String(error) })));
      }
      const times = {};
      for (const [kind, text] of timed) {
        times[kind] = [];
        for (let sample = 0; sample < samples; sample++) {
          const sent = performance.now();
          await invoke(text);
          times[kind].push(Math.round((performance.now() - sent) * 1000));
        }
      }
      return { answers, times };
    },
    { texts: TEXTS, timed: TIMED, samples: SAMPLES },
  );
}

async function tauriLookup(dir) {
  const build = startTauri(dir, { args: ["--scenario=shell-lookup"] });
  try {
    await until(() => build.marks.has("sl-done"), 120_000, "sl-done");
  } finally {
    await build.stop();
  }
  const digests = [];
  const times = { d: [], n: [], p: [] };
  for (const name of build.marks.keys()) {
    const answer = /^sl-r-(\d)-([0-9a-f]{8}|error)$/.exec(name);
    if (answer) digests[Number(answer[1]) - 1] = answer[2];
    const time = /^sl-([dnp])-\d\d-u(\d+)$/.exec(name);
    if (time) times[time[1]].push(Number(time[2]));
  }
  return { digests, times };
}

async function lookup() {
  const times = { electron: { d: [], n: [], p: [] }, tauri: { d: [], n: [], p: [] } };
  let differences = 0;
  for (let run = 1; run <= runs; run++) {
    const answers = {};
    for (const build of builds) {
      const dir = path.join(workdir, `lookup-${build}-${run}`);
      if (build === "electron") {
        const electron = await startElectron(dir);
        try {
          const result = await electronLookup(electron.page);
          answers.electron = result.answers;
          for (const kind of Object.keys(result.times)) times.electron[kind].push(...result.times[kind]);
        } finally {
          await electron.stop();
        }
      } else {
        const result = await tauriLookup(dir);
        answers.tauri = result.digests;
        for (const kind of Object.keys(result.times)) times.tauri[kind].push(...result.times[kind]);
      }
    }
    if (answers.electron && answers.tauri) {
      TEXTS.forEach((text, index) => {
        const electron = answers.electron[index];
        const expected = electron.error ? "error" : answerDigest(electron);
        if (expected !== answers.tauri[index]) {
          differences++;
          console.log(
            `run ${run}, text ${JSON.stringify(text)}: Electron ${JSON.stringify(electron)} (${expected}), Tauri ${answers.tauri[index]}`,
          );
        }
      });
    }
    console.log(`run ${run}: done`);
  }
  console.log("\ncase      build     samples  median µs  mean µs");
  for (const [kind, label] of [
    ["d", "default"],
    ["n", "by name"],
    ["p", "by path"],
  ]) {
    for (const build of builds) {
      const values = times[build][kind];
      if (!values.length) continue;
      const mean = Math.round(values.reduce((sum, value) => sum + value, 0) / values.length);
      console.log(
        `${label.padEnd(9)} ${build.padEnd(9)} ${String(values.length).padStart(7)}  ${String(median(values)).padStart(9)}  ${String(mean).padStart(7)}`,
      );
    }
  }
  console.log(differences ? `\nanswers: ${differences} differences` : "\nanswers: equal in every run");
  if (differences) process.exitCode = 1;
}

// ---------------------------------------------------------------------------
// environment (SC-006, SC-007)

const TOKEN = `fake-token-${Math.random().toString(16).slice(2, 14)}`;

/** The fixtures of research R8: a home whose startup files export markers, and shells that fail. */
function fixtures() {
  const home = path.join(workdir, "home");
  const bin = path.join(workdir, "fixture-bin");
  mkdirSync(path.join(home, ".config/fish"), { recursive: true });
  mkdirSync(bin, { recursive: true });
  const posix = (shell) =>
    `export FREELENS_SC006=${shell}\nexport FREELENS_SC006_TOKEN=${TOKEN}\nexport PATH="${bin}:$PATH"\n`;
  writeFileSync(path.join(home, ".zprofile"), posix("zsh"));
  writeFileSync(path.join(home, ".bash_profile"), posix("bash"));
  writeFileSync(
    path.join(home, ".config/fish/config.fish"),
    `set -gx FREELENS_SC006 fish\nset -gx FREELENS_SC006_TOKEN ${TOKEN}\nset -gx PATH ${bin} $PATH\n`,
  );
  const pids = path.join(workdir, "hung.pids");
  const script = (name, body) => {
    const file = path.join(bin, name);
    writeFileSync(file, `#!/bin/sh\n${body}`, { mode: 0o755 });
    return file;
  };
  const cases = [
    ["zsh", "/bin/zsh"],
    ["bash", "/bin/bash"],
  ];
  try {
    cases.push(["fish", execFileSync("/bin/sh", ["-c", "command -v fish"]).toString().trim()]);
  } catch {
    console.log("fish: not installed, left out");
  }
  cases.push(
    ["missing", "/nonexistent/freelens-shell"],
    ["exit-1", script("fail-shell", "echo some-shell-error >&2\nexit 1\n")],
    ["no-marks", script("quiet-shell", "echo nothing\n")],
    ["hangs", script("hung-shell", `sleep 300 &\necho $! >> '${pids}'\nwait\n`)],
  );
  const only = process.env.CASES?.split(",");
  return { home, cases: only ? cases.filter(([name]) => only.includes(name)) : cases, pids };
}

/** What names the application itself: a path of a build, its data, or its process. */
function ownValue(value, owned) {
  return owned.some((needle) => value.includes(needle));
}

function comparable(environment, owned) {
  const result = {};
  for (const [name, value] of Object.entries(environment)) {
    if (name === "PATH") {
      result.PATH = value
        .split(":")
        .filter((entry) => !ownValue(entry, owned))
        .join(":");
    } else if (!ownValue(value, owned)) {
      result[name] = value;
    }
  }
  return result;
}

async function electronEnvironment(dir, shell, env) {
  const data = path.join(dir, "data");
  mkdirSync(path.join(data, "Freelens"), { recursive: true });
  writeFileSync(path.join(data, "Freelens/lens-user-store.json"), userStore({ shell }));
  const app = await _electron.launch({
    args: ["--integration-testing", `--user-data-dir=${data}/userdata`],
    executablePath: path.join(electronApp, "Contents/MacOS/Freelens"),
    env: { ...process.env, ...env, FREELENS_INTEGRATION_TESTING_DIR: data, KUBECONFIG: "" },
    timeout: 200_000,
  });
  const output = [];
  app.process().stdout?.on("data", (chunk) => output.push(String(chunk)));
  app.process().stderr?.on("data", (chunk) => output.push(String(chunk)));
  try {
    await until(
      () => app.evaluate(() => Boolean(globalThis.FreelensExtensionApi?.Main?.Shell)),
      120_000,
      "the extension API",
    );
    const environment = await app.evaluate(() => globalThis.FreelensExtensionApi.Main.Shell.getEnvironment());
    const text = output.join("");
    const prefix = "using Freelens' own environment for extensions: ";
    const at = text.indexOf(prefix);
    // The logger ends a line with the time since its last one, as ` +0ms`.
    const error =
      at === -1
        ? null
        : text
            .slice(at + prefix.length)
            .split("\n")[0]
            .replace(/ \+\d+m?s$/, "");
    return { environment, error, data };
  } finally {
    // After a failed shell sync the app can take minutes to close: it gets
    // 10 s, then it and what it started are killed.
    await Promise.race([app.close().catch(() => {}), sleep(10_000)]);
    try {
      execFileSync("pkill", ["-9", "-f", "--", `${data}/`]);
    } catch {
      // nothing left to kill
    }
  }
}

async function tauriEnvironment(dir, shell, env) {
  const dump = path.join(workdir, `dump-${path.basename(dir)}.json`);
  const build = startTauri(dir, { args: [`--shell-env-dump=${dump}`], env, preferences: { shell } });
  try {
    await until(() => existsSync(dump) && readFileSync(dump, "utf8").endsWith("}"), 120_000, "the dump");
  } finally {
    await build.stop();
  }
  const result = JSON.parse(readFileSync(dump, "utf8"));
  rmSync(dump);
  return { ...result, data: build.data, lines: build.lines };
}

function search(dir, needles) {
  const found = [];
  const walk = (current) => {
    for (const entry of readdirSync(current, { withFileTypes: true })) {
      const file = path.join(current, entry.name);
      if (entry.isDirectory()) walk(file);
      else if (entry.isFile()) {
        const content = readFileSync(file, "latin1");
        for (const needle of needles) if (content.includes(needle)) found.push(`${file}: ${needle}`);
      }
    }
  };
  walk(dir);
  return found;
}

function alive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

async function environment() {
  const { home, cases, pids } = fixtures();
  const env = { HOME: home, ZDOTDIR: home };
  let problems = 0;
  for (const [name, shell] of cases) {
    const results = {};
    for (const build of builds) {
      const dir = path.join(workdir, `env-${build}-${name}`);
      results[build] =
        build === "electron" ? await electronEnvironment(dir, shell, env) : await tauriEnvironment(dir, shell, env);
    }
    const lines = [`${name} (${shell}):`];
    if (results.electron && results.tauri) {
      const owned = [electronApp, tauriBundle(), workdir, results.electron.data, results.tauri.data];
      const electron = comparable(results.electron.environment, owned);
      const tauri = comparable(results.tauri.environment, owned);
      const names = [...new Set([...Object.keys(electron), ...Object.keys(tauri)])].sort();
      const differing = names.filter((key) => electron[key] !== tauri[key]);
      for (const key of differing) {
        lines.push(`  ${key}: Electron ${JSON.stringify(electron[key])}, Tauri ${JSON.stringify(tauri[key])}`);
      }
      const reason = (text) => (text ? text.split("\n")[0] : null);
      const electronReason = reason(results.electron.error);
      const tauriReason = reason(results.tauri.error);
      if (electronReason !== tauriReason) {
        lines.push(`  reason: Electron ${JSON.stringify(electronReason)}, Tauri ${JSON.stringify(tauriReason)}`);
      }
      const marked = ["zsh", "bash", "fish"].includes(name);
      if (marked && tauri.FREELENS_SC006 !== name) lines.push(`  FREELENS_SC006 missing in the Tauri environment`);
      problems += lines.length - 1;
      lines.push(differing.length || electronReason !== tauriReason ? "  differs" : "  equal");
    }
    if (results.tauri) {
      const leaked = [
        ...results.tauri.lines.filter((line) => line.includes(TOKEN) || line.includes("FREELENS_SC006")),
        ...search(results.tauri.data, [TOKEN, "FREELENS_SC006"]),
      ];
      if (leaked.length) {
        problems += leaked.length;
        lines.push(`  leaked (SC-007): ${leaked.join("; ")}`);
      }
    }
    if (name === "hangs" && existsSync(pids)) {
      await sleep(2000);
      const left = readFileSync(pids, "utf8").split("\n").filter(Boolean).map(Number).filter(alive);
      if (left.length) {
        problems += left.length;
        lines.push(`  processes left: ${left.join(", ")}`);
      }
    }
    console.log(lines.join("\n"));
  }
  console.log(problems ? `\n${problems} problems` : "\nenvironments equal, nothing leaked, nothing left");
  if (problems) process.exitCode = 1;
}

try {
  if (mode === "lookup") await lookup();
  else await environment();
} finally {
  if (tauriCopy?.startsWith(workdir)) rmSync(tauriCopy, { recursive: true, force: true });
}
