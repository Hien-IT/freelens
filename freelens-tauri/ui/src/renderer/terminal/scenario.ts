/**
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

// The scenario of `--scenario=terminal` (specs/005-terminal-pty, research R16):
// the page opens terminals on the channels, as the dock does without drawing
// them, and marks the times through `/api/mark`. `measure-terminal.mjs` runs
// the same steps in the Electron build over its socket.

import {
  clusterShellTokenChannel,
  standaloneShellTokenChannel,
  terminalClientMessageChannel,
  terminalCloseChannel,
  terminalOpenChannel,
  terminalServerMessageChannel,
} from "./channels";

import type { Transport } from "./channels";
import type { DockScope } from "./dock";

const ECHOES = 200;
const LETTERS = "abcdefghijklmnopqrstuvwxyz";
/** The throughput command; the marker is printed whole only by `echo`. */
const THROUGHPUT = 'head -c 10000000 /dev/urandom | base64; echo te-""end\r';

/**
 * The command of mode `environment`: what the terminal sees, written where
 * the script reads it when it set `FREELENS_MEASURE_DIR`.
 */
const environmentCommand = (kind: string) =>
  `[ -n "$FREELENS_MEASURE_DIR" ] && { d="$FREELENS_MEASURE_DIR/tauri-${kind}"; env -0 > "$d.env"; kubectl get ns > "$d.kubectl" 2>&1; helm list -A > "$d.helm" 2>&1; pwd > "$d.pwd"; }; echo te-""env\r`;

const now = () => Math.round(performance.timeOrigin + performance.now());
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** A terminal of the scenario: the end of what it printed and how much. */
class Probe {
  tail = "";
  count = 0;
  last = performance.now();
  errors: string[] = [];
  connected = false;
  private waiters: Array<() => void> = [];

  constructor(
    readonly id: string,
    private readonly transport: Transport,
  ) {}

  push(text: string): void {
    this.tail = (this.tail + text).slice(-4096);
    this.count += text.length;
    this.last = performance.now();
    this.wake();
  }

  error(message: string): void {
    this.errors.push(message);
    this.wake();
  }

  connect(): void {
    this.connected = true;
    this.wake();
  }

  private wake(): void {
    for (const waiter of this.waiters.splice(0)) {
      waiter();
    }
  }

  type(data: string): void {
    this.transport.send(terminalClientMessageChannel, { id: this.id, message: { type: "stdin", data } });
  }

  resize(width: number, height: number): void {
    this.transport.send(terminalClientMessageChannel, {
      id: this.id,
      message: { type: "resize", data: { width, height } },
    });
  }

  /** The pid of the shell, which it prints. */
  async pid(): Promise<string> {
    await this.run("printf 'P%sQ\\n' $$\r", "Q\r\n", 5000);
    return /P(\d+)Q\r\n/.exec(this.tail)?.[1] ?? "none";
  }

  async until(done: () => boolean, timeoutMs: number, what: string): Promise<void> {
    const deadline = performance.now() + timeoutMs;
    while (!done()) {
      const left = deadline - performance.now();
      if (left <= 0) {
        throw new Error(`timeout: ${what}`);
      }
      await Promise.race([new Promise<void>((resolve) => this.waiters.push(resolve)), sleep(left)]);
    }
  }

  /** Waits until nothing was printed for `ms`. */
  async quiet(ms: number): Promise<void> {
    for (let idle = performance.now() - this.last; idle < ms; idle = performance.now() - this.last) {
      await sleep(ms - idle);
    }
  }

  /** Types `command` and waits for `marker`; gives the time in microseconds. */
  async run(command: string, marker: string, timeoutMs: number): Promise<number> {
    this.tail = "";
    const sent = performance.now();
    this.type(command);
    await this.until(() => this.tail.includes(marker), timeoutMs, marker);
    return Math.round((performance.now() - sent) * 1000);
  }

  /** Waits for the shell's first output, then for a command it runs. */
  async ready(): Promise<void> {
    await this.until(() => this.count > 0 || this.errors.length > 0, 120_000, "first output");
    if (this.count === 0) {
      throw new Error(this.errors[0]);
    }
    for (let attempt = 0; ; attempt++) {
      await this.quiet(500);
      try {
        await this.run('echo te-""ready\r', "te-ready", 3000);
        return;
      } catch (error) {
        if (attempt === 10) {
          throw error;
        }
      }
    }
  }
}

/** The page's terminals of the scenario, by id. */
class Probes {
  private readonly probes = new Map<string, Probe>();

  constructor(
    private readonly transport: Transport,
    private readonly scope: DockScope,
  ) {
    transport.listen("terminal-scenario", terminalServerMessageChannel, (message) => {
      const probe = this.probes.get(message.id);
      if (message.type === "stdout") {
        probe?.push(message.text);
      } else if (message.type === "connected") {
        probe?.connect();
      } else if (message.type === "status" && message.data.level === "error") {
        probe?.error(message.data.message);
      }
    });
  }

  /**
   * Opens a terminal of the page's scope, a node terminal with `node`, and
   * waits until its shell runs commands.
   */
  async open(node?: string): Promise<Probe> {
    const probe = await this.request(crypto.randomUUID(), node);
    await probe.ready();
    return probe;
  }

  /** Opens terminal `id` again, as a reloaded view does; waits for `connected` and its last output. */
  async resume(id: string): Promise<Probe> {
    const probe = await this.request(id);
    await probe.until(() => probe.connected && probe.count > 0, 10_000, "resume");
    return probe;
  }

  private async request(id: string, node?: string): Promise<Probe> {
    const probe = new Probe(id, this.transport);
    this.probes.set(probe.id, probe);
    if (this.scope.kind === "standalone") {
      const shellToken = await this.transport.request(standaloneShellTokenChannel, probe.id);
      await this.transport.request(terminalOpenChannel, { id: probe.id, type: "standalone", shellToken });
    } else {
      const shellToken = await this.transport.request(clusterShellTokenChannel, [this.scope.clusterId, probe.id]);
      await this.transport.request(
        terminalOpenChannel,
        node ? { id: probe.id, type: "node", node, shellToken } : { id: probe.id, shellToken },
      );
    }
    return probe;
  }

  close(probe: Probe): void {
    this.transport.send(terminalCloseChannel, { id: probe.id });
    this.probes.delete(probe.id);
  }
}

/** Mode `speed` of research R16: each typed character to its echo, then 10 MB of output. */
async function speed(probe: Probe, marks: string[]): Promise<void> {
  for (let index = 0; index < ECHOES; index++) {
    await probe.quiet(30);
    const before = probe.count;
    const sent = performance.now();
    probe.type(LETTERS[index % LETTERS.length]);
    await probe.until(() => probe.count > before, 5000, "echo");
    const micros = Math.round((performance.now() - sent) * 1000);
    marks.push(`te-e-${String(index).padStart(3, "0")}-u${micros}-${now()}`);
  }
  // Ctrl+U empties the line before the next command.
  probe.type("\x15");
  await probe.quiet(300);
  const micros = await probe.run(THROUGHPUT, "te-end", 300_000);
  marks.push(`te-t-u${micros}-${now()}`);
}

async function mark(name: string): Promise<void> {
  await fetch(`/api/mark?name=${name}-${now()}`);
}

/** What the main window lets the scenario do besides its terminals. */
export interface ScenarioOptions {
  /** Disconnects the second of two kind clusters; gives its id, else nothing. */
  disconnectOne?: () => string | undefined;
}

/**
 * Mode `life` of research R16 in the main window: three standalone terminals,
 * one closed, one resized; then, once the frames have reloaded, a cluster's
 * disconnect. The script checks the shells by the pids marked.
 */
async function life(probes: Probes, options: ScenarioOptions): Promise<void> {
  const opened = [await probes.open(), await probes.open(), await probes.open()];
  const pids: string[] = [];
  for (const probe of opened) {
    pids.push(await probe.pid());
    await mark(`te-lp-standalo-${pids.at(-1)}`);
  }
  probes.close(opened[0]);
  await mark(`te-closed-${pids[0]}`);
  const resized = opened[1];
  const sent = performance.now();
  resized.resize(100, 40);
  await resized.run('stty size; echo te-""size\r', "te-size", 5000);
  const micros = Math.round((performance.now() - sent) * 1000);
  await mark(resized.tail.includes("40 100") ? `te-size-u${micros}` : "te-size-bad");
  await sleep(30_000);
  const disconnected = options.disconnectOne?.();
  if (disconnected) {
    await mark(`te-dc-${disconnected.slice(0, 8)}`);
  }
  await mark("te-life-done");
}

const RESUME_KEY = "terminal-scenario-resume";

/**
 * Mode `life` in a cluster frame: its terminal's pid, a reload, and the time
 * from the open of the reloaded frame to `connected` and the last output.
 */
async function frameLife(probes: Probes, probe: Probe, tag: string): Promise<void> {
  await mark(`te-lp-${tag}-${await probe.pid()}`);
  // quickstart.md section 3: a node terminal runs `hostname` on its node,
  // then closes; the script looks for its pod afterwards.
  const { items } = (await (await fetch("/api-kube/api/v1/nodes")).json()) as {
    items: Array<{ metadata: { name: string } }>;
  };
  const node = items[0]?.metadata.name;
  if (node) {
    const shell = await probes.open(node);
    await shell.run('hostname; echo te-""host\r', "te-host", 30_000);
    await mark(`te-node-${shell.tail.includes(node) ? "ok" : "bad"}-${tag}`);
    probes.close(shell);
  }
  sessionStorage.setItem(RESUME_KEY, probe.id);
  location.reload();
}

async function resumeAfterReload(probes: Probes, id: string, tag: string): Promise<void> {
  const sent = performance.now();
  const probe = await probes.resume(id);
  const micros = Math.round((performance.now() - sent) * 1000);
  await mark(`te-rs-${tag}-u${micros}`);
  await mark(`te-lr-${tag}-${await probe.pid()}`);
}

/**
 * Runs the scenario: in the main window, mode `environment` of the standalone
 * terminal, then mode `speed`, then mode `life`; in a cluster frame, mode
 * `environment` of a cluster terminal, then mode `life`. The timed marks are
 * posted after the timed steps, so that no mark request runs during one.
 */
export async function runTerminalScenario(
  transport: Transport,
  scope: DockScope,
  options: ScenarioOptions = {},
): Promise<void> {
  const probes = new Probes(transport, scope);
  const kind = scope.kind;
  const tag = scope.kind === "cluster" ? scope.clusterId.slice(0, 8) : "standalo";
  try {
    const reloaded = scope.kind === "cluster" ? sessionStorage.getItem(RESUME_KEY) : null;
    if (reloaded) {
      sessionStorage.removeItem(RESUME_KEY);
      await resumeAfterReload(probes, reloaded, tag);
      return;
    }
    const probe = await probes.open();
    await probe.run(environmentCommand(kind), "te-env", 60_000);
    await mark(`te-env-${kind}`);
    if (scope.kind === "cluster") {
      await frameLife(probes, probe, tag);
      return;
    }
    const marks: string[] = [];
    await speed(probe, marks);
    for (const timed of marks) {
      await fetch(`/api/mark?name=${timed}`);
    }
    probes.close(probe);
    await mark(`te-done-${kind}`);
    await life(probes, options);
  } catch (error) {
    console.error("[TERMINAL-SCENARIO]:", error);
    // The reason, in the letters a mark may have.
    const reason = String(error instanceof Error ? error.message : error)
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-|-$/g, "")
      .slice(0, 12);
    await mark(`te-failed-${kind.slice(0, 1)}-${reason}`);
  }
}
