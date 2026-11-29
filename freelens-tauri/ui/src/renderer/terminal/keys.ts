/**
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

// The macOS keys of the renderer's terminal
// (renderer/components/dock/terminal/terminal-key-mapping.ts): Option and
// Command with the arrows and the deletes send what a macOS text field does.

const Modifier = {
  Alt: 1 << 0,
  Ctrl: 1 << 1,
  Meta: 1 << 2,
  Shift: 1 << 3,
} as const;

const modifiersOf = (event: KeyboardEvent): number =>
  (event.altKey ? Modifier.Alt : 0) |
  (event.ctrlKey ? Modifier.Ctrl : 0) |
  (event.metaKey ? Modifier.Meta : 0) |
  (event.shiftKey ? Modifier.Shift : 0);

const mappingKey = (modifiers: number, code: string): string => `${modifiers}:${code}`;

// Option+Backspace is left to the shell, as in the renderer.
const mappings = new Map<string, string>([
  [mappingKey(Modifier.Alt, "ArrowLeft"), "\x1bb"],
  [mappingKey(Modifier.Alt, "ArrowRight"), "\x1bf"],
  [mappingKey(Modifier.Alt, "Delete"), "\x1bd"],
  [mappingKey(Modifier.Meta, "ArrowLeft"), "\x01"],
  [mappingKey(Modifier.Meta, "ArrowRight"), "\x05"],
  [mappingKey(Modifier.Meta, "Backspace"), "\x15"],
  [mappingKey(Modifier.Meta, "Delete"), "\x0b"],
]);

/** The data a key sends instead of its default, on keydown only. */
export function macKeyData(event: KeyboardEvent): string | undefined {
  if (event.type !== "keydown") {
    return undefined;
  }
  return mappings.get(mappingKey(modifiersOf(event), event.code));
}
