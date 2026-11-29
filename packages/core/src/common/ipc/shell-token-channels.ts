/**
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

import { getRequestChannel } from "@freelensapp/messaging";

import type { ClusterId } from "../cluster-types";

// Typed channels of the legacy shell token requests (specs/002-messaging-for-tauri, research R11).
// The token travels as standard base64 text, which every transport carries; the
// requesters decode it into the bytes `TerminalApi` takes (specs/005-terminal-pty, research R6).
export const clusterShellTokenChannel = getRequestChannel<[clusterId: ClusterId, tabId: string], string>(
  "cluster:shell-api",
);
export const standaloneShellTokenChannel = getRequestChannel<string, string>("app:standalone-shell-api");
