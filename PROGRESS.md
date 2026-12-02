# PROGRESS.md — hand-off between machines

Read this at session start (after `git pull`). Update it at session end, then commit and push.

## Current state

**Phase 0 (mesh core): implemented and verified on Ubuntu (Omen). Windows not yet done.**

| Step | What | Status |
|---|---|---|
| 0 | Workspace, `unsafe_code = "forbid"`, 4 crates | done |
| 1 | `tern-proto`: Hello/Heartbeat/Message, u32-BE length framing, local CLI types | done, 4 unit tests pass |
| 2 | `ternd` resource sampling (sysinfo + NVML behind `nvidia` feature) | done, GTX 1050 reported |
| 3 | mDNS discovery (`_tern._udp.local.`), `--name` / `--port` | done |
| 4 | QUIC + mutual TLS with pinned fingerprints, heartbeats, offline detection, reconnect | done |
| 5 | `tern nodes` over a local socket | done |

### Verified on Ubuntu (Omen), 2026-12-02
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` (with and without
  `--features tern-node/nvidia`): clean.
- `cargo test --workspace`: 4 tests pass (all in `tern-proto`).
- `scripts/phase0-check.sh` passes: a and b connect; kill b -> offline after ~6-7 s;
  restart b -> reconnects; node not in `peers.toml` is rejected at the TLS handshake.
- `tern --node a nodes` shows `a self` and `b online` with live CPU / RAM / GTX stats.

### Not verified
- **Nothing has been built or run on Windows.** Windows-only code (`%APPDATA%` paths, named pipe
  for the local socket, `fsperm` non-unix branch) is written but never compiled.
- `ufw` rules (mDNS 5353/udp, QUIC ports) were not checked: `sudo` needs a password here
  and the single-machine tests did not need them. Cross-machine tests will.
- Raspberry Pi / aarch64 build.

## Next (Phase 0 finish)
On the Windows mini PC:
1. `git pull`, install Rust (MSVC toolchain), `cargo build`; fix any Windows-only compile errors.
2. `ternd --name <win-name> --port 7001 --fingerprint`; get the Omen's fingerprint the same way.
3. Add each machine to the other's `~/.config/tern/peers.toml` (`%APPDATA%\tern\peers.toml` on Windows).
4. Allow UDP 5353 and the QUIC port in both firewalls (Windows Defender Firewall, `ufw`).
5. Done when `tern nodes` on Windows shows the Omen with live CPU/RAM/GPU (DESIGN.md §7).
   The Omen needs `--features tern-node/nvidia` for GPU stats; the Windows box has no NVML (AMD iGPU), so its GPU column shows `-`.

## How to run
```bash
cargo build --features tern-node/nvidia
./target/debug/ternd --name a --port 7001            # a daemon
./target/debug/ternd --name a --fingerprint          # print its cert fingerprint
./target/debug/tern --node a nodes                   # query the local daemon
./scripts/phase0-check.sh                            # full Phase 0 check (Unix)
```
State: identity in `~/.local/share/tern/<name>/` (key mode 0600, dir 0700); trust list in
`~/.config/tern/peers.toml` (`[[peer]] name = "..." fingerprint = "sha256:..."`); `--peers <file>` overrides.

## Design decisions worth knowing
- **Pinned mutual TLS:** custom rustls `ServerCertVerifier`/`ClientCertVerifier` accept a peer only if its
  SHA-256 cert fingerprint is in `peers.toml`; handshake signatures are still verified. Explicit `ring`
  provider, TLS 1.3 only, so no global `CryptoProvider` panic.
- **Peer identity = fingerprint -> name in `peers.toml`.** The `Hello.node_name` must match it or the session is dropped.
- **Dial rule:** only the node whose name sorts first dials, to avoid duplicate connections. Test nodes
  that must dial need a name sorting before the others (e.g. `0c`).
- **Offline:** no heartbeat for 6 s (also QUIC idle timeout 6 s, keep-alive 2 s). Dial retries use a
  1/2/4/8 s backoff when a peer fails before completing Hello.
- **Local socket:** unix = socket file in the 0700 data dir (not an abstract socket: those have no permissions);
  Windows = named pipe `tern-<name>`. Helpers live in `tern-net::local`.
- Frame cap 1 MiB. New `Message` variants must be appended at the end (postcard encodes the variant index).

## Open issues / debt
- Dependencies added without asking first (CLAUDE.md asks to ask): `toml` (read `peers.toml`),
  `thiserror` (proto, net), `tracing-subscriber` `env-filter`. `interprocess` lives in `tern-net` and in
  `tern-node` (the latter only for a trait import); the plan listed it for the CLI too. Revisit if unwanted.
- `peers.toml` is read once at startup: adding a peer needs a daemon restart.
- mDNS addresses are merged and only cleared on a "removed" event, so a peer whose IP changes keeps a stale address.
- Heartbeat `idle_secs` is always `None` (presence is Phase 5). `Hello.capabilities` is empty.
- The two daemons on one host also see each other at `127.0.0.1`; fine for testing, noisy in logs.
- No pairing-code flow yet (manual fingerprint exchange only), per PHASE0.md.
