/**
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

// The user's terminal settings, read from the user store through the channels
// of main-foundation and followed while the page is open, and the renderer's
// terminal fonts (specs/005-terminal-pty, research R13).

import { getMessageChannel, getRequestChannel } from "@freelensapp/messaging";
import anonymicePro from "../../../../../packages/core/src/features/terminal/renderer/fonts/AnonymiceProNerdFont-Regular.ttf";
import blexMono from "../../../../../packages/core/src/features/terminal/renderer/fonts/BlexMonoNerdFont-Regular.ttf";
import firaCode from "../../../../../packages/core/src/features/terminal/renderer/fonts/FiraCodeNerdFont-Regular.ttf";
import jetBrainsMono from "../../../../../packages/core/src/features/terminal/renderer/fonts/JetBrainsMonoNerdFont-Regular.ttf";
import redHatMono from "../../../../../packages/core/src/features/terminal/renderer/fonts/RedHatMono-Regular.ttf";
import robotoMono from "../../../../../packages/core/src/features/terminal/renderer/fonts/RobotoMonoNerdFont-Regular.ttf";
import sauceCodePro from "../../../../../packages/core/src/features/terminal/renderer/fonts/SauceCodeProNerdFont-Regular.ttf";
import spaceMono from "../../../../../packages/core/src/features/terminal/renderer/fonts/SpaceMonoNerdFont-Regular.ttf";
import ubuntuMono from "../../../../../packages/core/src/features/terminal/renderer/fonts/UbuntuMonoNerdFont-Regular.ttf";

import type { Transport } from "./channels";

interface InitialValue {
  configName: string;
  path: string;
  model: unknown;
}

const initialValuesChannel = getRequestChannel<void, InitialValue[]>("persistent-storage-initial-values");

/** The renderer's terminal fonts, by name, with the alias a setting may give. */
const fonts: Array<{ name: string; alias?: string; url: string }> = [
  { name: "AnonymicePro", alias: "Anonymous Pro", url: anonymicePro },
  { name: "BlexMono", alias: "IBM Plex Mono", url: blexMono },
  { name: "FiraCode", url: firaCode },
  { name: "JetBrainsMono", alias: "JetBrains Mono", url: jetBrainsMono },
  { name: "Red Hat Mono", url: redHatMono },
  { name: "RobotoMono", url: robotoMono },
  { name: "SauceCodePro", alias: "Source Code Pro", url: sauceCodePro },
  { name: "SpaceMono", alias: "Space Mono", url: spaceMono },
  { name: "UbuntuMono", alias: "Ubuntu Mono", url: ubuntuMono },
];

export interface TerminalSettings {
  fontFamily: string;
  fontSize: number;
  copyOnSelect: boolean;
}

/** The defaults of the user store (`terminalConfig`, `terminalCopyOnSelect`). */
export const defaultSettings: TerminalSettings = { fontFamily: "RobotoMono", fontSize: 12, copyOnSelect: false };

function settingsOf(model: unknown): TerminalSettings {
  const preferences = (model as { preferences?: Record<string, unknown> } | undefined)?.preferences ?? {};
  const config = (preferences.terminalConfig ?? {}) as { fontFamily?: unknown; fontSize?: unknown };
  const family = typeof config.fontFamily === "string" && config.fontFamily ? config.fontFamily : "RobotoMono";
  return {
    // A setting may name a font by its alias, as the renderer maps it.
    fontFamily: fonts.find((font) => font.alias === family)?.name ?? family,
    fontSize: typeof config.fontSize === "number" && config.fontSize > 0 ? config.fontSize : defaultSettings.fontSize,
    copyOnSelect: preferences.terminalCopyOnSelect === true,
  };
}

const loading = new Map<string, Promise<unknown>>();

/** Loads the font of `family` once, if it is one of the renderer's. */
export async function loadFont(family: string): Promise<void> {
  const font = fonts.find((candidate) => candidate.name === family);
  if (!font) {
    return;
  }
  let loaded = loading.get(font.name);
  if (!loaded) {
    const face = new FontFace(font.name, `url(${font.url})`);
    document.fonts.add(face);
    loaded = face.load().catch(() => undefined);
    loading.set(font.name, loaded);
  }
  await loaded;
}

/** The settings now, and every change of them while the page is open. */
export async function followSettings(
  transport: Transport,
  onChange: (settings: TerminalSettings) => void,
): Promise<TerminalSettings> {
  const values = await transport.request(initialValuesChannel, undefined).catch(() => [] as InitialValue[]);
  const user = values.find((value) => value.configName === "lens-user-store");
  if (user) {
    transport.listen("terminal-settings", getMessageChannel<unknown>(`store-sync-renderer:${user.path}`), (model) =>
      onChange(settingsOf(model)),
    );
  }
  return settingsOf(user?.model);
}
