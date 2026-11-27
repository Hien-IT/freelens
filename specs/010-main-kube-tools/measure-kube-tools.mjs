/**
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

// Measures the kube tools of both builds with the same steps, on the kind
// cluster of specs/baseline.md (specs/010-main-kube-tools/research.md, R13).
//
// usage (from the repo root): node specs/010-main-kube-tools/measure-kube-tools.mjs <mode> <kind kubeconfig> [runs]
//   apply    two ConfigMaps applied from the cluster frame, five runs per build:
//            the time from the request to the ConfigMap's ADDED event at a
//            watch the script holds, for the first apply after the connection
//            and for a second one, and to the answer (SC-002)
//   answers  the answers of the Electron build's /api/stack to the cases the
//            core's tests assert, and Node's execFile message (SC-001, T033)
//   download a cluster of Kubernetes 1.36, faked by this script, connected in
//            each build in turn with one download directory: which kubectl
//            each prepares, and how many times it is downloaded (SC-004)
//   ports    the Tauri build's listening sockets during the lists scenario of
//            spec 009, then after an apply (SC-009)
//   secrets  after an apply in the Tauri build, its data directory, the
//            temporary directory and its log searched for the kind
//            kubeconfig's credentials (SC-007)
// env: ELECTRON_APP (default freelens/dist/mac-arm64/Freelens.app),
//      TAURI_APP (default the dmg of freelens-tauri/src-tauri/target/release/bundle/dmg),
//      BUILDS (default "electron,tauri")
//
// Every time is the wall clock of the machine: the Tauri page posts its marks
// under --scenario=apply, the Electron frame records its own through CDP, and
// the script stamps each event of its watch as it reads it. Each run uses a
// data directory of its own that syncs only the kind kubeconfig.

import { execFile, execFileSync, execSync, spawn } from "node:child_process";
import { appendFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import http from "node:http";
import { createRequire } from "node:module";
import os from "node:os";
import path from "node:path";

const require = createRequire(path.resolve("freelens/package.json"));
const { chromium } = require("playwright");

const [mode, kubeconfig, runsArg] = process.argv.slice(2);
if (!["apply", "answers", "download", "ports", "secrets"].includes(mode) || !kubeconfig) {
  console.error("usage: measure-kube-tools.mjs <apply|answers|download|ports|secrets> <kind kubeconfig> [runs]");
  process.exit(2);
}
const CONTEXT = "kind-freelens-profile";
const runs = Number(runsArg ?? 5);
const builds = (process.env.BUILDS ?? "electron,tauri").split(",");
const electronApp = process.env.ELECTRON_APP ?? "freelens/dist/mac-arm64/Freelens.app";
const tauriSource =
  process.env.TAURI_APP ??
  path.join(
    "freelens-tauri/src-tauri/target/release/bundle/dmg",
    readdirSync("freelens-tauri/src-tauri/target/release/bundle/dmg").find((name) => name.endsWith(".dmg")) ?? "",
  );

const workdir = mkdtempSync(path.join(os.tmpdir(), "measure-kube-tools-"));
console.log(`workdir=${workdir}`);

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const median = (values) => {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.floor(sorted.length / 2)];
};
const kubectl = (...args) =>
  execFileSync("kubectl", ["--kubeconfig", kubeconfig, ...args], { env: { ...process.env, KUBECONFIG: "" } })
    .toString()
    .trim();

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

/** A copy of the Tauri app, from its dmg or its bundle. */
let tauriCopy;
function tauriBundle() {
  if (tauriCopy) return tauriCopy;
  if (!tauriSource.endsWith(".dmg")) return (tauriCopy = tauriSource);
  const mount = path.join(workdir, "mnt");
  mkdirSync(mount);
  execFileSync("hdiutil", ["attach", "-nobrowse", "-readonly", "-mountpoint", mount, tauriSource]);
  const app = readdirSync(mount).find((name) => name.endsWith(".app"));
  tauriCopy = path.join(workdir, app);
  execFileSync("ditto", [path.join(mount, app), tauriCopy]);
  execFileSync("hdiutil", ["detach", mount]);
  return tauriCopy;
}

/** A ConfigMap manifest, as the Tauri page's scenario writes it. */
const configMap = (name) =>
  [
    "apiVersion: v1",
    "kind: ConfigMap",
    "metadata:",
    `  name: ${name}`,
    "  namespace: default",
    "  labels:",
    "    freelens-measure: apply",
    "data:",
    '  measured: "yes"',
    "",
  ].join("\n");

// ---------------------------------------------------------------------------
// The builds

/** Starts the Tauri build; `marks` maps a mark's name to its wall clock. */
function startTauri(dir, { kubeconfigPath = kubeconfig, scenario, preferences = {} }) {
  const data = path.join(dir, "data");
  mkdirSync(data, { recursive: true });
  writeFileSync(
    path.join(data, "lens-user-store.json"),
    JSON.stringify({ preferences: { syncKubeconfigEntries: [], ...preferences } }),
  );
  const marks = new Map();
  const log = path.join(dir, "tauri-stdout.log");
  const args = [`--data-dir=${data}`, `--kubeconfig=${kubeconfigPath}`];
  if (scenario) args.push(`--scenario=${scenario}`);
  const child = spawn(path.join(tauriBundle(), "Contents/MacOS/freelens-spike"), args, {
    stdio: ["ignore", "pipe", "pipe"],
    env: { ...process.env, KUBECONFIG: "" },
  });
  let buffer = "";
  child.stdout.on("data", (chunk) => {
    buffer += chunk;
    const lines = buffer.split("\n");
    buffer = lines.pop();
    for (const line of lines) {
      appendFileSync(log, `${Date.now()} ${line}\n`);
      const mark = /^Mark "(.+)-(\d{13})"$/.exec(line);
      if (mark && !marks.has(mark[1])) marks.set(mark[1], Number(mark[2]));
    }
  });
  return { child, data, log, marks, stop: async () => (child.kill(), sleep(1500)) };
}

async function startElectron(dir, { kubeconfigPath = kubeconfig, preferences = {} } = {}) {
  const data = path.join(dir, "data");
  mkdirSync(path.join(data, "Freelens"), { recursive: true });
  writeFileSync(
    path.join(data, "Freelens/lens-user-store.json"),
    JSON.stringify({ preferences: { syncKubeconfigEntries: [{ filePath: kubeconfigPath }], ...preferences } }),
  );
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
    30_000,
    "electron page",
  );
  await page.waitForSelector("[data-testid=welcome-menu-container] li a", { timeout: 60_000 });
  return {
    child,
    browser,
    data,
    page,
    stop: async () => {
      await browser.close().catch(() => {});
      child.kill();
      await sleep(3000);
      execSync(`pkill -9 -f -- "${data}/" || true`);
    },
  };
}

/** Opens a cluster in the Electron build and returns its frame once the sidebar shows. */
async function electronOpen(build, context = CONTEXT) {
  const { page } = build;
  await page.click("[data-testid=welcome-menu-container] li a");
  await page.waitForSelector(`div.TableCell >> text='${context}'`, { timeout: 30_000 });
  await page.click(`div.TableCell >> text='${context}'`);
  const frameElement = await page.waitForSelector("iframe[id^=cluster-frame-]", { timeout: 60_000 });
  const frame = await frameElement.contentFrame();
  await frame.waitForSelector("[data-testid=cluster-sidebar]", { timeout: 120_000 });
  return frame;
}

/** The request the Create Resource dock sends, from the frame; its wall clocks. */
async function electronApply(frame, manifest) {
  return frame.evaluate(async (body) => {
    const now = () => Math.round(performance.timeOrigin + performance.now());
    const sent = now();
    const response = await fetch("/api/stack", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    });
    const text = await response.text();
    return { sent, answered: now(), status: response.status, text };
  }, manifest);
}

// ---------------------------------------------------------------------------
// apply (SC-002)

/** A watch of the measured ConfigMaps: the wall clock each name first shows. */
function watchConfigMaps() {
  const seen = new Map();
  const child = spawn(
    "kubectl",
    [
      "--kubeconfig",
      kubeconfig,
      "get",
      "configmaps",
      "-n",
      "default",
      "-l",
      "freelens-measure=apply",
      "--watch-only",
      "-o",
      "name",
    ],
    { env: { ...process.env, KUBECONFIG: "" } },
  );
  let buffer = "";
  child.stdout.on("data", (chunk) => {
    const now = Date.now();
    buffer += chunk;
    const lines = buffer.split("\n");
    buffer = lines.pop();
    for (const line of lines) {
      const name = line.trim().replace(/^configmap\//, "");
      if (name && !seen.has(name)) seen.set(name, now);
    }
  });
  return { seen, stop: () => child.kill() };
}

const cleanUp = () => kubectl("delete", "configmaps", "-n", "default", "-l", "freelens-measure=apply", "--wait=false");

async function tauriApply(run) {
  const dir = path.join(workdir, `tauri-apply-${run}`);
  mkdirSync(dir);
  const watch = watchConfigMaps();
  await sleep(1500);
  const build = startTauri(dir, { scenario: "apply" });
  try {
    await until(() => build.marks.has("apply-2-answer") || build.marks.has("apply-2-failed"), 120_000, "apply-2");
    if (build.marks.has("apply-2-failed")) throw new Error(`the Tauri apply failed, see ${build.log}`);
    const added = (index) =>
      until(() => [...watch.seen].find(([name]) => name.endsWith(`-${index}`))?.[1], 10_000, `added ${index}`);
    const m = (name) => build.marks.get(name);
    return {
      first: (await added(1)) - m("apply-1-sent"),
      second: (await added(2)) - m("apply-2-sent"),
      firstAnswer: m("apply-1-answer") - m("apply-1-sent"),
      secondAnswer: m("apply-2-answer") - m("apply-2-sent"),
    };
  } finally {
    watch.stop();
    await build.stop();
    cleanUp();
  }
}

async function electronApplyRun(run) {
  const dir = path.join(workdir, `electron-apply-${run}`);
  mkdirSync(dir);
  const watch = watchConfigMaps();
  await sleep(1500);
  const build = await startElectron(dir);
  try {
    const frame = await electronOpen(build);
    const stamp = Date.now();
    const times = {};
    for (const index of [1, 2]) {
      const answer = await electronApply(frame, configMap(`apply-${stamp}-${index}`));
      if (answer.status !== 200 || !JSON.parse(answer.text).callWasSuccessful) {
        throw new Error(`the Electron apply failed: ${answer.status} ${answer.text}`);
      }
      const added = await until(() => watch.seen.get(`apply-${stamp}-${index}`), 10_000, `added ${index}`);
      times[index] = { added: added - answer.sent, answer: answer.answered - answer.sent };
    }
    return {
      first: times[1].added,
      second: times[2].added,
      firstAnswer: times[1].answer,
      secondAnswer: times[2].answer,
    };
  } finally {
    watch.stop();
    await build.stop();
    cleanUp();
  }
}

async function apply() {
  const results = {};
  for (const name of builds) {
    results[name] = [];
    for (let run = 1; run <= runs; run++) {
      const result = name === "tauri" ? await tauriApply(run) : await electronApplyRun(run);
      console.log(`${name} run ${run}: ${JSON.stringify(result)}`);
      results[name].push(result);
    }
  }
  for (const [name, list] of Object.entries(results)) {
    const of = (key) => `${median(list.map((r) => r[key]))} (${list.map((r) => r[key]).join(" / ")})`;
    console.log(
      `${name}: first ${of("first")} ms, second ${of("second")} ms, answer ${of("firstAnswer")} / ${of("secondAnswer")} ms`,
    );
  }
}

// ---------------------------------------------------------------------------
// answers (SC-001, T033)

/** The cases of the routes, as core/tests/kube_tools.rs asserts them for the core. */
const answerCases = [
  ["post not JSON", "POST", "{"],
  ["post not a string", "POST", "42"],
  ["post YAML error", "POST", JSON.stringify("kind: [")],
  ["post ConfigMap", "POST", JSON.stringify(configMap("answers-cm"))],
  ["post the same again", "POST", JSON.stringify(configMap("answers-cm"))],
  ["post refused by kubectl", "POST", JSON.stringify("apiVersion: v1\nkind: NoSuchKind\nmetadata:\n  name: x\n")],
  ["patch name missing", "PATCH", JSON.stringify({ kind: "ConfigMap" })],
  ["patch unknown key", "PATCH", JSON.stringify({ name: "x", kind: "ConfigMap", patch: [], other: 1 })],
  ["patch not found", "PATCH", JSON.stringify({ name: "no-such", kind: "ConfigMap", ns: "default", patch: [] })],
];

async function answers() {
  const dir = path.join(workdir, "electron-answers");
  mkdirSync(dir);
  const build = await startElectron(dir);
  try {
    const frame = await electronOpen(build);
    for (const [name, method, body] of answerCases) {
      const answer = await frame.evaluate(
        async ([method, body]) => {
          const response = await fetch("/api/stack", { method, headers: { "content-type": "application/json" }, body });
          return { status: response.status, type: response.headers.get("content-type"), text: await response.text() };
        },
        [method, body],
      );
      console.log(`${name}: ${answer.status} ${answer.type} ${answer.text.slice(0, 300).replace(/\n/g, "\\n")}`);
    }
  } finally {
    await build.stop();
    kubectl("delete", "configmap", "-n", "default", "answers-cm", "--ignore-not-found");
  }
  // The message execFile gives a command that fails with an empty stderr.
  const message = await new Promise((resolve) =>
    execFile("/bin/sh", ["-c", "exit 3"], (error) => resolve(error?.message)),
  );
  console.log(`execFile message: ${JSON.stringify(message)}`);
}

// ---------------------------------------------------------------------------
// download (SC-004)

/** An API server of Kubernetes 1.36.0 that answers what a connection asks. */
async function fakeCluster() {
  const answers = {
    "/version": { major: "1", minor: "36", gitVersion: "v1.36.0" },
    "/api": { versions: ["v1"] },
    "/apis": { groups: [] },
    "/api/v1": { resources: [{ name: "namespaces", kind: "Namespace", namespaced: false }] },
    "/api/v1/namespaces": {
      kind: "NamespaceList",
      apiVersion: "v1",
      metadata: {},
      items: [{ metadata: { name: "default" } }],
    },
  };
  const server = http.createServer((request, response) => {
    const url = new URL(request.url, "http://x");
    let body = answers[url.pathname];
    if (request.method === "POST" && url.pathname.includes("selfsubject")) {
      body = {
        status: {
          allowed: true,
          incomplete: false,
          resourceRules: [{ verbs: ["*"], apiGroups: ["*"], resources: ["*"] }],
        },
      };
    }
    response.writeHead(body ? 200 : 404, { "content-type": "application/json" });
    response.end(JSON.stringify(body ?? { kind: "Status", code: 404 }));
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const file = path.join(workdir, "fake-1.36.yaml");
  writeFileSync(
    file,
    JSON.stringify({
      apiVersion: "v1",
      kind: "Config",
      "current-context": "kind-fake-136",
      clusters: [{ name: "kind-fake-136", cluster: { server: `http://127.0.0.1:${server.address().port}` } }],
      users: [{ name: "fake", user: { token: "placeholder-token-for-the-fake-cluster" } }],
      contexts: [{ name: "kind-fake-136", context: { cluster: "kind-fake-136", user: "fake" } }],
    }),
  );
  return { file, close: () => server.close() };
}

async function download() {
  const cluster = await fakeCluster();
  const shared = path.join(workdir, "shared-binaries");
  mkdirSync(shared);
  const preferences = { downloadBinariesPath: shared };
  const kubectlFile = path.join(shared, "kubectl/1.36.6/kubectl");
  // Which build put the file in place is told by the file itself, before and
  // after each run (its inode), not by the logs: the Electron build writes
  // its log where the user's own instance writes.
  const inode = () =>
    existsSync(kubectlFile) ? execFileSync("stat", ["-f", "%i", kubectlFile]).toString().trim() : undefined;
  const report = [];
  try {
    for (const name of builds) {
      const dir = path.join(workdir, `${name}-download`);
      mkdirSync(dir);
      const before = inode();
      if (name === "tauri") {
        const build = startTauri(dir, { kubeconfigPath: cluster.file, scenario: "apply", preferences });
        try {
          await until(() => build.marks.has("apply-1-answer") || build.marks.has("apply-1-failed"), 300_000, "apply");
          const log = readFileSync(build.log, "utf8");
          report.push({ name, before, after: inode(), downloadedPerLog: /Downloading kubectl 1\.36\.6/.test(log) });
        } finally {
          await build.stop();
        }
      } else {
        const build = await startElectron(dir, { kubeconfigPath: cluster.file, preferences });
        try {
          const frame = await electronOpen(build, "kind-fake-136");
          await electronApply(frame, configMap("download-check"));
          report.push({ name, before, after: inode() });
        } finally {
          await build.stop();
        }
      }
    }
  } finally {
    cluster.close();
  }
  const digest = existsSync(kubectlFile)
    ? execFileSync("shasum", ["-a", "256", kubectlFile]).toString().split(" ")[0]
    : undefined;
  const pin = JSON.parse(readFileSync("packages/kubectl-versions/build/checksums.json", "utf8"))["1.36.6"][
    "darwin/arm64"
  ].sha256;
  console.log(JSON.stringify({ report, digest, pin, matches: digest === pin }, null, 2));
}

// ---------------------------------------------------------------------------
// ports (SC-009) and secrets (SC-007)

const listening = (pid) =>
  execSync(`lsof -nP -a -p ${pid} -iTCP -sTCP:LISTEN || true`).toString().split("\n").slice(1).filter(Boolean);

async function ports() {
  const lists = startTauri(path.join(workdir, "ports-lists"), { scenario: "lists" });
  try {
    await until(() => lists.marks.has("pods-first-row"), 120_000, "pods-first-row");
    console.log(`lists scenario: ${JSON.stringify(listening(lists.child.pid))}`);
  } finally {
    await lists.stop();
  }
  const applying = startTauri(path.join(workdir, "ports-apply"), { scenario: "apply" });
  try {
    await until(() => applying.marks.has("apply-2-answer"), 120_000, "apply-2-answer");
    console.log(`after an apply: ${JSON.stringify(listening(applying.child.pid))}`);
  } finally {
    await applying.stop();
    cleanUp();
  }
}

function search(dir, needles) {
  const found = [];
  const walk = (current) => {
    for (const entry of readdirSync(current, { withFileTypes: true })) {
      const full = path.join(current, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.isFile()) {
        const text = readFileSync(full).toString("latin1");
        for (const needle of needles) if (text.includes(needle)) found.push(`${full}: ${needle.slice(0, 12)}…`);
      }
    }
  };
  walk(dir);
  return found;
}

async function secrets() {
  const config = readFileSync(kubeconfig, "utf8");
  const needles = [...config.matchAll(/client-(?:key|certificate)-data: (\S+)/g)].flatMap(([, data]) => [
    data,
    Buffer.from(data, "base64").toString("utf8").split("\n")[1] ?? data,
  ]);
  const dir = path.join(workdir, "secrets");
  const build = startTauri(dir, { scenario: "apply" });
  try {
    await until(() => build.marks.has("apply-2-answer"), 120_000, "apply-2-answer");
  } finally {
    await build.stop();
    cleanUp();
  }
  const found = [...search(build.data, needles), ...search(path.dirname(build.log), needles)];
  console.log(found.length ? `found:\n${found.join("\n")}` : "credentials: none found");
}

if (mode === "apply") await apply();
else if (mode === "answers") await answers();
else if (mode === "download") await download();
else if (mode === "ports") await ports();
else await secrets();
