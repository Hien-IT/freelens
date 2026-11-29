/**
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

// Measures the terminals of both builds with the same steps
// (specs/005-terminal-pty/research.md, R16).
//
// usage (from the repo root):
//   node specs/005-terminal-pty/measure-terminal.mjs speed [runs]
//     a standalone terminal: 200 typed characters, each timed to its echo,
//     then `head -c 10000000 /dev/urandom | base64` timed to a marker, per
//     run and build (SC-006); runs defaults to 3
//   node specs/005-terminal-pty/measure-terminal.mjs environment <kind kubeconfig>
//     a standalone terminal and a terminal of the kind cluster in each build
//     write `env -0`, `kubectl get ns`, `helm list -A` and `pwd`; the script
//     compares them without what contracts/environment.md lets differ (SC-001)
//   node specs/005-terminal-pty/measure-terminal.mjs life <kind kubeconfig>
//     five terminals, three standalone and one in each of two clusters (the
//     kind cluster under a second context too); one closed, one resized
//     (`stty size`), each cluster frame reloaded; one cluster disconnected,
//     then a quit: the time each shell takes to end (SC-003, SC-004, SC-007,
//     SC-008); in the Tauri build, each cluster frame also opens a node
//     terminal that runs `hostname` and closes, and the script looks for a
//     `node-shell-*` pod left in the cluster (quickstart.md section 3)
// env: ELECTRON_APP (default freelens/dist/mac-arm64/Freelens.app),
//      TAURI_APP (default the dmg of freelens-tauri/src-tauri/target/release/bundle/dmg),
//      BUILDS (default "electron,tauri")
//
// Every run has a data directory of its own whose user store sets /bin/zsh as
// the terminal's shell and syncs no kubeconfig but the kind one of
// `environment`; both builds start with KUBECONFIG="" and a home of the
// script whose `.zshrc` only sets the prompt, so that the user's startup files
// take no part. The Tauri build runs the steps itself under
// `--scenario=terminal` (`ui/terminal/scenario.ts`); the Electron build gets
// them over CDP, on the socket its terminals use.

import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import os from "node:os";
import path from "node:path";

const require = createRequire(path.resolve("freelens/package.json"));
const { chromium } = require("playwright");

const [mode, argument] = process.argv.slice(2);
if (!["speed", "environment", "life"].includes(mode) || (mode !== "speed" && !argument)) {
  console.error("usage: measure-terminal.mjs speed [runs] | environment <kind kubeconfig> | life <kind kubeconfig>");
  process.exit(2);
}
const runs = mode === "speed" ? Number(argument ?? 3) : 1;
const kindKubeconfig = mode === "speed" ? undefined : path.resolve(argument);
const CONTEXT = "kind-freelens-profile";
const SECOND_CONTEXT = "kind-freelens-profile-b";
const builds = (process.env.BUILDS ?? "electron,tauri").split(",");
const electronApp = path.resolve(process.env.ELECTRON_APP ?? "freelens/dist/mac-arm64/Freelens.app");
const tauriSource =
  process.env.TAURI_APP ??
  path.join(
    "freelens-tauri/src-tauri/target/release/bundle/dmg",
    readdirSync("freelens-tauri/src-tauri/target/release/bundle/dmg").find((name) => name.endsWith(".dmg")) ?? "",
  );
const workdir = mkdtempSync(path.join(os.tmpdir(), "measure-terminal-"));
console.log(`workdir=${workdir}`);

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const percentile = (values, fraction) => {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.min(sorted.length - 1, Math.ceil(sorted.length * fraction) - 1)];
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

/** The steps of the Tauri page's scenario (`ui/terminal/scenario.ts`). */
const ECHOES = 200;
const THROUGHPUT = 'head -c 10000000 /dev/urandom | base64; echo te-""end\r';
const environmentCommand = (build, kind) =>
  `[ -n "$FREELENS_MEASURE_DIR" ] && { d="$FREELENS_MEASURE_DIR/${build}-${kind}"; env -0 > "$d.env"; kubectl get ns > "$d.kubectl" 2>&1; helm list -A > "$d.helm" 2>&1; pwd > "$d.pwd"; }; echo te-""env\r`;

const userStore = (synced) =>
  JSON.stringify({
    preferences: { syncKubeconfigEntries: synced ? [{ filePath: synced }] : [], shell: "/bin/zsh" },
  });

const home = path.join(workdir, "home");
mkdirSync(home);
writeFileSync(path.join(home, ".zshrc"), "PS1='te$ '\n");
const shellEnv = { HOME: home, ZDOTDIR: home, KUBECONFIG: "" };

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

/** Starts the Tauri build; `marks` maps a mark's name to its wall clock. */
function startTauri(dir, args, env = {}) {
  const data = path.join(dir, "data");
  mkdirSync(data, { recursive: true });
  writeFileSync(path.join(data, "lens-user-store.json"), userStore());
  const marks = new Map();
  const child = spawn(path.join(tauriBundle(), "Contents/MacOS/freelens-spike"), [`--data-dir=${data}`, ...args], {
    stdio: ["ignore", "pipe", "pipe"],
    env: { ...process.env, ...shellEnv, ...env },
  });
  let buffer = "";
  const read = (chunk) => {
    buffer += chunk;
    const parts = buffer.split("\n");
    buffer = parts.pop();
    for (const line of parts) {
      const mark = /^Mark "(.+)-(\d{13})"$/.exec(line);
      if (mark && !marks.has(mark[1])) marks.set(mark[1], Number(mark[2]));
    }
  };
  child.stdout.on("data", read);
  child.stderr.on("data", read);
  return { child, data, marks, stop: async () => (child.kill(), sleep(1500)) };
}

/** The mark of a failed scenario, which names its reason. */
const failure = (marks) => [...marks.keys()].find((name) => name.startsWith("te-failed"));

/** Starts the Electron build and reaches its main window over CDP, as spec 011's script does. */
async function startElectron(dir, { synced, env = {} } = {}) {
  const data = path.join(dir, "data");
  mkdirSync(path.join(data, "Freelens"), { recursive: true });
  writeFileSync(path.join(data, "Freelens/lens-user-store.json"), userStore(synced));
  const port = 9300 + Math.floor(Math.random() * 500);
  const child = spawn(
    path.join(electronApp, "Contents/MacOS/Freelens"),
    [`--user-data-dir=${data}/userdata`, `--remote-debugging-port=${port}`],
    { env: { ...process.env, ...shellEnv, ...env, FREELENS_INTEGRATION_TESTING_DIR: data }, stdio: "ignore" },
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
    data,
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

/**
 * Opens the cluster of `context` from the Electron build's catalog and
 * returns its frame once the sidebar shows, as spec 010's script does.
 */
async function electronOpenCluster(page, context = CONTEXT) {
  const frameIds = () => page.$$eval("iframe[id^=cluster-frame-]", (frames) => frames.map((frame) => frame.id));
  const before = await frameIds();
  if (before.length === 0) {
    await page.waitForSelector("[data-testid=welcome-menu-container] li a", { timeout: 60_000 });
    await page.click("[data-testid=welcome-menu-container] li a");
  } else {
    // Back to the catalog with a cluster open, as its router navigates.
    await page.evaluate(() => {
      history.pushState(null, "", "/catalog");
      dispatchEvent(new PopStateEvent("popstate"));
    });
  }
  await page.waitForSelector(`div.TableCell >> text='${context}'`, { timeout: 30_000 });
  await page.click(`div.TableCell >> text='${context}'`);
  const added = await until(
    async () => (await frameIds()).find((id) => !before.includes(id)),
    60_000,
    `the frame of ${context}`,
  );
  const frameElement = await page.$(`#${added}`);
  const frame = await frameElement.contentFrame();
  await frame.waitForSelector("[data-testid=cluster-sidebar]", { timeout: 120_000 });
  return frame;
}

/**
 * Installs `window.__terminalProbes` in a page or frame of the Electron build:
 * the steps of the Tauri page's scenario over the Electron build's socket.
 * The token comes as the channel gives it: bytes until T036 of the tasks, a
 * base64 string after.
 */
function installProbes() {
  if (window.__terminalProbes) return;
  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const invoke = (channel, payload) => window.freelensViewBridge.ipcRenderer.invoke(channel, payload);
  const probes = new Map();

  class Probe {
    constructor(socket) {
      this.socket = socket;
      this.tail = "";
      this.count = 0;
      this.last = performance.now();
      this.waiters = [];
      this.connected = false;
      socket.onmessage = (event) => {
        const message = JSON.parse(event.data);
        if (message.type === "connected") {
          this.connected = true;
          for (const waiter of this.waiters.splice(0)) waiter();
        }
        if (message.type !== "stdout") return;
        this.tail = (this.tail + message.data).slice(-4096);
        this.count += message.data.length;
        this.last = performance.now();
        for (const waiter of this.waiters.splice(0)) waiter();
      };
    }
    type(data) {
      this.socket.send(JSON.stringify({ type: "stdin", data }));
    }
    async until(done, timeoutMs, what) {
      const deadline = performance.now() + timeoutMs;
      while (!done()) {
        const left = deadline - performance.now();
        if (left <= 0) throw new Error(`timeout: ${what}`);
        await Promise.race([new Promise((resolve) => this.waiters.push(resolve)), sleep(left)]);
      }
    }
    async quiet(ms) {
      for (let idle = performance.now() - this.last; idle < ms; idle = performance.now() - this.last) {
        await sleep(ms - idle);
      }
    }
    async run(command, marker, timeoutMs) {
      this.tail = "";
      const sent = performance.now();
      this.type(command);
      await this.until(() => this.tail.includes(marker), timeoutMs, marker);
      return Math.round((performance.now() - sent) * 1000);
    }
    async ready() {
      await this.until(() => this.count > 0, 120_000, "first output");
      for (let attempt = 0; ; attempt++) {
        await this.quiet(500);
        try {
          await this.run('echo te-""ready\r', "te-ready", 3000);
          return;
        } catch (error) {
          if (attempt === 10) throw error;
        }
      }
    }
  }

  window.__terminalProbes = {
    /**
     * Opens a terminal of `kind`, standalone or of the frame's cluster, and
     * gives its id; with `resumed`, opens that terminal again and waits for
     * `connected` and its last output instead.
     */
    async open(kind, resumed) {
      const id = resumed ?? crypto.randomUUID();
      const clusterId = location.hostname.split(".")[0];
      let token =
        kind === "standalone"
          ? await invoke("app:standalone-shell-api", id)
          : await invoke("cluster:shell-api", [clusterId, id]);
      if (token instanceof Uint8Array) token = btoa(String.fromCharCode(...token));
      const url = new URL("/api", location.href);
      url.protocol = "wss:";
      url.search = new URLSearchParams(
        kind === "standalone" ? { id, type: "standalone", shellToken: token } : { id, shellToken: token },
      ).toString();
      const socket = new WebSocket(url);
      await new Promise((resolve, reject) => {
        socket.onopen = resolve;
        socket.onerror = reject;
      });
      const probe = new Probe(socket);
      probes.set(id, probe);
      socket.send(JSON.stringify({ type: "resize", data: { width: 80, height: 30 } }));
      if (resumed) {
        await probe.until(() => probe.connected && probe.count > 0, 10_000, "resume");
      } else {
        await probe.ready();
      }
      return id;
    },
    async pid(id) {
      const probe = probes.get(id);
      await probe.run("printf 'P%sQ\\n' $$\r", "Q\r\n", 5000);
      return /P(\d+)Q\r\n/.exec(probe.tail)?.[1];
    },
    /** Resizes terminal `id`; gives the µs until `stty size` shows the size, or null. */
    async resize(id, width, height) {
      const probe = probes.get(id);
      const sent = performance.now();
      probe.socket.send(JSON.stringify({ type: "resize", data: { width, height } }));
      await probe.run('stty size; echo te-""size\r', "te-size", 5000);
      const micros = Math.round((performance.now() - sent) * 1000);
      return probe.tail.includes(`${height} ${width}`) ? micros : null;
    },
    run: (id, command, marker, timeoutMs) => probes.get(id).run(command, marker, timeoutMs),
    async speed(id, echoes, throughput) {
      const probe = probes.get(id);
      const letters = "abcdefghijklmnopqrstuvwxyz";
      const times = [];
      for (let index = 0; index < echoes; index++) {
        await probe.quiet(30);
        const before = probe.count;
        const sent = performance.now();
        probe.type(letters[index % letters.length]);
        await probe.until(() => probe.count > before, 5000, "echo");
        times.push(Math.round((performance.now() - sent) * 1000));
      }
      probe.type("\x15");
      await probe.quiet(300);
      return { echoes: times, throughput: await probe.run(throughput, "te-end", 300_000) };
    },
    close(id) {
      probes.get(id).socket.close();
      probes.delete(id);
    },
  };
}

// ---------------------------------------------------------------------------
// speed (SC-006)

async function electronSpeed(page) {
  await page.evaluate(installProbes);
  return page.evaluate(
    async ({ echoes, throughput }) => {
      const id = await window.__terminalProbes.open("standalone");
      const result = await window.__terminalProbes.speed(id, echoes, throughput);
      window.__terminalProbes.close(id);
      return result;
    },
    { echoes: ECHOES, throughput: THROUGHPUT },
  );
}

async function tauriSpeed(dir) {
  const build = startTauri(dir, ["--scenario=terminal"]);
  try {
    await until(() => build.marks.has("te-done-standalone") || failure(build.marks), 600_000, "te-done-standalone");
  } finally {
    await build.stop();
  }
  if (failure(build.marks)) throw new Error(`the Tauri scenario failed: ${failure(build.marks)}`);
  const echoes = [];
  let throughput;
  for (const name of build.marks.keys()) {
    const echo = /^te-e-\d{3}-u(\d+)$/.exec(name);
    if (echo) echoes.push(Number(echo[1]));
    const total = /^te-t-u(\d+)$/.exec(name);
    if (total) throughput = Number(total[1]);
  }
  return { echoes, throughput };
}

async function speed() {
  const results = Object.fromEntries(builds.map((build) => [build, { echoes: [], throughput: [] }]));
  for (let run = 1; run <= runs; run++) {
    for (const build of builds) {
      const dir = path.join(workdir, `speed-${build}-${run}`);
      let result;
      if (build === "electron") {
        const electron = await startElectron(dir);
        try {
          result = await electronSpeed(electron.page);
        } finally {
          await electron.stop();
        }
      } else {
        result = await tauriSpeed(dir);
      }
      results[build].echoes.push(...result.echoes);
      results[build].throughput.push(result.throughput);
      console.log(
        `run ${run} ${build}: echo p95 ${(percentile(result.echoes, 0.95) / 1000).toFixed(1)} ms, 10 MB ${(result.throughput / 1e6).toFixed(2)} s`,
      );
    }
  }
  console.log("\nbuild     echoes  p50 ms  p95 ms  max ms   10 MB median s");
  for (const build of builds) {
    const { echoes, throughput } = results[build];
    const ms = (fraction) => (percentile(echoes, fraction) / 1000).toFixed(1).padStart(6);
    console.log(
      `${build.padEnd(9)} ${String(echoes.length).padStart(6)}  ${ms(0.5)}  ${ms(0.95)}  ${ms(1)}   ${(percentile(throughput, 0.5) / 1e6).toFixed(2).padStart(14)}`,
    );
  }
  const tauri = results.tauri;
  const electron = results.electron;
  if (tauri?.echoes.length) {
    const echoOk = percentile(tauri.echoes, 0.95) <= 50_000;
    console.log(`\nSC-006 echo: Tauri p95 ${echoOk ? "within" : "over"} 50 ms`);
    if (!echoOk) process.exitCode = 1;
    if (electron?.throughput.length) {
      const ratio = percentile(tauri.throughput, 0.5) / percentile(electron.throughput, 0.5);
      console.log(`SC-006 10 MB: Tauri takes ${ratio.toFixed(2)}× the Electron build's median`);
      if (ratio > 2) process.exitCode = 1;
    }
  }
}

// ---------------------------------------------------------------------------
// environment (SC-001)

/**
 * The variables contracts/environment.md lets differ, which name the
 * application, and the script's own variable for the Electron build.
 */
const OWN_VARIABLES = [
  "PTYPID",
  "TERM_PROGRAM",
  "TERM_PROGRAM_VERSION",
  "KUBECONFIG",
  "KUBECACHEDIR",
  "FREELENS_PROXY_TOKEN",
  "FREELENS_INTEGRATION_TESTING_DIR",
];

/** kubectl's own log lines start with their time and pid. */
const withoutLogPrefixes = (text) => text.replace(/^[EIW]\d{4} \d\d:\d\d:\d\d\.\d+\s+\d+ /gm, "");

function readEnvironment(file) {
  const env = {};
  for (const entry of readFileSync(file, "utf8").split("\0")) {
    const at = entry.indexOf("=");
    if (at > 0) env[entry.slice(0, at)] = entry.slice(at + 1);
  }
  return env;
}

/** The environment without the variables and the PATH entries that name a build. */
function comparable(env, owned) {
  const result = {};
  for (const [name, value] of Object.entries(env)) {
    if (OWN_VARIABLES.includes(name)) continue;
    result[name] =
      name === "PATH"
        ? value
            .split(":")
            .filter((entry) => !owned.some((needle) => entry.includes(needle)))
            .join(":")
        : value;
  }
  return result;
}

async function electronEnvironment(dir, out) {
  const electron = await startElectron(dir, { synced: kindKubeconfig, env: { FREELENS_MEASURE_DIR: out } });
  try {
    for (const [target, kind] of [
      [electron.page, "standalone"],
      [await electronOpenCluster(electron.page), "cluster"],
    ]) {
      await target.evaluate(installProbes);
      await target.evaluate(
        async ({ kind, command }) => {
          const id = await window.__terminalProbes.open(kind);
          await window.__terminalProbes.run(id, command, "te-env", 60_000);
          window.__terminalProbes.close(id);
        },
        { kind, command: environmentCommand("electron", kind) },
      );
    }
  } finally {
    await electron.stop();
  }
  return electron.data;
}

async function tauriEnvironment(dir, out) {
  const build = startTauri(dir, ["--scenario=terminal", `--kubeconfig=${kindKubeconfig}`], {
    FREELENS_MEASURE_DIR: out,
  });
  try {
    await until(
      () => (build.marks.has("te-env-standalone") && build.marks.has("te-env-cluster")) || failure(build.marks),
      240_000,
      "te-env-standalone and te-env-cluster",
    );
  } finally {
    await build.stop();
  }
  if (failure(build.marks)) throw new Error(`the Tauri scenario failed: ${failure(build.marks)}`);
  return build.data;
}

async function environment() {
  const out = path.join(workdir, "out");
  mkdirSync(out);
  const owned = [electronApp, workdir];
  for (const build of builds) {
    const dir = path.join(workdir, `environment-${build}`);
    owned.push(build === "electron" ? await electronEnvironment(dir, out) : await tauriEnvironment(dir, out));
  }
  if (tauriCopy) owned.push(tauriCopy);
  let differences = 0;
  for (const kind of ["standalone", "cluster"]) {
    const lines = [`${kind}:`];
    const files = Object.fromEntries(builds.map((build) => [build, path.join(out, `${build}-${kind}`)]));
    if (!builds.every((build) => existsSync(`${files[build]}.env`))) {
      lines.push("  missing output");
      differences++;
    } else if (builds.length === 2) {
      const [electron, tauri] = ["electron", "tauri"].map((build) =>
        comparable(readEnvironment(`${files[build]}.env`), owned),
      );
      const names = [...new Set([...Object.keys(electron), ...Object.keys(tauri)])].sort();
      for (const name of names.filter((key) => electron[key] !== tauri[key])) {
        lines.push(`  ${name}: Electron ${JSON.stringify(electron[name])}, Tauri ${JSON.stringify(tauri[name])}`);
        differences++;
      }
      for (const output of ["kubectl", "helm", "pwd"]) {
        const [left, right] = ["electron", "tauri"].map((build) =>
          withoutLogPrefixes(readFileSync(`${files[build]}.${output}`, "utf8")),
        );
        if (left !== right) {
          lines.push(`  ${output}: Electron ${JSON.stringify(left)}, Tauri ${JSON.stringify(right)}`);
          differences++;
        }
      }
      if (lines.length === 1) lines.push("  equal");
    }
    console.log(lines.join("\n"));
  }
  console.log(differences ? `\n${differences} differences` : "\nenvironments equal");
  if (differences) process.exitCode = 1;
}

// ---------------------------------------------------------------------------
// life (SC-003, SC-004, SC-007, SC-008)

function alive(pid) {
  try {
    process.kill(Number(pid), 0);
    return true;
  } catch {
    return false;
  }
}

/** Waits for `pids` to end; gives the time it took in ms, or null after `limit`. */
async function ended(pids, limit) {
  const started = Date.now();
  while (Date.now() - started < limit) {
    if (pids.every((pid) => !alive(pid))) return Date.now() - started;
    await sleep(50);
  }
  return null;
}

/** The kind kubeconfig with a second context of the same cluster, for a second cluster. */
function twoClusters() {
  const file = path.join(workdir, "kind-two.yaml");
  writeFileSync(file, readFileSync(kindKubeconfig));
  execFileSync("kubectl", [
    `--kubeconfig=${file}`,
    "config",
    "set-context",
    SECOND_CONTEXT,
    `--cluster=${CONTEXT}`,
    `--user=${CONTEXT}`,
  ]);
  return file;
}

/** What a build's life gave, for the report. */
function lifeReport(build, result) {
  const seconds = (ms) => (ms === null ? "not within the limit" : `${(ms / 1000).toFixed(2)} s`);
  console.log(`${build}:`);
  console.log(`  opened: ${result.opened.length} shells`);
  console.log(`  close: its shell ended in ${seconds(result.close)}, the others running: ${result.othersAfterClose}`);
  console.log(
    `  resize: ${result.size === null ? "wrong size" : `stty size right after ${(result.size / 1000).toFixed(0)} ms`}`,
  );
  for (const resume of result.resumes) {
    console.log(`  reload: last output after ${(resume.micros / 1000).toFixed(0)} ms, same shell: ${resume.same}`);
  }
  console.log(
    `  disconnect: its shell ended in ${seconds(result.disconnect)}, the others running: ${result.othersAfterDisconnect}`,
  );
  console.log(`  quit: every shell ended in ${seconds(result.quit)}`);
  if (result.failures?.length) {
    console.log(`  failed steps: ${result.failures.join(", ")}`);
  }
  if (result.nodes) {
    console.log(`  node terminals: hostname ${result.nodes.join(", ")}; node-shell pods left: ${result.podsLeft}`);
  }
}

/** The node-shell pods in the kind cluster now. */
function nodeShellPods() {
  return execFileSync("kubectl", [
    `--kubeconfig=${kindKubeconfig}`,
    `--context=${CONTEXT}`,
    "-n",
    "kube-system",
    "get",
    "pods",
    "-o",
    "name",
  ])
    .toString()
    .split("\n")
    .filter((line) => line.includes("node-shell-")).length;
}

async function tauriLife(dir, kubeconfig) {
  const build = startTauri(dir, ["--scenario=terminal", `--kubeconfig=${kubeconfig}`]);
  const result = { opened: [], resumes: [] };
  const named = (prefix) =>
    [...build.marks.keys()].filter((name) => name.startsWith(prefix)).map((name) => name.split("-"));
  const failed = () => {
    if (failure(build.marks)) throw new Error(`the Tauri scenario failed: ${failure(build.marks)}`);
    return false;
  };
  try {
    await until(() => named("te-closed-").length > 0 || failed(), 600_000, "te-closed");
    const closed = named("te-closed-")[0][2];
    result.close = await ended([closed], 2000);
    await until(() => named("te-lp-").length === 5 || failed(), 120_000, "five pids");
    result.opened = named("te-lp-").map((parts) => parts[3]);
    result.othersAfterClose = result.opened.filter((pid) => pid !== closed).every(alive);
    await until(() => named("te-dc-").length > 0 || failed(), 120_000, "te-dc");
    const own = named(`te-lp-${named("te-dc-")[0][2]}-`).map((parts) => parts[3]);
    result.disconnect = await ended(own, 5000);
    result.othersAfterDisconnect = result.opened.filter((pid) => pid !== closed && !own.includes(pid)).every(alive);
    const size = named("te-size-u")[0];
    result.size = size ? Number(size[2].slice(1)) : null;
    for (const [, , frame, micros] of named("te-rs-")) {
      const before = named(`te-lp-${frame}-`)[0]?.[3];
      const after = named(`te-lr-${frame}-`)[0]?.[3];
      result.resumes.push({ micros: Number(micros.slice(1)), same: before !== undefined && before === after });
    }
    await until(() => build.marks.has("te-life-done") || failed(), 60_000, "te-life-done");
    // quickstart.md section 3, run by each cluster frame.
    result.nodes = named("te-node-").map((parts) => parts[2]);
    result.failures = [...build.marks.keys()].filter((name) => name.startsWith("te-failed"));
  } finally {
    build.child.kill();
  }
  result.quit = await ended(result.opened, 5000);
  await sleep(1500);
  result.podsLeft = nodeShellPods();
  return result;
}

async function electronLife(dir, kubeconfig) {
  const electron = await startElectron(dir, { synced: kubeconfig });
  const result = { opened: [], resumes: [] };
  try {
    const { page } = electron;
    await page.evaluate(installProbes);
    const standalone = [];
    for (let index = 0; index < 3; index++) {
      const id = await page.evaluate(() => window.__terminalProbes.open("standalone"));
      standalone.push({ id, pid: await page.evaluate((id) => window.__terminalProbes.pid(id), id) });
    }
    const clusters = [];
    for (const context of [CONTEXT, SECOND_CONTEXT]) {
      const frame = await electronOpenCluster(page, context);
      await frame.evaluate(installProbes);
      const id = await frame.evaluate(() => window.__terminalProbes.open("cluster"));
      const pid = await frame.evaluate((id) => window.__terminalProbes.pid(id), id);
      clusters.push({ frame, id, pid, clusterId: new URL(frame.url()).hostname.split(".")[0] });
    }
    result.opened = [...standalone, ...clusters].map(({ pid }) => pid);
    await page.evaluate((id) => window.__terminalProbes.close(id), standalone[0].id);
    result.close = await ended([standalone[0].pid], 2000);
    result.othersAfterClose = result.opened.slice(1).every(alive);
    result.size = await page.evaluate((id) => window.__terminalProbes.resize(id, 100, 40), standalone[1].id);
    for (const cluster of clusters) {
      await cluster.frame.evaluate(() => location.reload());
      await cluster.frame.waitForSelector("[data-testid=cluster-sidebar]", { timeout: 120_000 });
      await cluster.frame.evaluate(installProbes);
      const micros = await cluster.frame.evaluate(async (id) => {
        const sent = performance.now();
        await window.__terminalProbes.open("cluster", id);
        return Math.round((performance.now() - sent) * 1000);
      }, cluster.id);
      const pid = await cluster.frame.evaluate((id) => window.__terminalProbes.pid(id), cluster.id);
      result.resumes.push({ micros, same: pid === cluster.pid });
    }
    const second = clusters[1];
    await page.evaluate(
      (clusterId) => window.freelensViewBridge.ipcRenderer.invoke("deactivate-cluster", clusterId),
      second.clusterId,
    );
    result.disconnect = await ended([second.pid], 5000);
    result.othersAfterDisconnect = [standalone[1].pid, standalone[2].pid, clusters[0].pid].every(alive);
  } finally {
    await electron.stop();
  }
  // `stop` gives the build 3 s before it kills what is left; the quit has 5 s.
  result.quit = await ended(result.opened, 2000);
  if (result.quit !== null) result.quit += 3000;
  return result;
}

async function life() {
  const kubeconfig = twoClusters();
  let problems = 0;
  for (const build of builds) {
    const dir = path.join(workdir, `life-${build}`);
    const result = build === "electron" ? await electronLife(dir, kubeconfig) : await tauriLife(dir, kubeconfig);
    lifeReport(build, result);
    const missed =
      result.opened.length !== 5 ||
      result.close === null ||
      !result.othersAfterClose ||
      result.size === null ||
      result.size > 1_000_000 ||
      result.resumes.length !== 2 ||
      result.resumes.some((resume) => !resume.same || resume.micros > 2_000_000) ||
      result.disconnect === null ||
      !result.othersAfterDisconnect ||
      result.quit === null ||
      (result.nodes &&
        (result.nodes.length !== 2 || result.nodes.some((node) => node !== "ok") || result.podsLeft > 0));
    if (missed) problems++;
  }
  console.log(problems ? `\n${problems} builds missed a limit` : "\nevery limit held");
  if (problems) process.exitCode = 1;
}

try {
  if (mode === "speed") await speed();
  else if (mode === "environment") await environment();
  else await life();
} finally {
  if (tauriCopy?.startsWith(workdir)) rmSync(tauriCopy, { recursive: true, force: true });
}
