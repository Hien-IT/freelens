# Quickstart: Terminal

How to check this feature end to end. The behaviour is defined in
[contracts/channels.md](./contracts/channels.md),
[contracts/environment.md](./contracts/environment.md) and
[contracts/node-shell.md](./contracts/node-shell.md); the measurements in
research R16.

## Prerequisites

- The toolchain of `freelens-tauri/src-tauri/rust-toolchain.toml`, pnpm and the
  repository installed (`pnpm install`).
- Both builds: `pnpm build:app:dir` for the Electron build, and
  `pnpm --filter @freelensapp/freelens-tauri tauri:build` for the Tauri build.
- The kind cluster of `specs/baseline.md` (section 0.4 of
  `specs/tauri-port-runbook.md`), its kubeconfig in a file of its own, passed
  with `--kubeconfig` to every `kind` and `kubectl` command. No step reads the
  user's own `~/.kube`: each run uses data directories of its own whose user
  stores sync only that file, and `KUBECONFIG=""`.

## 1. The core's checks (SC-002, SC-009)

```sh
cd freelens-tauri/src-tauri
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Expected: all pass, among them the tests of research R17: the shells'
arguments for zsh, bash and fish, the working directory, the environment of
each kind of terminal against C15, the init scripts run by real bash and zsh,
the tokens and their refusals, the order and completeness of the data, the
bound and its pause, and the end of a shell on each event of
contracts/channels.md "Ending".

## 2. The measurements (SC-001, SC-003, SC-004, SC-006 to SC-008)

From the repository root, with the kind kubeconfig:

```sh
node specs/005-terminal-pty/measure-terminal.mjs environment "${TMPDIR%/}/kind-freelens-profile.yaml"
```

```sh
node specs/005-terminal-pty/measure-terminal.mjs speed "${TMPDIR%/}/kind-freelens-profile.yaml"
```

```sh
node specs/005-terminal-pty/measure-terminal.mjs life "${TMPDIR%/}/kind-freelens-profile.yaml"
```

Expected:

- **environment**: a cluster terminal and a standalone terminal print the
  same environment in both builds but for the variables of
  contracts/environment.md that name the application, and the same
  `kubectl get ns` and `helm list -A`;
- **speed**: 95 % of 200 typed characters come back within 50 ms in the Tauri
  build; 10 MB of output arrives whole and in order in at most twice the
  Electron build's time;
- **life**: five terminals keep their own output; a closed one has no process
  2 s later; `stty size` follows a resize within 1 s; after a reload and after
  2 minutes without reading the shell still runs and its last output shows
  within 2 s; no shell runs 5 s after a close, a disconnect or a quit, and no
  `node-shell-*` pod is left.

Record the figures in `specs/baseline.md`.

## 3. A node terminal (User Story 4)

In the Tauri build, open the kind cluster, open a terminal on its node from
the frame page, run `hostname`, close the tab, then:

```sh
kubectl --kubeconfig "${TMPDIR%/}/kind-freelens-profile.yaml" -n kube-system get pods
```

Expected: `hostname` names the node; no `node-shell-*` pod is listed.

## 4. In the running application (Principle V)

In the Tauri build, with the Electron build of `main` as the control and the
same steps:

- **Copy and paste (SC-005)**: copy 1 000 lines with Cmd+C and paste them
  into another terminal with Cmd+V; turn on copy on select, select text,
  paste it with the secondary click; in a cluster's frame and in the main
  window.
- **Several terminals (SC-003)**: two clusters and the standalone dock, five
  tabs, a long-running command in each, switching, resizing the dock and the
  window.
- **The empty value**: an empty shell setting starts the default shell; an
  empty `terminalCWD` starts in the home directory.
- **The missing field**: a user store without `terminalConfig` uses font
  size 12 and RobotoMono; a cluster without `nodeShellImage` uses
  `docker.io/library/alpine`.
- **A change while open**: change the terminal font size: open terminals
  follow; change the shell setting: open terminals keep their shell, the next
  one starts the new one; disconnect the cluster: its terminals end, the
  standalone ones do not; reload the frame: its terminals resume with their
  last output.

## 5. The Electron build (SC-010)

```sh
pnpm build
pnpm type:check
pnpm test:unit
pnpm test:integration
pnpm knip:check
```

Expected: all pass, with no existing test removed or weakened; the only
change of the Electron build is the token's type (research R6), and the
manual steps of section 4 give the same result on the branch and on `main`.
