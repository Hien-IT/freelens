# Contract: The Version-Matched kubectl

Research R5 to R7. What `Kubectl` decides and reports. `<v>` is the chosen
version, `<b>` the bundled one (`config.bundledKubectlVersion` of
`freelens/package.json`, `1.37.2` at this commit).

## The version

| Cluster version (from its store entry's `metadata.version`)   | `<v>`                                          |
| ------------------------------------------------------------- | ---------------------------------------------- |
| parses as semver, `major.minor` in `versions.json` or `<b>`'s | the mapped version; `<b>` for `<b>`'s minor    |
| parses as semver, minor not mapped                            | `major.minor.patch`, without a pre-release tag |
| absent or not semver                                          | as if it were `<b>`                            |

The pin is `checksums.json["<v>"]["darwin/arm64"].sha256`. Both files are
`packages/kubectl-versions/build/`, embedded at build time.

## The path

| Settings and state               | kubectl to run                                                                        |
| -------------------------------- | ------------------------------------------------------------------------------------- |
| `downloadKubectlBinaries` false  | `kubectlBinariesPath`, else the bundled one; nothing prepared                         |
| the bundled kubectl does not run | the bare name `kubectl`, with a problem; or a refusal, for a caller that asks for one |
| the preparation succeeds         | `<download dir>/<v>/kubectl`                                                          |
| the preparation fails            | the bundled one                                                                       |

When `<v>` is `<b>`, nothing is downloaded: the bundled kubectl is hard
linked into `<download dir>/<v>/kubectl`, or copied where a link cannot be
made (research R6). The bundled kubectl is checked on every call by running it; the
version-matched one by running it and comparing `clientVersion.gitVersion`
with `<v>` or `v<v>`, a downloaded file that fails being deleted. The
download directory is `<downloadBinariesPath>/kubectl` when the setting is
set, else `<data>/binaries/kubectl`.

## The download

- From `<mirror>/v<v>/bin/darwin/arm64/kubectl`: `https://dl.k8s.io/release`
  for `default`; `downloadCustomMirror` without trailing slashes for
  `custom`, or the default when it is empty.
- Through the `httpsProxy` setting and with `allowUntrustedCAs`, as
  `download-json` of spec 007; redirects followed; aborted when nothing
  arrives for 30 s, before the head included.
- Never without a pin. Written to `<path>.download-<16 hex>` (created new,
  `0600`); its SHA-256 compared with the pin; on a match `chmod 0755` and a
  rename onto `<path>`; on a mismatch, an error or an empty body, the
  temporary file removed and `<path>` left as it was.

## The lock

`<real path of the version directory>.lock`, a directory made with `mkdir`,
its mtime touched every 5 s, stale after 10 s, as proper-lockfile 4.1.2
makes it. Taken once; when held, the phase below is reported and it is taken
with 300 retries, waiting 200 ms × 1.5ⁿ up to 2 s.

## The reports

Phases, each reported before it starts and replayed to a caller that joins:

- `Waiting for another Freelens process to prepare kubectl v<v> ...`
- `Downloading kubectl v<v> ...`
- `Verifying kubectl v<v> ...`

Progress: `{transferred, total?}` per chunk of the download.

Problems, each reported once per preparation to every caller, the
preparation going on with what they say:

- `No verified checksum is pinned for kubectl v<v> on darwin/arm64, so it was not downloaded - using the bundled v<b>`
- `Failed to get a lock for kubectl v<v> (<reason>) - using the bundled v<b>`
- `Failed to download kubectl v<v> (<reason>) - using the bundled v<b>`
- `The downloaded kubectl v<v> did not run properly - using the bundled v<b>`
- `The local kubectl v<v> did not run properly - using the bundled v<b>`
- `Failed to prepare kubectl v<v> (<reason>) - using the bundled v<b>`
- `The bundled kubectl v<b> is not usable, so kubectl v<v> was not prepared - using whichever kubectl is on PATH`

`<reason>` of a download: `Failed to download kubectl binary: <status text or
error>`, `Empty content of kubectl binary`, or `Checksum mismatch for kubectl
<v> downloaded from <url>: expected sha256 <pin>, got <digest>`; a stall is
`Operation stalled: no progress for <30 s as formatDuration writes it>`. The
log lines are the Electron build's, under `[KUBECTL]`.
