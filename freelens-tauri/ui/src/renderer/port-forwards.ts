/**
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

// The Port Forwards panel of a cluster frame (specs/012-main-port-forward,
// contracts/panel.md): it starts, stops and lists the cluster's port forwards
// through the core's routes, and keeps the list in the frame's local storage
// under `port_forwards`, as the Electron build's PortForwardStore does
// (research R8). The renderer's own Port Forwarding view replaces it.

import { getRequestChannel } from "@freelensapp/messaging";

import type { RequestFromChannel } from "@freelensapp/messaging";

/** `ForwardedPort` of the Electron build's renderer (data-model.md "Saved forward"). */
export interface ForwardedPort {
  kind: string;
  namespace: string;
  name: string;
  port: number;
  forwardPort: number;
  protocol?: string;
  status?: "Active" | "Disabled";
  address?: string;
}

// Declared by id, as the pages declare their channels.
const readStorageChannel = getRequestChannel<{ clusterId?: string }, Record<string, unknown>>(
  "lens-local-storage:read",
);
const writeStorageChannel = getRequestChannel<{ clusterId?: string; state: Record<string, unknown> }, void>(
  "lens-local-storage:write",
);
const waitUntilPortFreeChannel = getRequestChannel<{ port: number }, void>("wait-until-port-free");

const STORAGE_KEY = "port_forwards";
export const RESTORE_FAILED = "One or more port-forwards could not be started";

/** `portForwardsEqual`: the same kind, name, namespace and port. */
const same = (a: ForwardedPort, b: ForwardedPort) =>
  a.kind === b.kind && a.name === b.name && a.namespace === b.namespace && Number(a.port) === Number(b.port);

const routeOf = (pf: ForwardedPort) =>
  `/api/pods/port-forward/${encodeURIComponent(pf.namespace)}/${encodeURIComponent(pf.kind)}/${encodeURIComponent(pf.name)}`;

/** A route's answer as `apiBase` takes it: the JSON body, or a failure with its message. */
async function call<T>(method: string, pf: ForwardedPort, query: Record<string, string | number>): Promise<T> {
  const search = new URLSearchParams(Object.entries(query).map(([key, value]) => [key, String(value)]));
  const response = await fetch(`${routeOf(pf)}?${search}`, { method });
  const text = await response.text();
  let body: unknown;
  try {
    body = JSON.parse(text);
  } catch {
    body = undefined;
  }
  if (!response.ok) {
    const message = (body as { message?: string } | undefined)?.message;
    throw new Error(message ?? (text || `${response.status} ${response.statusText}`));
  }
  return body as T;
}

function labelled<K extends keyof HTMLElementTagNameMap>(tag: K, label: string): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  element.setAttribute("aria-label", label);
  return element;
}

function button(text: string, onClick: () => void, label = text): HTMLButtonElement {
  const element = labelled("button", label);
  element.type = "button";
  element.textContent = text;
  element.addEventListener("click", onClick);
  return element;
}

export class PortForwardsPanel {
  readonly element = labelled("section", "Port forwards");
  /** The saved forwards, in the order they were added. */
  readonly entries: ForwardedPort[] = [];
  private readonly alert = document.createElement("p");
  private readonly table = labelled("table", "Forwards");
  private readonly kind = labelled("select", "Kind");
  private readonly namespace = labelled("input", "Namespace");
  private readonly name = labelled("input", "Name");
  private readonly port = labelled("input", "Port");
  private readonly localPort = labelled("input", "Local port");
  private rendering = 0;
  private restoring?: Promise<boolean>;

  constructor(
    private readonly request: Promise<RequestFromChannel>,
    private readonly clusterId: string,
  ) {
    this.element.hidden = true;
    const heading = document.createElement("h2");
    heading.textContent = "Port Forwards";
    this.kind.append(new Option("pod", "pod"), new Option("service", "service"));
    for (const input of [this.port, this.localPort]) {
      input.type = "number";
      input.min = "1";
      input.max = "65535";
    }
    this.alert.setAttribute("role", "alert");
    this.alert.hidden = true;
    const start = button("Start", () => void this.startFromForm());
    this.element.append(
      heading,
      this.kind,
      this.namespace,
      this.name,
      this.port,
      this.localPort,
      start,
      this.alert,
      this.table,
    );
  }

  private show(message?: string): void {
    this.alert.textContent = message ?? "";
    this.alert.hidden = !message;
  }

  private async storage(): Promise<Record<string, unknown>> {
    const request = await this.request;
    const state = await request(readStorageChannel, { clusterId: this.clusterId });
    return state && typeof state === "object" ? state : {};
  }

  /** Writes the list, keeping the other keys of the frame's file. */
  private async save(): Promise<void> {
    const request = await this.request;
    const state = await this.storage();
    state[STORAGE_KEY] = this.entries;
    await request(writeStorageChannel, { clusterId: this.clusterId, state });
  }

  /** `PortForwardStore.init()`: once per page, the saved forwards added back and the Active ones started. */
  restore(): Promise<boolean> {
    this.restoring ??= (async () => {
      const state = await this.storage().catch((): Record<string, unknown> => ({}));
      const saved = state[STORAGE_KEY];
      let restored = true;
      if (Array.isArray(saved) && saved.length > 0) {
        const entries = saved as ForwardedPort[];
        await Promise.all(entries.filter((pf) => pf.status === "Disabled").map((pf) => this.add(pf)));
        const results = await Promise.allSettled(
          entries.filter((pf) => !pf.status || pf.status === "Active").map((pf) => this.add(pf)),
        );
        if (results.some((result) => result.status === "rejected" || result.value.status === "Disabled")) {
          restored = false;
          this.show(RESTORE_FAILED);
        }
      }
      await this.render();
      return restored;
    })();
    return this.restoring;
  }

  /** `add`: the existing entry, or a new one, started unless it is Disabled. */
  async add(portForward: ForwardedPort): Promise<ForwardedPort> {
    const existing = this.entries.find((pf) => same(pf, portForward));
    if (existing) {
      return existing;
    }
    const entry: ForwardedPort = {
      ...portForward,
      protocol: portForward.protocol ?? "http",
      status: portForward.status ?? "Active",
      address: portForward.address ?? "localhost",
    };
    this.entries.push(entry);
    if (entry.status === "Active") {
      await this.start(entry);
    } else {
      await this.save();
    }
    return entry;
  }

  /** `start`: Active with the port the core answers, or Disabled. */
  async start(pf: ForwardedPort): Promise<ForwardedPort> {
    try {
      const answer = await call<{ port: number }>("POST", pf, {
        port: pf.port,
        forwardPort: pf.forwardPort,
        address: pf.address ?? "localhost",
      });
      pf.forwardPort = answer.port;
      pf.status = "Active";
    } catch (error) {
      pf.status = "Disabled";
      this.show(error instanceof Error ? error.message : String(error));
    }
    await this.save();
    return pf;
  }

  /** `stop`: the forward stopped and its port free, then Disabled; a failure keeps the status. */
  async stop(pf: ForwardedPort): Promise<void> {
    try {
      await call("DELETE", pf, { port: pf.port, forwardPort: pf.forwardPort });
      const request = await this.request;
      await request(waitUntilPortFreeChannel, { port: Number(pf.forwardPort) });
    } catch (error) {
      this.show(error instanceof Error ? error.message : String(error));
      throw error;
    }
    pf.status = "Disabled";
    await this.save();
  }

  /** `remove`: stopped first, a failure of a Disabled one ignored, then dropped. */
  async remove(pf: ForwardedPort): Promise<void> {
    try {
      await this.stop(pf);
    } catch {
      // stopped or not, it is removed, as the store removes it
    }
    const index = this.entries.findIndex((entry) => same(entry, pf));
    if (index >= 0) {
      this.entries.splice(index, 1);
    }
    await this.save();
  }

  private async startFromForm(): Promise<void> {
    this.show();
    const local = this.localPort.value.trim();
    await this.add({
      kind: this.kind.value,
      namespace: this.namespace.value.trim(),
      name: this.name.value.trim(),
      port: Number(this.port.value),
      forwardPort: local ? Number(local) : 0,
    });
    await this.render();
  }

  private async act(action: () => Promise<unknown>): Promise<void> {
    this.show();
    await action().catch(() => {});
    await this.render();
  }

  /** The rows, each with the status and the local port the core answers now. */
  async render(): Promise<void> {
    const turn = ++this.rendering;
    const states = await Promise.all(
      this.entries.map((pf) =>
        call<{ port: number | null }>("GET", pf, { port: pf.port, forwardPort: pf.forwardPort }).then(
          (answer) => answer.port,
          () => null,
        ),
      ),
    );
    if (turn !== this.rendering) {
      return;
    }
    const head = document.createElement("tr");
    for (const title of ["Kind", "Namespace", "Name", "Port", "Local port", "Status", ""]) {
      const cell = document.createElement("th");
      cell.textContent = title;
      head.append(cell);
    }
    const rows = this.entries.map((pf, index) => {
      const local = states[index];
      const active = local !== null;
      const row = document.createElement("tr");
      for (const text of [
        pf.kind,
        pf.namespace,
        pf.name,
        pf.port,
        local ?? pf.forwardPort,
        active ? "Active" : "Disabled",
      ]) {
        const cell = document.createElement("td");
        cell.textContent = String(text);
        row.append(cell);
      }
      const what = `${pf.namespace}/${pf.kind}/${pf.name}:${pf.port}`;
      const actions = document.createElement("td");
      actions.append(
        active
          ? button("Stop", () => void this.act(() => this.stop(pf)), `Stop ${what}`)
          : button("Start", () => void this.act(() => this.start(pf)), `Start ${what}`),
        button("Remove", () => void this.act(() => this.remove(pf)), `Remove ${what}`),
      );
      row.append(actions);
      return row;
    });
    this.table.replaceChildren(head, ...rows);
  }
}

/**
 * `--scenario=port-forward` (contracts/panel.md): the saved forwards restored,
 * then stopped and started again on their local ports, with a mark after each
 * step and 10 s for the measurement script's requests after each start.
 */
export async function runPortForwardScenario(panel: PortForwardsPanel, mark: (name: string) => void): Promise<void> {
  const pause = () => new Promise((resolve) => setTimeout(resolve, 10_000));
  mark((await panel.restore()) ? "pf-restored" : "pf-restore-failed");
  await pause();
  const active = panel.entries.filter((pf) => pf.status === "Active");
  for (const [index, pf] of active.entries()) {
    try {
      await panel.stop(pf);
      mark(`pf-stopped-${index}`);
    } catch {
      mark(`pf-stop-failed-${index}`);
    }
  }
  const started = await Promise.all(active.map((pf) => panel.start(pf)));
  mark(started.every((pf) => pf.status === "Active") ? "pf-restarted" : "pf-restart-failed");
  await panel.render();
  await pause();
  for (const pf of active) {
    await panel.stop(pf).catch(() => {});
  }
  await panel.render();
  mark("pf-done");
}
