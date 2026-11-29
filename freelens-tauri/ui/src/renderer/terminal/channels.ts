/**
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

// The channels of the terminal (specs/005-terminal-pty/contracts/channels.md),
// declared by id as the core answers them, and the transport the dock uses.

import {
  enlistMessageChannelListenerInjectionToken,
  getMessageChannel,
  getRequestChannel,
  requestFromChannelInjectionToken,
  sendMessageToChannelInjectionToken,
} from "@freelensapp/messaging";

import type { MessageChannel, RequestChannel } from "@freelensapp/messaging";

import type { DiContainer } from "@ogre-tools/injectable";

export type TerminalClientMessage =
  | { type: "stdin"; data: string }
  | { type: "resize"; data: { width: number; height: number } }
  | { type: "ping" };

export type TerminalServerMessage =
  | { id: string; type: "stdout"; text: string }
  | { id: string; type: "status"; data: { message: string; level: "info" | "error" } }
  | { id: string; type: "connected" };

export interface TerminalOpenRequest {
  id: string;
  type?: "node" | "standalone";
  node?: string;
  shellToken: string;
}

export const clusterShellTokenChannel = getRequestChannel<[string, string], string>("cluster:shell-api");
export const standaloneShellTokenChannel = getRequestChannel<string, string>("app:standalone-shell-api");
export const terminalOpenChannel = getRequestChannel<TerminalOpenRequest, null>("terminal:open");
export const terminalClientMessageChannel = getMessageChannel<{ id: string; message: TerminalClientMessage }>(
  "terminal:client-message",
);
export const terminalCloseChannel = getMessageChannel<{ id: string }>("terminal:close");
export const terminalServerMessageChannel = getMessageChannel<TerminalServerMessage>("terminal:server-message");
export const clipboardWriteChannel = getRequestChannel<string, null>("terminal:clipboard-write");
export const clipboardReadChannel = getRequestChannel<null, string>("terminal:clipboard-read");

/** What the dock needs of the page's messaging. */
export interface Transport {
  request<Req, Res>(channel: RequestChannel<Req, Res>, payload: Req): Promise<Res>;
  send<Message>(channel: MessageChannel<Message>, message: Message): void;
  listen<Message>(id: string, channel: MessageChannel<Message>, handler: (message: Message) => void): void;
}

export function transportOf(di: DiContainer): Transport {
  return {
    request: (channel, payload) => di.inject(requestFromChannelInjectionToken)(channel, payload),
    send: (channel, message) => di.inject(sendMessageToChannelInjectionToken)(channel, message),
    listen: (id, channel, handler) => {
      di.inject(enlistMessageChannelListenerInjectionToken)({ id, channel, handler });
    },
  };
}
