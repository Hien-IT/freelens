/**
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

import { requestFromChannelInjectionToken } from "@freelensapp/messaging";
import { describe, expect, it, vi } from "vitest";
import { clusterShellTokenChannel, standaloneShellTokenChannel } from "../../../common/ipc/shell-token-channels";
import hostedClusterIdInjectable from "../../cluster-frame-context/hosted-cluster-id.injectable";
import { getDiForUnitTesting } from "../../getDiForUnitTesting";
import requestClusterShellTokenInjectable from "../request-cluster-shell-token.injectable";
import requestStandaloneShellTokenInjectable from "../request-standalone-shell-token.injectable";

// Every byte value, so that a decoding that loses one shows.
const bytes = Uint8Array.from({ length: 256 }, (_, index) => index);
const answer = Buffer.from(bytes).toString("base64");

describe("the requests of a shell token", () => {
  it("decode the base64 answer of the cluster's channel into the bytes of the token", async () => {
    const di = getDiForUnitTesting();
    const requestFromChannel = vi.fn(async () => answer);

    di.override(requestFromChannelInjectionToken, () => requestFromChannel as never);
    di.override(hostedClusterIdInjectable, () => "some-cluster-id");

    const token = await di.inject(requestClusterShellTokenInjectable)("some-tab-id");

    expect(requestFromChannel).toHaveBeenCalledWith(clusterShellTokenChannel, ["some-cluster-id", "some-tab-id"]);
    expect(token).toBeInstanceOf(Uint8Array);
    expect(token).toEqual(bytes);
  });

  it("decode the base64 answer of the standalone channel into the bytes of the token", async () => {
    const di = getDiForUnitTesting();
    const requestFromChannel = vi.fn(async () => answer);

    di.override(requestFromChannelInjectionToken, () => requestFromChannel as never);

    const token = await di.inject(requestStandaloneShellTokenInjectable)("some-tab-id");

    expect(requestFromChannel).toHaveBeenCalledWith(standaloneShellTokenChannel, "some-tab-id");
    expect(token).toBeInstanceOf(Uint8Array);
    expect(token).toEqual(bytes);
  });
});
