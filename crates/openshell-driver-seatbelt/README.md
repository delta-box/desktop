# openshell-driver-seatbelt

macOS host-native Seatbelt (`sandbox-exec`) compute driver and isolation backend for OpenShell.

## Architecture

- **Launched-driver mode (`serve` / `preflight`)**: Implements `openshell-driver-sdk` (`DriverLaunch` `GetLaunchInfo`/`Configure`, stdin `[openshell.drivers.seatbelt]` TOML table, `Deferred` gRPC wrapper) so `openshell-gateway` can manage it as a subprocess alongside `openshell-driver-docker`, `openshell-driver-podman`, and `openshell-driver-vm`.
- **Seatbelt (`sandbox-exec`)**: Translates OpenShell `SandboxPolicy` into deny-by-default filesystem and network profiles.
- **Darwin `libproc` Binary Identity**: Resolves the owning child PID, `ancestors` chain, millisecond-quantized start timestamp, and cached SHA-256 digest for each loopback proxy connection.
- **Isolation Backend**: Serves `IsolationBackend` and `SandboxProtocol` over TLS 1.3 (`h2` ALPN) UDS with EdDSA Sandbox JWT verification, `openshell.sandbox.process-events`, in-process `russh-sftp` confined to `workdir`, `RLIMIT_AS` memory limits, and fail-closed `SIGSTOP`/`SIGCONT` freeze on supervisor disconnect.

## Configuration

```toml
[openshell]
version = 2

[openshell.gateway]
compute_driver = "seatbelt"

[openshell.drivers.seatbelt]
# Optional overrides:
# state_dir = "/Users/<user>/.local/state/openshell-seatbelt"
# supervisor_bin = "/opt/homebrew/bin/openshell-supervisor"
```
