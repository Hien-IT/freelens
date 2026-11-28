# Quickstart: Main Shell Env

How to check this feature end to end. The behaviour is defined in
[contracts/terminal-shell-lookup.md](./contracts/terminal-shell-lookup.md) and
[contracts/login-environment.md](./contracts/login-environment.md); the
measurements in research R7 and R8.

## Prerequisites

- The toolchain of `freelens-tauri/src-tauri/rust-toolchain.toml`, pnpm and the
  repository installed (`pnpm install`).
- The Electron build packaged: `pnpm build:app:dir`
  (`freelens/dist/mac-arm64/Freelens.app`).
- The Tauri build bundled, as for spec 010 (its dmg under
  `freelens-tauri/src-tauri/target/release/bundle/dmg`).
- No test or measurement reads the user's own shell setting, startup files or
  `~/.kube`: each run gets a data directory of its own, and the environment
  mode a `HOME` and `ZDOTDIR` of its own.

## 1. The core's checks (SC-003, SC-004, SC-007)

```sh
cd freelens-tauri/src-tauri
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Expected: all pass, including the tests of research R9: the seven cases of the
Electron build's `look-up-terminal-shell.test.ts`, the join, the channel from
the main window and a cluster frame, the wait on a running shell sync, and
the environment of a login shell (unmerged, the four failures, a hung shell
killed with its children, nothing logged).

## 2. The answers and the time (SC-001, SC-002)

From the repository root:

```sh
node specs/011-main-shell-env/measure-shell-env.mjs lookup 5
```

Expected:

- for each of the seven texts of research R7, the answers of the two builds
  have the same digest in every run;
- for the default shell, `zsh` and `/bin/zsh`, the core's own work per
  lookup, which

  ```sh
  cd freelens-tauri/src-tauri
  cargo test --release --lib lookup_handler_time -- --ignored --nocapture
  ```

  prints, is no longer than the Electron build's median of the 100 times
  (five runs of 20 requests) from sending to answer.

Record both builds' medians and the core's own work in `specs/baseline.md`,
beside the round trip of about 1 KB of spec 002.

## 3. The environment of a login shell (SC-006, SC-007)

```sh
node specs/011-main-shell-env/measure-shell-env.mjs environment
```

Expected, for zsh and bash, and fish when `command -v fish` finds it:

- the environment the core dumps equals the one the Electron build's
  `Shell.getEnvironment()` gives, once the entries that name the application
  itself are dropped (research R8), and contains `FREELENS_SC006` and the
  fixture directory first on `PATH`;
- for the shell that does not exist, the one that exits 1, the one that prints
  no marks and the one that hangs: both fall back to their own environment
  with the same reason, and no process of the hung fixture is left 2 s after
  the limit;
- the Tauri log and data directory contain neither the fake token nor
  `FREELENS_SC006`.

## 4. In the running application (Principle V)

The Tauri build has no preferences page until the renderer runs in it, so the
running-application check goes through the scenario page and the dump flag,
with the same steps on the Electron build of `main` as the control:

- **The empty value**: the empty text in section 2 answers the login shell.
- **The missing field**: a user store without `shell` (section 2) and one with
  `"shell": ""` give the same answers.
- **A change while running**: the first, untimed request of section 2 is sent
  while the shell sync may still run, and answers with the synced search path
  in both builds; with a fixture `.zprofile` that sleeps 5 s in the `HOME` of
  the run, the Tauri answer comes after the shell sync's log line
  `[SHELL-SYNC]: Synced shell env`, never before. The texts sent one after
  another are each answered for their own text, with nothing kept between
  them.

## 5. The Electron build (SC-008)

```sh
pnpm build
pnpm type:check
pnpm test:unit
pnpm test:integration
pnpm knip:check
```

Expected: all pass, with no file of the Electron build changed: `git diff
--stat <the commit before the implementation> -- freelens packages` shows
nothing.
