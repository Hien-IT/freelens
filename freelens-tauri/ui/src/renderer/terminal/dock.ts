/**
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

// The terminal dock of a page (specs/005-terminal-pty, research R13): its
// tabs, kept in the page's storage so that a reload reopens and resumes them.

import "@xterm/xterm/css/xterm.css";
import "./terminal.css";

import { clusterShellTokenChannel, standaloneShellTokenChannel, terminalServerMessageChannel } from "./channels";
import { defaultSettings, followSettings } from "./settings";
import { TerminalView } from "./terminal";

import type { TerminalOpenRequest, Transport } from "./channels";
import type { TerminalSettings } from "./settings";

/** The dock of the main window's standalone terminals, or of one cluster's. */
export type DockScope = { kind: "standalone" } | { kind: "cluster"; clusterId: string };

interface SavedTab {
  id: string;
  title: string;
  open: Omit<TerminalOpenRequest, "id" | "shellToken">;
}

export class Dock {
  readonly element = document.createElement("section");
  private readonly tabsBar = document.createElement("div");
  private readonly body = document.createElement("div");
  private readonly tabs = new Map<string, { view: TerminalView; button: HTMLButtonElement; saved: SavedTab }>();
  private selected?: string;
  private settings: TerminalSettings = defaultSettings;
  private readonly storageKey: string;
  private resizeTimer?: ReturnType<typeof setTimeout>;

  constructor(
    private readonly transport: Transport,
    private readonly scope: DockScope,
  ) {
    this.storageKey = scope.kind === "cluster" ? `terminal-tabs:${scope.clusterId}` : "terminal-tabs:standalone";
    this.element.className = "terminal-dock";
    this.element.setAttribute("aria-label", "Terminals");
    this.tabsBar.className = "terminal-tabs";
    this.tabsBar.setAttribute("role", "tablist");
    this.body.className = "terminal-body";
    const add = document.createElement("button");
    add.type = "button";
    add.textContent = "New terminal";
    add.addEventListener("click", () => this.add());
    this.element.append(this.tabsBar, add, this.body);

    transport.listen("terminal-dock", terminalServerMessageChannel, (message) =>
      this.tabs.get(message.id)?.view.receive(message),
    );
    new ResizeObserver(() => this.fitSelected()).observe(this.body);
    window.addEventListener("resize", () => {
      clearTimeout(this.resizeTimer);
      this.resizeTimer = setTimeout(() => this.fitSelected(), 250);
    });
  }

  /** Loads the settings and reopens the tabs a reload left. */
  async start(): Promise<void> {
    this.settings = await followSettings(this.transport, (settings) => {
      this.settings = settings;
      for (const { view } of this.tabs.values()) {
        view.applySettings(settings);
      }
    });
    for (const saved of this.saved()) {
      this.open(saved);
    }
  }

  /** Opens a new terminal: a node terminal when `node` is given. */
  add(node?: string): string {
    const id = crypto.randomUUID();
    const count = this.tabs.size + 1;
    const title = node ? `Node: ${node}` : `Terminal ${count}`;
    const open: SavedTab["open"] =
      this.scope.kind === "standalone" ? { type: "standalone" } : node ? { type: "node", node } : {};
    this.open({ id, title, open });
    this.save();
    return id;
  }

  /** The terminal of tab `id`, for the scenario. */
  view(id: string): TerminalView | undefined {
    return this.tabs.get(id)?.view;
  }

  close(id: string): void {
    const tab = this.tabs.get(id);
    if (!tab) {
      return;
    }
    tab.view.close();
    tab.view.element.remove();
    tab.button.parentElement?.remove();
    this.tabs.delete(id);
    this.save();
    if (this.selected === id) {
      this.selected = undefined;
      const next = this.tabs.keys().next();
      if (!next.done) {
        this.select(next.value);
      }
    }
  }

  private open(saved: SavedTab): void {
    const view = new TerminalView(
      this.transport,
      {
        id: saved.id,
        open: saved.open,
        token: () =>
          this.scope.kind === "standalone"
            ? this.transport.request(standaloneShellTokenChannel, saved.id)
            : this.transport.request(clusterShellTokenChannel, [this.scope.clusterId, saved.id]),
      },
      this.settings,
    );
    const tab = document.createElement("span");
    tab.className = "terminal-tab";
    const button = document.createElement("button");
    button.type = "button";
    button.setAttribute("role", "tab");
    button.textContent = saved.title;
    button.addEventListener("click", () => this.select(saved.id));
    const close = document.createElement("button");
    close.type = "button";
    close.textContent = "×";
    close.setAttribute("aria-label", `Close ${saved.title}`);
    close.addEventListener("click", () => this.close(saved.id));
    tab.append(button, close);
    this.tabsBar.append(tab);
    this.body.append(view.element);
    this.tabs.set(saved.id, { view, button, saved });
    this.select(saved.id);
    void view.connect();
  }

  private select(id: string): void {
    this.selected = id;
    for (const [tabId, { view, button }] of this.tabs) {
      const shown = tabId === id;
      view.element.hidden = !shown;
      button.setAttribute("aria-selected", String(shown));
    }
    this.fitSelected();
    this.tabs.get(id)?.view.focus();
  }

  private fitSelected(): void {
    if (this.selected) {
      this.tabs.get(this.selected)?.view.fit();
    }
  }

  private saved(): SavedTab[] {
    try {
      const value = JSON.parse(localStorage.getItem(this.storageKey) ?? "[]");
      return Array.isArray(value) ? value : [];
    } catch {
      return [];
    }
  }

  private save(): void {
    try {
      localStorage.setItem(this.storageKey, JSON.stringify([...this.tabs.values()].map(({ saved }) => saved)));
    } catch {
      // the tabs are not kept across a reload then
    }
  }
}
