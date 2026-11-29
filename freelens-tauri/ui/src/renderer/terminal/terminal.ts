/**
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

// One terminal of a dock: an xterm drawn as the renderer's terminal draws it
// (renderer/components/dock/terminal/terminal.ts and renderer/api/terminal-api.ts),
// talking to the core on the channels of specs/005-terminal-pty.

import { FitAddon } from "@xterm/addon-fit";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { Terminal } from "@xterm/xterm";
import {
  clipboardReadChannel,
  clipboardWriteChannel,
  terminalClientMessageChannel,
  terminalCloseChannel,
  terminalOpenChannel,
} from "./channels";
import { macKeyData } from "./keys";
import { loadFont } from "./settings";

import type { TerminalOpenRequest, TerminalServerMessage, Transport } from "./channels";
import type { TerminalSettings } from "./settings";

const eraseLine = "\x1b[2K\r";
const gray = "\x1b[90m";
const red = "\x1b[31m";
const noColor = "\x1b[0m";

export interface TerminalOptions {
  id: string;
  open: Omit<TerminalOpenRequest, "id" | "shellToken">;
  /** A fresh token for this terminal, from the page's token channel. */
  token: () => Promise<string>;
}

export class TerminalView {
  readonly element = document.createElement("div");
  private readonly xterm: Terminal;
  private readonly fitAddon = new FitAddon();
  private ready = false;
  private firstReady = true;
  private sticky = false;
  private sentSize?: { cols: number; rows: number };

  constructor(
    private readonly transport: Transport,
    private readonly options: TerminalOptions,
    private settings: TerminalSettings,
  ) {
    this.element.className = "terminal-view";
    this.xterm = new Terminal({
      cursorBlink: true,
      cursorStyle: "bar",
      fontSize: settings.fontSize,
      fontFamily: settings.fontFamily,
    });
    this.xterm.loadAddon(this.fitAddon);
    this.xterm.loadAddon(new WebLinksAddon());
    this.xterm.open(this.element);
    this.xterm.attachCustomKeyEventHandler(this.keyHandler);
    this.xterm.onData((data) => this.input(data));
    this.xterm.onSelectionChange(() => {
      const selection = this.xterm.getSelection().trim();
      if (this.settings.copyOnSelect && selection) {
        void this.copy(selection);
      }
    });
    this.element.addEventListener("contextmenu", (event) => {
      if (this.settings.copyOnSelect) {
        event.preventDefault();
        void this.paste();
      }
    });
    void loadFont(settings.fontFamily).then(() => this.fit());
  }

  get id(): string {
    return this.options.id;
  }

  /** Asks for a token and opens the terminal, or resumes it in the core. */
  async connect(): Promise<void> {
    this.ready = false;
    this.status("Connecting ...", "info");
    try {
      const shellToken = await this.options.token();
      await this.transport.request(terminalOpenChannel, { id: this.options.id, ...this.options.open, shellToken });
    } catch (error) {
      this.status(error instanceof Error ? error.message : String(error), "error");
    }
  }

  /** A message of the core for this terminal. */
  receive(message: TerminalServerMessage): void {
    switch (message.type) {
      case "stdout":
        if (!this.ready) {
          this.onReady();
        }
        this.xterm.write(message.text);
        break;
      case "status":
        this.status(message.data.message, message.data.level);
        break;
      case "connected":
        this.onReady();
        break;
    }
  }

  /** The tab closes: the core ends the shell. */
  close(): void {
    this.transport.send(terminalCloseChannel, { id: this.options.id });
    this.xterm.dispose();
  }

  focus(): void {
    this.xterm.focus();
  }

  /** Fits the terminal to its element and tells the core its size if it changed. */
  fit(): void {
    if (!this.element.isConnected || this.element.offsetParent === null) {
      return;
    }
    this.fitAddon.fit();
    this.sendSize();
  }

  applySettings(settings: TerminalSettings): void {
    this.settings = settings;
    this.xterm.options.fontSize = settings.fontSize;
    this.xterm.options.fontFamily = settings.fontFamily;
    void loadFont(settings.fontFamily).then(() => this.fit());
  }

  /** Types `data` into the shell, as a keystroke would; for the scenario. */
  input(data: string): void {
    if (!this.ready) {
      return;
    }
    this.transport.send(terminalClientMessageChannel, { id: this.options.id, message: { type: "stdin", data } });
  }

  /** The text the terminal shows, for the scenario. */
  text(): string {
    const buffer = this.xterm.buffer.active;
    const lines: string[] = [];
    for (let line = 0; line < buffer.length; line++) {
      lines.push(buffer.getLine(line)?.translateToString(true) ?? "");
    }
    return lines.join("\n");
  }

  private onReady(): void {
    this.ready = true;
    // The status line is unterminated: it is erased before the prompt. The
    // buffer is cleared on the first connection only, and not after an error,
    // which stays visible above the prompt.
    const clear = this.firstReady && !this.sticky;
    this.firstReady = false;
    this.xterm.write(eraseLine, clear ? () => this.xterm.clear() : undefined);
    this.sentSize = undefined;
    this.sendSize();
  }

  private sendSize(): void {
    const size = { cols: this.xterm.cols, rows: this.xterm.rows };
    if (!this.ready || (this.sentSize?.cols === size.cols && this.sentSize?.rows === size.rows)) {
      return;
    }
    this.sentSize = size;
    this.transport.send(terminalClientMessageChannel, {
      id: this.options.id,
      message: { type: "resize", data: { width: size.cols, height: size.rows } },
    });
  }

  private status(message: string, level: "info" | "error"): void {
    if (level === "error") {
      this.sticky = true;
      this.xterm.write(`${eraseLine}${red}${message}${noColor}\r\n`);
    } else {
      this.xterm.write(`${eraseLine}${gray}${message}${noColor}`);
    }
  }

  private async copy(text: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      // WebKit may refuse the page; the core writes the pasteboard instead.
      await this.transport.request(clipboardWriteChannel, text).catch(() => undefined);
    }
  }

  private async paste(): Promise<void> {
    let text: string | undefined;
    try {
      text = await navigator.clipboard.readText();
    } catch {
      text = await this.transport.request(clipboardReadChannel, null).catch(() => undefined);
    }
    if (text) {
      this.xterm.paste(text);
    }
  }

  private readonly keyHandler = (event: KeyboardEvent): boolean => {
    const data = macKeyData(event);
    if (data !== undefined) {
      event.preventDefault();
      this.input(data);
      return false;
    }
    if (event.type !== "keydown") {
      return true;
    }
    if (event.ctrlKey && event.code === "KeyC" && this.xterm.hasSelection()) {
      return false;
    }
    if (event.ctrlKey && event.code === "KeyW") {
      event.preventDefault();
    }
    if (event.metaKey && !event.ctrlKey && !event.altKey) {
      switch (event.code) {
        case "KeyK":
          this.xterm.clear();
          break;
        // The Electron build takes these from its Edit menu, which spec 006
        // ports; the terminal handles them itself until then.
        case "KeyC":
          if (this.xterm.hasSelection()) {
            event.preventDefault();
            void this.copy(this.xterm.getSelection());
            return false;
          }
          break;
        case "KeyV":
          event.preventDefault();
          void this.paste();
          return false;
      }
    }
    return true;
  };
}
