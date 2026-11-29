/**
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

// Checks the port forwards of both builds with the same steps, on the kind
// cluster of specs/baseline.md (specs/012-main-port-forward/research.md, R10).
//
// usage (from the repo root): node specs/012-main-port-forward/measure-port-forward.mjs <mode> <kind kubeconfig> [runs]
//   answers  the Electron build's answers to the cases of SC-003, sent from its
//            cluster frame, as `answer <case> <status> <body>` lines; the
//            core's are printed by the ignored test `the_answers_on_kind` of
//            freelens-tauri/src-tauri/tests/port_forward.rs in the same form
//   traffic  a forward to the pod without a local port and one to the service
//            on a chosen one, in each build: 20 `GET /health` to each, each
//            stopped and its port free within 1 s, started again on the same
//            port and 20 more; the Tauri build restores them from two
//            Electron-form entries of its local storage (SC-001, SC-002, SC-011)
//   quit     the Tauri build, with the pod's forward Active and the service's
//            Disabled, quit with AppleScript: no kubectl of a forward left and
//            the port free within 2 s (SC-005); then started again: the Active
//            one started again and carrying traffic, the Disabled one not
//            (SC-010)
//   secrets  the secret of the access read from the environment of the
//            Tauri build's kubectl, then searched for in its log and data
//            directory (SC-008)
// env: ELECTRON_APP (default freelens/dist/mac-arm64/Freelens.app),
//      TAURI_APP (default the dmg of freelens-tauri/src-tauri/target/release/bundle/dmg),
//      BUILDS (default "electron,tauri")
//
// Every kubectl this script runs gets the kind kubeconfig explicitly, and
// every build a data directory of its own that syncs only that file.

import { execFileSync, execSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { appendFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import http from "node:http";
import { createRequire } from "node:module";
import net from "node:net";
import os from "node:os";
import path from "node:path";

const require = createRequire(path.resolve("freelens/package.json"));
const { chromium } = require("playwright");

const [mode, kubeconfigArg, runsArg] = process.argv.slice(2);
if (!["answers", "traffic", "quit", "secrets"].includes(mode) || !kubeconfigArg) {
  console.error("usage: measure-port-forward.mjs <answers|traffic|quit|secrets> <kind kubeconfig> [runs]");
  process.exit(2);
}
const kubeconfig = path.resolve(kubeconfigArg);
const CONTEXT = "kind-freelens-profile";
const KUBECTL = path.resolve("freelens/binaries/client/darwin/arm64/kubectl");
const FIXTURE = path.resolve("freelens-tauri/src-tauri/tests/fixtures/port-forward/pf-echo.yaml");
const runs = Number(runsArg ?? 5);
const builds = (process.env.BUILDS ?? "electron,tauri").split(",");
const electronApp = process.env.ELECTRON_APP ?? "freelens/dist/mac-arm64/Freelens.app";
const dmgDir = "freelens-tauri/src-tauri/target/release/bundle/dmg";
const tauriSource =
  process.env.TAURI_APP ??
  path.join(dmgDir, (existsSync(dmgDir) ? readdirSync(dmgDir) : []).find((name) => name.endsWith(".dmg")) ?? "");
// The id both builds give the kind context of this file (`cluster_id` of the core).
const clusterId = createHash("md5").update(`${kubeconfig}:${CONTEXT}`).digest("hex");

const workdir = mkdtempSync(path.join(os.tmpdir(), "measure-port-forward-"));
console.log(`workdir=${workdir}`);

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const kubectl = (args, input) =>
  execFileSync(KUBECTL, ["--kubeconfig", kubeconfig, ...args], { env: { ...process.env, KUBECONFIG: "" }, input })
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

// ---------------------------------------------------------------------------
// The workload, the ports, the processes

async function applyWorkload() {
  await until(
    () => {
      try {
        kubectl(["get", "namespace", "pf-measure"]);
        return false;
      } catch {
        return true;
      }
    },
    120_000,
    "the namespace of an earlier run gone",
  );
  const image = kubectl([
    "-n",
    "kube-system",
    "get",
    "deployment",
    "coredns",
    "-o",
    "jsonpath={.spec.template.spec.containers[0].image}",
  ]);
  kubectl(["apply", "-f", "-"], readFileSync(FIXTURE, "utf8").replaceAll("${COREDNS_IMAGE}", image));
  kubectl(["-n", "pf-measure", "wait", "pod/pf-echo", "--for=condition=Ready", "--timeout=60s"]);
}

function deleteWorkload() {
  kubectl(["delete", "namespace", "pf-measure", "--ignore-not-found", "--wait=false"]);
}

/** `GET /health` on a local port: its body, or what went wrong. */
const health = (port) =>
  new Promise((resolve) => {
    const request = http.get({ host: "127.0.0.1", port, path: "/health", timeout: 5000 }, (response) => {
      let body = "";
      response.on("data", (chunk) => (body += chunk));
      response.on("end", () => resolve(body));
    });
    request.on("error", (error) => resolve(`error: ${error.message}`));
    request.on("timeout", () => {
      request.destroy();
      resolve("timeout");
    });
  });

async function twenty(port) {
  let ok = 0;
  for (let i = 0; i < 20; i++) if ((await health(port)) === "OK") ok++;
  return ok;
}

const refused = (port) =>
  new Promise((resolve) => {
    const socket = net.connect({ host: "127.0.0.1", port });
    socket.on("connect", () => {
      socket.destroy();
      resolve(false);
    });
    socket.on("error", (error) => resolve(error.code === "ECONNREFUSED"));
  });

/** How long the port took to refuse connections, or null after `ms`. */
async function freeWithin(port, ms) {
  const started = Date.now();
  while (Date.now() - started < ms) {
    if (await refused(port)) return Date.now() - started;
    await sleep(20);
  }
  return null;
}

const freePort = () =>
  new Promise((resolve) => {
    const server = net.createServer();
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });

const alive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

/** The kubectl port-forwards of the namespace `pf-measure`, as `ps` lists them. */
function forwards() {
  const lines = execSync("ps -axo pid=,command=").toString().split("\n");
  return lines
    .filter((line) => line.includes(" port-forward ") && line.includes("-n pf-measure"))
    .map((line) => Number(line.trim().split(/\s+/)[0]));
}

// ---------------------------------------------------------------------------
// The builds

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

/** The two forwards of the checks, in the form the Electron build's store saves. */
const savedForwards = (servicePort) => [
  {
    kind: "pod",
    namespace: "pf-measure",
    name: "pf-echo",
    port: 8080,
    forwardPort: 0,
    protocol: "http",
    status: "Active",
    address: "localhost",
  },
  {
    kind: "service",
    namespace: "pf-measure",
    name: "pf-echo",
    port: 80,
    forwardPort: servicePort,
    protocol: "http",
    status: "Active",
    address: "localhost",
  },
];

/** Starts the Tauri build with `port_forwards` in its cluster's local storage; `marks` maps a mark to its clock. */
function startTauri(dir, { scenario, forwards: saved }) {
  const data = path.join(dir, "data");
  mkdirSync(path.join(data, "lens-local-storage"), { recursive: true });
  writeFileSync(
    path.join(data, "lens-user-store.json"),
    JSON.stringify({ preferences: { syncKubeconfigEntries: [] } }),
  );
  const storage = path.join(data, "lens-local-storage", `${clusterId}.json`);
  if (saved) writeFileSync(storage, JSON.stringify({ port_forwards: saved }));
  const marks = new Map();
  const log = path.join(dir, "tauri-stdout.log");
  const args = [`--data-dir=${data}`, `--kubeconfig=${kubeconfig}`];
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
  const saved_ = () => JSON.parse(readFileSync(storage, "utf8")).port_forwards ?? [];
  return { child, data, log, marks, saved: saved_, stop: async () => (child.kill(), sleep(1500)) };
}

async function startElectron(dir) {
  const data = path.join(dir, "data");
  mkdirSync(path.join(data, "Freelens"), { recursive: true });
  writeFileSync(
    path.join(data, "Freelens/lens-user-store.json"),
    JSON.stringify({ preferences: { syncKubeconfigEntries: [{ filePath: kubeconfig }] } }),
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

/** Opens the kind cluster in the Electron build and returns its frame once the sidebar shows. */
async function electronOpen(build) {
  const { page } = build;
  await page.click("[data-testid=welcome-menu-container] li a");
  await page.waitForSelector(`div.TableCell >> text='${CONTEXT}'`, { timeout: 30_000 });
  await page.click(`div.TableCell >> text='${CONTEXT}'`);
  const frameElement = await page.waitForSelector("iframe[id^=cluster-frame-]", { timeout: 60_000 });
  const frame = await frameElement.contentFrame();
  await frame.waitForSelector("[data-testid=cluster-sidebar]", { timeout: 120_000 });
  return frame;
}

/** A route of main-port-forward sent from the Electron build's frame, as its store sends it. */
async function electronRoute(frame, method, target) {
  return frame.evaluate(
    async ([method, target]) => {
      const response = await fetch(`/api/pods/port-forward/${target}`, { method });
      return { status: response.status, text: await response.text() };
    },
    [method, target],
  );
}

// ---------------------------------------------------------------------------
// answers (SC-003)

async function answers() {
  await applyWorkload();
  const dir = path.join(workdir, "electron-answers");
  mkdirSync(dir);
  const build = await startElectron(dir);
  const print = (name, answer) => console.log(`answer ${name} ${answer.status} ${answer.text}`);
  try {
    const frame = await electronOpen(build);
    const route = (method, target) => electronRoute(frame, method, target);
    const pod = "pf-measure/pod/pf-echo";
    const started = await route("POST", `${pod}?port=8080&forwardPort=0&address=localhost`);
    print("running-start", started);
    const local = JSON.parse(started.text).port;
    print("running-get", await route("GET", `${pod}?port=8080&forwardPort=${local}`));
    print("started-again", await route("POST", `${pod}?port=8080&forwardPort=${await freePort()}&address=0.0.0.0`));
    print("stop", await route("DELETE", `${pod}?port=8080&forwardPort=${local}`));
    await sleep(1500);
    print("stopped-get", await route("GET", `${pod}?port=8080&forwardPort=${local}`));
    print("stop-without-forward", await route("DELETE", `${pod}?port=8080&forwardPort=${local}`));
    print("no-such-pod", await route("POST", "pf-measure/pod/no-such-pod?port=8080&forwardPort=0&address=localhost"));
    // Both addresses of localhost taken, so that kubectl can bind neither.
    const busy = await freePort();
    const blockers = ["127.0.0.1", "::1"].map((host) => net.createServer().listen(busy, host));
    print(
      "local-port-in-use",
      await route("POST", `pf-measure/service/pf-echo?port=80&forwardPort=${busy}&address=localhost`),
    );
    for (const blocker of blockers) blocker.close();
    print("port-not-a-number", await route("POST", `${pod}?port=abc&forwardPort=0&address=localhost`));
    const again = JSON.parse((await route("POST", `${pod}?port=8080&forwardPort=0&address=localhost`)).text).port;
    kubectl(["-n", "pf-measure", "delete", "pod", "pf-echo", "--wait=true"]);
    print("pod-deleted-get", await route("GET", `${pod}?port=8080&forwardPort=${again}`));
    console.log(`connection after the deletion: ${await health(again)}`);
    await sleep(2000);
    print("pod-deleted-after-a-connection-get", await route("GET", `${pod}?port=8080&forwardPort=${again}`));
  } finally {
    await build.stop();
    deleteWorkload();
  }
}

// ---------------------------------------------------------------------------
// traffic (SC-001, SC-002, SC-011)

async function electronTraffic(run) {
  const dir = path.join(workdir, `electron-traffic-${run}`);
  mkdirSync(dir);
  const build = await startElectron(dir);
  const result = { build: "electron", run };
  try {
    const frame = await electronOpen(build);
    const targets = savedForwards(await freePort()).map(
      (pf) => `${pf.namespace}/${pf.kind}/${pf.name}?port=${pf.port}&forwardPort=${pf.forwardPort}&address=localhost`,
    );
    const ports = [];
    for (const target of targets) {
      const answer = await electronRoute(frame, "POST", target);
      if (answer.status !== 200) throw new Error(`start ${target}: ${answer.status} ${answer.text}`);
      ports.push(JSON.parse(answer.text).port);
    }
    result.ok = await Promise.all(ports.map(twenty));
    const running = forwards();
    result.free = [];
    for (const [index, target] of targets.entries()) {
      await electronRoute(frame, "DELETE", target.replace(/forwardPort=\d+/, `forwardPort=${ports[index]}`));
      result.free.push(await freeWithin(ports[index], 1000));
    }
    await sleep(1000);
    // The kubectl processes of the stopped forwards still running 1 s after the stops.
    result.left = running.filter(alive).length;
    for (const [index, target] of targets.entries()) {
      const answer = await electronRoute(
        frame,
        "POST",
        target.replace(/forwardPort=\d+/, `forwardPort=${ports[index]}`),
      );
      if (answer.status !== 200 || JSON.parse(answer.text).port !== ports[index]) {
        throw new Error(`restart ${target}: ${answer.status} ${answer.text}`);
      }
    }
    result.again = await Promise.all(ports.map(twenty));
    for (const [index, target] of targets.entries()) {
      await electronRoute(frame, "DELETE", target.replace(/forwardPort=\d+/, `forwardPort=${ports[index]}`));
    }
  } finally {
    await build.stop();
  }
  return result;
}

async function tauriTraffic(run) {
  const dir = path.join(workdir, `tauri-traffic-${run}`);
  mkdirSync(dir);
  const build = startTauri(dir, { scenario: "port-forward", forwards: savedForwards(await freePort()) });
  const result = { build: "tauri", run };
  try {
    await until(() => build.marks.has("pf-restored") || build.marks.has("pf-restore-failed"), 120_000, "restore");
    if (!build.marks.has("pf-restored")) throw new Error(`the restore failed, see ${build.log}`);
    const ports = build.saved().map((pf) => pf.forwardPort);
    result.restored = build.saved().map((pf) => `${pf.kind}:${pf.status}`);
    result.ok = await Promise.all(ports.map(twenty));
    const running = forwards();
    result.free = [];
    for (const index of ports.keys()) {
      await until(
        () => build.marks.has(`pf-stopped-${index}`) || build.marks.has(`pf-stop-failed-${index}`),
        60_000,
        `stop ${index}`,
      );
      // The panel waited for the port as the view does; it must be free now.
      result.free.push(build.marks.has(`pf-stopped-${index}`) ? await freeWithin(ports[index], 1000) : null);
    }
    await sleep(1000);
    // The kubectl processes of the stopped forwards; the restart runs new ones.
    result.left = running.filter(alive).length;
    await until(() => build.marks.has("pf-restarted") || build.marks.has("pf-restart-failed"), 60_000, "restart");
    if (!build.marks.has("pf-restarted")) throw new Error(`the restart failed, see ${build.log}`);
    result.samePorts = JSON.stringify(build.saved().map((pf) => pf.forwardPort)) === JSON.stringify(ports);
    result.again = await Promise.all(ports.map(twenty));
    await until(() => build.marks.has("pf-done"), 60_000, "done");
  } finally {
    await build.stop();
  }
  return result;
}

async function traffic() {
  await applyWorkload();
  try {
    for (let run = 1; run <= runs; run++) {
      for (const name of builds) {
        const result = await (name === "electron" ? electronTraffic(run) : tauriTraffic(run));
        console.log(JSON.stringify(result));
      }
    }
  } finally {
    deleteWorkload();
  }
}

// ---------------------------------------------------------------------------
// quit (SC-005), secrets (SC-008)

async function quit() {
  await applyWorkload();
  const dir = path.join(workdir, "tauri-quit");
  mkdirSync(dir);
  // The pod's forward Active, the service's Disabled, as a user leaves them.
  const [pod, service] = savedForwards(await freePort());
  service.status = "Disabled";
  let build = startTauri(dir, { scenario: "port-forward", forwards: [pod, service] });
  try {
    await until(() => build.marks.has("pf-restored"), 120_000, "restore");
    const saved = build.saved();
    // The restore lists the Disabled entries first, as the Electron build's store does.
    const port = saved.find((pf) => pf.kind === "pod").forwardPort;
    console.log(`before the quit: ${forwards().length} kubectl, statuses ${saved.map((pf) => pf.status).join(", ")}`);
    const quitAt = Date.now();
    // The quit of the menu, which reaches the exit handler; one copy runs at a time.
    execFileSync("osascript", ["-e", 'tell application id "app.freelens.FreelensSpike" to quit']);
    const gone = await until(
      async () => (forwards().length === 0 && (await refused(port)) ? Date.now() - quitAt : 0),
      10_000,
      "the forwards end",
    ).catch(() => null);
    console.log(
      `after the quit (SC-005): ${gone === null ? "kubectl or its port left after 10 s" : `gone and free after ${gone} ms`}`,
    );
    await build.stop();
    // Started again on the same data directory (SC-010).
    build = startTauri(dir, { scenario: "port-forward" });
    await until(() => build.marks.has("pf-restored"), 120_000, "restore after the restart");
    const again = build.saved();
    console.log(
      `after the restart (SC-010): ${forwards().length} kubectl, statuses ${again.map((pf) => `${pf.kind}:${pf.status}`).join(", ")}, ` +
        `${await twenty(again.find((pf) => pf.kind === "pod").forwardPort)}/20 OK on the pod's port`,
    );
  } finally {
    await build.stop();
    deleteWorkload();
  }
}

function search(dir, needle) {
  const found = [];
  const walk = (current) => {
    for (const entry of readdirSync(current, { withFileTypes: true })) {
      const file = path.join(current, entry.name);
      if (entry.isDirectory()) walk(file);
      // A file the build removed meanwhile, such as its lock, holds nothing.
      else if (existsSync(file) && readFileSync(file).includes(needle)) found.push(file);
    }
  };
  walk(dir);
  return found;
}

async function secrets() {
  await applyWorkload();
  const dir = path.join(workdir, "tauri-secrets");
  mkdirSync(dir);
  const build = startTauri(dir, { scenario: "port-forward", forwards: savedForwards(await freePort()) });
  let secret;
  try {
    await until(() => build.marks.has("pf-restored"), 120_000, "restore");
    const [pid] = forwards();
    const environment = execFileSync("ps", ["-E", "-p", String(pid), "-o", "command="]).toString();
    secret = /FREELENS_PROXY_TOKEN=(\S+)/.exec(environment)?.[1];
    if (!secret) throw new Error("no secret in the environment of the forward's kubectl");
    await until(() => build.marks.has("pf-done"), 120_000, "done");
  } finally {
    await build.stop();
    deleteWorkload();
  }
  const found = [...search(build.data, secret), ...search(path.dirname(build.log), secret)];
  console.log(found.length ? `secret found in:\n${found.join("\n")}` : "secret: none found");
}

if (mode === "answers") await answers();
else if (mode === "traffic") await traffic();
else if (mode === "quit") await quit();
else await secrets();
