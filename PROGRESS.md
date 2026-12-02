# PROGRESS.md — hand-off between machines

Read this at session start (after `git pull`). Update it at session end, then commit and push.

## Current state

**Phase 0 (mesh core): implemented and verified on Ubuntu (Omen) and on Windows, and cross-machine (Windows <-> Omen) from both sides. The "Phase 0 done when" is met.**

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

### Verified on Windows mini PC, 2026-12-02
- Rust 1.100.1, `stable-x86_64-pc-windows-msvc`. `cargo build --workspace`: no Windows-only compile errors.
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (4 pass): clean.
- `ternd --name win --fingerprint` works; identity is stored in `%LOCALAPPDATA%\tern\win\` (cert.der, key.der).
  Fingerprint of node `win`: `sha256:bbe68d835fc2f3453a5df5faa655a2ff192abea927f126b3572250818a6cec27`
  (a public cert hash, safe to share; it changes if that dir is deleted).
- `ternd --print-resources` shows CPU/RAM; GPU is `None` (AMD iGPU, no NVML), as expected.
- Daemon + `tern --node win nodes` over the named pipe `tern-win` works and shows `win windows self`.
- Not built with `--features tern-node/nvidia` on Windows (no NVIDIA GPU).

### Omen node identity (for Windows `peers.toml`)
- Node `omen`: `sha256:3e2a553c84eb44461d82ea5696c543f2491a5ba270ddecb3b65d8ec1834c6444`
  (public cert hash; stored in `~/.local/share/tern/omen/`; changes if that dir is deleted).
  Omen dials `win` (`omen` < `win`), so Windows must allow inbound UDP on its `--port`.

### Cross-machine VERIFIED from Windows, 2026-12-02 (Phase 0 "done when" met)
- Windows `%APPDATA%\tern\peers.toml` trusts `omen`; `ternd --name win --port 7001` started with Omen already running.
- Log: `discovered peer omen at [192.168.1.237:7001]` then `peer omen ONLINE (ubuntu, [])` within ~1.5 s.
- `tern --node win nodes` on Windows shows `omen ubuntu online ... GTX 1050 (1.9/2.0 GB free) 1s ago`.
- No firewall rules were added on Windows (profile Private, no admin): mDNS and QUIC worked as-is, the inbound
  QUIC connection from the Omen was accepted. The earlier failure below was most likely just `win` not running then.
- **win address: 192.168.1.138** (adapter "Wi-Fi 2"; QUIC udp/7001). Firewall (set by the user): Private profile,
  inbound UDP 7001 and 5353 from LocalSubnet. 172.18.144.1 is the WSL vEthernet, not the LAN.
- Re-run with `RUST_LOG=debug`: `mdns resolved omen at [192.168.1.237:7001]` (mDNS answer received from
  192.168.1.237:5353 on Wi-Fi 2) -> `discovered peer omen` at 01:15:32 -> `peer omen ONLINE (ubuntu, [])` at
  01:15:37 (the Omen's inbound QUIC connection arrived ~5 s after discovery, probably its dial backoff) -> debug
  `heartbeat from omen: ... GTX 1050 ...` every 2 s. `tern --node win nodes` shows `omen online ... GTX 1050`.
- **Kill/restart of `win` (killed from Windows, 2026-12-02):** `ternd win` killed and restarted twice. The Omen
  re-dialed and `omen` was back ONLINE on win after 6.2 s (restart with no gap) and 3.1 s (restart after 10 s down),
  then stayed online. Times vary like the Omen's 1/2/4/8 s dial backoff. **Still to confirm on the Omen:** its log
  should show `win` going offline ~6 s after the kill, then ONLINE again (`tern --node omen nodes`).
  The reverse (kill the Omen, watch win mark it offline in ~6 s) is not tested.
- Not yet checked: kill/restart of one side across machines, and an unknown third node
  across machines (both pass locally on Ubuntu). The optional `addr` field in peers.toml is not needed.

### Cross-machine VERIFIED from the Omen, 2026-12-02
- Omen log: `discovered peer win at [192.168.1.138:7001]` then `peer win ONLINE (windows, [])` ~0.5 s later.
- `tern --node omen nodes` shows `win windows online 1% 3.3 GB - 0s ago` next to the Omen's own GTX 1050 row.
- Stable run with `RUST_LOG=tern_net=debug`: 129 heartbeats from win in ~4.5 min, steady ~2 s apart, no OFFLINE.
- **Explained (Windows side):** the flaps below match the three `ternd win` restarts done from Windows at
  01:14:14, 01:14:51 and 01:15:32 (UTC), ~1 s before each OFFLINE/ONLINE pair. Not a bug. The Omen did detect
  each kill, and re-accepted win after each restart (this also covers "win killed -> Omen marks offline -> reconnect").
- (Original note) before that run, win flapped 3 times (OFFLINE "no heartbeat for 6s" then ONLINE ~1 s later at
  01:14:18, 01:14:56, 01:15:36, ~39 s apart). Not reproduced afterwards; may coincide with the Windows session
  restarting/debugging `ternd`. If it returns, capture logs on both sides at the same moment.

### Earlier attempt from the Omen (win was not running yet)
- Omen `ternd --name omen --port 7001` (nvidia) started; `win` added to `~/.config/tern/peers.toml`.
  After ~60 s the Omen log shows **no mDNS discovery of `win`** (no "discovered peer win", no
  rejected-connection line) and `tern --node omen nodes` lists `win` as offline. Omen LAN IP: 192.168.1.237 (wlo1).
- Likely causes, in order: `ternd --name win` not running on Windows at that moment; Windows Firewall
  blocking UDP 5353 / the QUIC port; `ufw` on the Omen (active, default input DROP, rules unreadable without root);
  Wi-Fi/router multicast or client isolation.
- Next: confirm win is running and has `omen` in `%APPDATA%\tern\peers.toml`; open firewalls; if mDNS still
  fails, add an optional `addr = "ip:port"` field to `peers.toml` for direct dialing (proposed, not implemented).

### Not verified
- Across machines: kill/restart of one side, and rejection of an unknown third node (both pass locally).
- The `fsperm` non-unix branch compiles, but no ACL hardening is applied to the Windows data dir
  (it sits under the user's profile, which is user-private by default). Not checked further.
- `ufw` rules on the Omen were never inspected (`sudo` needs a password). Discovery and the Omen->win dial
  worked without changes, but if win ever has to dial the Omen, `sudo ufw allow 7001/udp` may be needed.
- Raspberry Pi / aarch64 build.

## Next
Phase 0 is complete. Optional hardening of the cross-machine checks before Phase 1: run kill/restart and an
unknown-node test across the two machines. Original checklist, all done except as noted above:
2. On the Omen: `git pull`, `ternd --name omen --fingerprint`, and record it here. Dial rule: the name that
   sorts first dials (`omen` < `win`, so the Omen dials Windows; Windows must be reachable on its QUIC port).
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
