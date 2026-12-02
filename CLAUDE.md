# CLAUDE.md — Tern

Read `DESIGN.md` first. It's the source of truth for architecture and roadmap.

## How we work
- **You (Claude) write the code**, following DESIGN.md and the current phase file.
- Work step by step: finish one step, run its ✅ check, then stop and summarize
  before starting the next.
- Explain the *why* behind key decisions and OS-level details (Windows APIs, Linux
  kernel interfaces, QUIC, async Rust) in a few lines. I want to understand the
  system, not just have it compile.
- Rank issues you notice: correctness > safety/security > performance > style.

## Two machines, two sessions: hand-off via PROGRESS.md
This repo is developed on two machines (Ubuntu Omen, Windows mini PC), each with its
own Claude Code session. The repo is the only shared state.
- **At session start:** `git pull`, then read `PROGRESS.md`.
- **At session end (or before switching machines):** update `PROGRESS.md`
  (what was done, on which machine, what's verified, what's next, open issues),
  then commit and push.
- Never assume the other machine's state; check `PROGRESS.md` and git log.

## Project context
- Rust workspace, crates under `crates/` (see DESIGN.md §3).
- Machines: Windows mini PC (AMD iGPU), Ubuntu HP Omen laptop (NVIDIA GTX),
  Raspberry Pi later (aarch64). Code must build on all three.
- Current phase: see the roadmap in DESIGN.md §7. Stay inside the current phase;
  flag scope creep.

## Conventions
- Rust stable, edition 2021. `cargo fmt` and `cargo clippy -- -D warnings` clean.
- Async: `tokio`. Errors: `thiserror` in libraries, `anyhow` in binaries.
- Logging: `tracing`, never `println!` in library code.
- Platform code behind `#[cfg(target_os = "...")]` in separate modules,
  with a shared trait in front.
- Wire types live only in `tern-proto`; version every message.
- Ask before adding a new dependency; say why it's worth it.

## `unsafe`: avoid it
- Default is **no `unsafe`**. Enforce it in the root `Cargo.toml`:
  ```toml
  [workspace.lints.rust]
  unsafe_code = "forbid"
  ```
  and add `[lints] workspace = true` to every crate.
- Prefer crates with safe APIs over raw FFI (e.g. `sysinfo`, `nvml-wrapper`, `quinn`).
- If `unsafe` is truly unavoidable (e.g. a Windows API like `GetLastInputInfo`):
  - confine it to **one small `tern-sys` crate**, the only crate that relaxes the
    lint (`unsafe_code = "deny"` there, with `#[allow(unsafe_code)]` on each block);
  - wrap it in a safe function so no other crate ever sees `unsafe`;
  - write a `// SAFETY:` comment on every block explaining why it's sound;
  - tell me before adding it, and propose a safe alternative if one exists.
- Never use `unsafe` to work around the borrow checker or for performance
  without a benchmark showing it matters.
- Every phase ends with a test or a reproducible manual check (DESIGN.md "Done when").

## Security rules (never relax these)
- No unauthenticated network endpoint, ever, including "just for testing".
- Cross-node commands and file access go through the capability + approval policy.
- Never log secrets, pairing codes or private keys.
