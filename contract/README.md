# API contract

Clients such as Insight, agents and customer tools read Sentinel through the
`/v1` API and its metric keys. This folder records what they can rely on, and
`cargo test` fails when a change would break them. The tests are in
`src/contract.rs` and need no DevKit.

## Compatibility policy

Within `/v1`:

- **Allowed:** new endpoints, new response fields, new metric keys, new
  optional request fields.
- **Breaking:** removing or renaming an endpoint, a response field or a metric
  key; changing a field's JSON type or a metric's unit or group; changing a
  status code; rejecting a request body that used to be accepted.

A breaking change needs a new API version (`/v2`) served next to `/v1`, or a
deprecation announced in the release notes of at least one release before the
release that removes it.

Display text is not part of the contract: metric labels, descriptions and
error messages may change. Clients should read the `error` field's presence and
the HTTP status, not the message.

## What is checked

| Test | Checks |
| --- | --- |
| `v1_responses_match_the_contract` | Every `/v1` route, served from the fixed files in `fixtures/`: status, `Content-Type` and body. Includes the request forms clients use (`raw=1` and `raw=true`, percent-encoded run names, a 60 KiB request) and the errors they handle (400, 404, 409, 413, 503). |
| `metric_keys_match_the_contract` | The key, unit and group of every metric, for each power profile. |
| `peripherals_catalog_matches_the_contract` | `docs/peripherals/catalog-example.json`, the published peripherals format, stays compatible with released versions. |
| `collected_keys_have_definitions` | Every value the collectors report has a definition in `/v1/metrics`. |
| `collectors_report_linux_keys_in_their_units` | The CPU, load and memory keys any Linux machine can produce are reported, memory in MB as `/proc/meminfo` gives it and CPU usage in percent. |
| `files_from_released_versions_are_still_served` | The cache and run files that released daemons wrote, including a trace left recording, still load and are served. |

The response, metric key and peripherals catalog tests compare against two
sets of files:

- **`v1/current/`** must match exactly. Any change, an added field included,
  fails until the files are regenerated, so every change to a response shows
  up in review.
- **`v1/released/<version>/`** is checked for compatibility: fields may be
  added, but nothing a released version returned may be removed, renamed, or
  change type or value. These files are never regenerated, so a failure here is
  a breaking change.

Values that differ on every run, such as the ID and start time of a trace the
test starts, are stored as a placeholder for their JSON type, such as
`"<string>"`. CPU core keys collapse to `cpu_core_{N}_usage_pct` because the
core count depends on the machine. NVMe keys appear only when `/media/nvme` is
mounted, so they are not checked.

## Changing a response

1. Make the change, then run the tests on Linux. A container works on macOS:

   ```bash
   docker run --rm -v "$PWD":/src -w /src rust:1-bookworm cargo test contract
   ```

2. If only `v1/current/` fails, the change is compatible. Regenerate the files
   and review the diff:

   ```bash
   docker run --rm -v "$PWD":/src -w /src -e UPDATE_CONTRACT=1 rust:1-bookworm cargo test contract
   ```

3. If `v1/released/` fails, the change breaks clients. Keep the old field or
   key next to the new one, or follow the policy above.

Never edit files under `v1/released/` or `fixtures/released/` to make a test
pass.

## Releasing

Before running the Release workflow for version `X.Y.Z`, record the contract on
`main` in the release preparation pull request:

```bash
cp -R contract/v1/current contract/v1/released/X.Y.Z
```

The Release workflow stops if `contract/v1/released/X.Y.Z` is missing or
differs from `contract/v1/current`.

To also keep the files the new daemon writes, run
`capture-released-files.sh` in a Linux container from the release tag and
commit its output under `v1/fixtures/released/X.Y.Z/`:

```bash
docker run --rm -v "$PWD":/src -w /src rust:1-bookworm \
  sh contract/capture-released-files.sh contract/v1/fixtures/released/X.Y.Z --no-peripherals
```

`v1/released/0.2.0/` was produced by running these tests against the
`v0.2.0` code. `v1/fixtures/released/0.1.0/` and `0.2.0/` were captured from
those daemons with `capture-released-files.sh`.
