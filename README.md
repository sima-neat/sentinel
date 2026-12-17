# SiMa.ai Sentinel

**Documentation:** [English](docs/README.md) | [한국어](docs/i18n/ko/README.md) | [日本語](docs/i18n/ja/README.md) | [繁體中文](docs/i18n/zh-Hant/README.md) | [Українська](docs/i18n/uk/README.md)

Sentinel is a Rust-based Modalix DevKit metrics collector. It monitors board
sensors and system utilization in the background, then exposes a low-overhead
CLI for live inspection.

The package installs:

- `simaai-sentinel`: a CLI that reads the daemon cache and renders live tables,
  terminal line graphs, and sensor reference information.
- `simaai-sentinel daemon`: a systemd-managed sampling daemon that reads board
  thermal sensors, CPU load, Linux memory, MLA allocator memory, disk usage,
  disk IO, network IO, and Modalix PMBus power. It keeps a timestamped cache
  under `/run/simaai-sentinel`.

## Install with sima-cli

```bash
sima-cli neat install sentinel
```

The installer must run on a Modalix DevKit because the daemon reads hardware
sensors through Linux `hwmon` and `/dev/i2c-*`. The kernel owns the on-die
temperature controller; Sentinel never accesses it through `/dev/mem`. The
installer installs the `simaai-sentinel` Debian package, which puts a prebuilt
aarch64 binary in `/usr/bin` and enables `simaai-sentinel.service`; no Rust
toolchain is needed on the DevKit. It replaces a copy that an earlier version
of the installer put in `/usr/local/bin`.

The installer uses `sudo` to install the service files. Without a terminal,
for example in a script that runs over `ssh`, sudo cannot ask for the
password, so pass it in `SUDO_PASSWORD`:

```bash
SUDO_PASSWORD='<password>' sima-cli neat install sentinel
```

## Install the Debian package

Every build publishes `simaai-sentinel_<version>_arm64.deb` with its Vulcan
artifacts, and each release attaches it to its GitHub release. Install it
directly, for example in an image build:

```bash
sudo dpkg -i simaai-sentinel_<version>_arm64.deb
```

Release builds use the release version, such as `0.3.0`; other builds add the
commit count and commit to the version in `Cargo.toml`, such as
`0.2.0+git412.ge1bd03df75d1`, so later builds have higher versions. Removing the package
stops and disables the service and keeps saved runs in
`/var/lib/simaai-sentinel`.

## Usage

```bash
simaai-sentinel                 # open the terminal operations view
simaai-sentinel --version       # print release or branch build identity
simaai-sentinel table           # continuously redraw a color-coded table
simaai-sentinel table --once    # print one table snapshot
simaai-sentinel export          # print the daemon cache as JSON
simaai-sentinel sensors         # explain each collected metric
simaai-sentinel status          # daemon/cache status
simaai-sentinel peripherals     # connected peripherals
simaai-sentinel checkpoint --name baseline
simaai-sentinel checkpoint --stop
simaai-sentinel runs list
```

Agents and local automation can use the daemon's Unix-socket JSON API for live
telemetry and checkpoint control. See [Local agent API](docs/api.md).

## Documentation

Detailed explanations of every operations-view panel and exported report field
are available in the [Sentinel documentation](docs/README.md):

- [Overview](docs/panels/overview.md)
- [Thermal](docs/panels/thermal.md)
- [Power](docs/panels/power.md)
- [System](docs/panels/system.md)
- [Storage/Net](docs/panels/storage-network.md)
- [Sampling, history, and status semantics](docs/measurement-model.md)
- [JSON export and command reports](docs/reports.md)
- [Checkpoint capture and run comparison](docs/run-comparison.md)

## JSON export

Use `simaai-sentinel export` when another script or application needs the
latest sensor data. The command reads the daemon cache and prints JSON to
stdout:

```bash
simaai-sentinel export > sentinel-cache.json
```

The exported document includes metric definitions, the latest sample, recent
sample history, process summaries, power status, and daemon errors. See
[Reports and JSON export](docs/reports.md) for the schema and field semantics.

## API compatibility

The `/v1` API and metric keys follow the compatibility policy in
[`contract/README.md`](https://github.com/sima-neat/sentinel/blob/main/contract/README.md). Tests fail when a change would
remove, rename or retype anything a released version returned.

## Service

```bash
sudo systemctl status simaai-sentinel
sudo systemctl restart simaai-sentinel
sudo journalctl -u simaai-sentinel -f
```

The daemon cache is intentionally kept in `/run`, so it is refreshed on reboot
and does not create persistent log growth by default.

## License

Sentinel is licensed under the [Apache License 2.0](LICENSE).

`src/power/fixtures/SoM_Power_Share.py` is a reference script from the SiMa.ai
hardware team, stored unmodified so tests can check Sentinel against it. It is
not covered by the Apache License 2.0.
