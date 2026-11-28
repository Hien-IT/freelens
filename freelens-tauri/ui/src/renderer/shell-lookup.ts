/**
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

// The scenario of `--scenario=shell-lookup`: the main window asks the core for
// the terminal's shell as the Electron build's preferences ask main, and marks
// the answers and the times (specs/011-main-shell-env, research R7).

import { getRequestChannel } from "@freelensapp/messaging";

import type { RequestChannel } from "@freelensapp/messaging";

/** `look-up-terminal-shell` (specs/011-main-shell-env/contracts/terminal-shell-lookup.md). */
export interface TerminalShellLookup {
  shell: string;
  path?: string;
}

export const lookUpTerminalShellChannel = getRequestChannel<string, TerminalShellLookup>("look-up-terminal-shell");

/** The texts of research R7, in its order; `measure-shell-env.mjs` holds the same. */
const TEXTS = ["", "zsh", "/bin/zsh", "freelens-no-such-shell", "/etc/hosts", "/usr/bin", "/nonexistent/freelens-sh"];

/** The timed cases: the default shell, by name and by path. */
const TIMED: Array<[string, string]> = [
  ["d", ""],
  ["n", "zsh"],
  ["p", "/bin/zsh"],
];

const SAMPLES = 20;

/**
 * FNV-1a 32-bit over the UTF-8 bytes of the answer's shell, path and member
 * names, as 8 lowercase hex digits: an answer that fits a mark's 40
 * characters of `[a-z0-9-]`. `measure-shell-env.mjs` has the same function.
 */
export function answerDigest(answer: TerminalShellLookup): string {
  const text = JSON.stringify([answer.shell, answer.path ?? null, Object.keys(answer).sort()]);
  let hash = 0x811c9dc5;
  for (const byte of new TextEncoder().encode(text)) {
    hash ^= byte;
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return hash.toString(16).padStart(8, "0");
}

const now = () => Math.round(performance.timeOrigin + performance.now());

type Request = <Req, Res>(channel: RequestChannel<Req, Res>, payload: Req) => Promise<Res>;

/**
 * Runs the scenario. The marks are posted only after the last request, so
 * that no mark request runs during a timed one.
 */
export async function runShellLookupScenario(request: Request): Promise<void> {
  // Waits for the shell sync in the core (FR-005); not timed.
  await request(lookUpTerminalShellChannel, "");

  const marks: string[] = [];
  for (const [index, text] of TEXTS.entries()) {
    const digest = await request(lookUpTerminalShellChannel, text).then(answerDigest, () => "error");
    marks.push(`sl-r-${index + 1}-${digest}-${now()}`);
  }
  for (const [kind, text] of TIMED) {
    for (let sample = 0; sample < SAMPLES; sample++) {
      const number = String(sample).padStart(2, "0");
      const sent = performance.now();
      await request(lookUpTerminalShellChannel, text);
      // In microseconds: a lookup can take less than the millisecond a wall
      // clock mark carries.
      const micros = Math.round((performance.now() - sent) * 1000);
      marks.push(`sl-${kind}-${number}-u${micros}-${now()}`);
    }
  }
  for (const mark of marks) {
    await fetch(`/api/mark?name=${mark}`);
  }
  await fetch(`/api/mark?name=sl-done-${now()}`);
}
