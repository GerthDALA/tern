# Phase 0 — Mesh core (Ubuntu first)

**Goal:** two `ternd` daemons on the same Ubuntu laptop discover each other, connect
securely, exchange heartbeats, and show up in `tern nodes`.
Testing on one machine first, before Windows is involved.

Rules: follow `CLAUDE.md` (tutor mode, no `unsafe`, no unauthenticated endpoint).
Commit after each step. Each step has a ✅ check; don't move on until it passes.

---

## Step 0 — Workspace

```bash
mkdir tern && cd tern && git init
# put DESIGN.md, CLAUDE.md and PHASE0.md here first
```

Create the root `Cargo.toml` **before** creating the crates:

```toml
[workspace]
resolver = "2"
members = ["crates/*"]

[workspace.package]
edition = "2021"

[workspace.lints.rust]
unsafe_code = "forbid"
```

```bash
cargo new --lib crates/tern-proto
cargo new --lib crates/tern-net
cargo new --bin crates/tern-node
cargo new --bin crates/tern-cli
```

In each crate's `Cargo.toml`:

```toml
[package]
# ...
edition.workspace = true

[lints]
workspace = true
```

✅ `cargo build` passes.

---

## Step 1 — Messages (`tern-proto`)

```bash
cargo add -p tern-proto serde --features derive
cargo add -p tern-proto postcard --features use-std
```

Define:

- `Hello { proto_version: u16, node_name: String, os: String, capabilities: Vec<Capability> }`
- `Heartbeat { cpu_percent: f32, ram_free_mb: u64, ram_total_mb: u64, gpu: Option<GpuStats>, idle_secs: Option<u64> }`
- `GpuStats { name: String, util_percent: u32, vram_free_mb: u64, vram_total_mb: u64 }`
- `enum Message { Hello(Hello), Heartbeat(Heartbeat) }`
- Framing: a `u32` length prefix (big-endian) + postcard bytes. Write `encode_frame` / `decode_frame`.

✅ A unit test encodes and decodes every message type.

---

## Step 2 — Resources (`tern-node`)

```bash
cargo add -p tern-node sysinfo
cargo add -p tern-node tokio --features full
cargo add -p tern-node tracing tracing-subscriber anyhow
cargo add -p tern-node clap --features derive
cargo add -p tern-node nvml-wrapper --optional
```

In `crates/tern-node/Cargo.toml`:

```toml
[features]
nvidia = ["dep:nvml-wrapper"]
```

Notes:
- `sysinfo` CPU usage needs **two refreshes** with a short pause between them
  (see `MINIMUM_CPU_UPDATE_INTERVAL` in its docs). It's a classic trap.
- Check that `nvidia-smi` works before you touch NVML (it needs the NVIDIA driver's `libnvidia-ml.so`).
- Keep GPU code behind the `nvidia` feature so the crate still builds on machines without NVIDIA.
- Name the binary `ternd` (`[[bin]] name = "ternd"`).

✅ `cargo run -p tern-node --features nvidia -- --print-resources`
prints CPU, RAM and GTX stats every 2 s.

---

## Step 3 — Discovery (`tern-net`)

```bash
cargo add -p tern-net mdns-sd
```

- Register the service `_tern._udp.local.` with your port and the node name in the TXT record.
- Browse the same service type and log the peers you discover (ignore yourself).
- Add `--name` and `--port` flags to `ternd`.

✅ In two terminals:
```bash
cargo run -p tern-node -- --name a --port 7001
cargo run -p tern-node -- --name b --port 7002
```
Each one logs the other.

If `ufw` is enabled:
```bash
sudo ufw allow 5353/udp
sudo ufw allow 7000:7010/udp
```

---

## Step 4 — Secure QUIC (`tern-net`)

```bash
cargo add -p tern-net quinn rustls rcgen sha2
```

- **Identity:** on first start, each node generates a self-signed certificate + key
  and saves it in `~/.local/share/tern/<name>/`. Reuse it on later starts.
- `ternd --name a --fingerprint` prints the SHA-256 fingerprint of its certificate.
- **Trust (manual pairing for now):** `~/.config/tern/peers.toml`
  ```toml
  [[peer]]
  name = "b"
  fingerprint = "sha256:…"
  ```
- **Mutual TLS:** the client verifies the server's fingerprint **and** the server verifies
  the client's certificate fingerprint against `peers.toml`. That takes a custom
  `ServerCertVerifier` and `ClientCertVerifier` in rustls.
- **Never** "accept any certificate", not even temporarily (CLAUDE.md security rules).
- After connecting: open one bidirectional stream, send `Hello`, then a `Heartbeat` every 2 s.
- Keep a peer table with `last_seen`; mark a peer **offline** after 6 s without a heartbeat.
- Handle reconnection: if a peer disappears and comes back, the connection is re-established.
- If rustls panics about a missing `CryptoProvider`, install the default provider at startup.

✅ Checks:
- `a` and `b` connect and log each other's heartbeats.
- Kill `b` → `a` marks it offline within ~6 s. Restart `b` → it reconnects.
- A third node `c` that isn't in `peers.toml` is **rejected**.

---

## Step 5 — `tern nodes` (`tern-cli`)

The CLI talks to the **local** daemon through a local socket, never a network port.
File permissions act as the authentication.

```bash
cargo add -p tern-cli interprocess --features tokio
cargo add -p tern-node interprocess --features tokio
cargo add -p tern-cli clap --features derive
cargo add -p tern-cli tokio --features full
cargo add -p tern-cli anyhow
```

- `interprocess` gives a Unix socket on Linux and a named pipe on Windows: same code, both OSes.
- The daemon listens on the local socket and answers a `ListNodes` request
  (add the request/response types to `tern-proto`).
- Name the binary `tern`.

✅ `tern nodes` prints:

```
NAME  OS      STATUS   CPU   RAM FREE   GPU                    LAST SEEN
a     ubuntu  self     12%   9.1 GB     GTX (3.8/4.0 GB free)  —
b     ubuntu  online   10%   9.1 GB     GTX (3.8/4.0 GB free)  1s ago
```

---

## Phase 0 done when

- [ ] `cargo fmt --check` and `cargo clippy -- -D warnings` are clean
- [ ] Encode/decode unit tests pass
- [ ] Two local nodes discover, pair (via `peers.toml`), connect with mutual TLS
- [ ] Offline detection and reconnection work
- [ ] Unknown node is rejected
- [ ] `tern nodes` shows both nodes with live resources

**Next:** build on Windows (mini PC), add it to both `peers.toml` files,
and check that `tern nodes` on Windows shows the Omen live.
