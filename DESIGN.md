# Tern — Design

> **Your machines become one computer, for you and your agents.**

Tern turns a handful of personal machines (PCs, laptops, a Raspberry Pi) into one
**agent mesh**. Any agent running on any node can see every machine, know what each
one is good at right now, and send work to it, without taking over the machine a
human is currently using.

The Arctic tern migrates between two worlds; Tern moves work between yours.

---

## 1. Positioning

| | GPUStack / exo / llama.cpp RPC | **Tern** |
|---|---|---|
| Machines are | servers (always on, dedicated) | **personal machines** (someone may be using them) |
| Main user | apps calling an API | **agents** reasoning over MCP |
| Workloads | serving LLMs | **any task**: agent jobs, ViT, Whisper, scripts, LLMs |
| Setup | Python stack, server + workers | **one Rust binary**, pair with a code, peer to peer |
| Scheduling | resource-based | resources + **human presence** + learned run-time estimates |

We don't compete on LLM-serving throughput. LLM inference is one workload type
(wrapping llama.cpp `rpc-server`), not the product.

### Three differentiators
1. **Human-aware scheduling**: Tern knows which machine a human is using (OS idle
   APIs) and never steals it. Work goes to idle machines;
   jobs slow down or pause when the human comes back; battery, temperature and
   full-screen apps are respected.
2. **Agent-native**: MCP is the primary interface. An agent can ask *"where can
   this run, how long will it take?"* and get a real answer before it submits.
3. **Learned placement**: every finished job feeds a per-node performance profile,
   so estimates (compute + transfer) get better with use.

---

## 2. Target topology (first demo)

```
            ┌──────────────────────────────┐
            │ Raspberry Pi — "brain"       │  always on, low power
            │ Agent OS: agent + job queue  │  coordinator, MCP gateway
            └──────────────┬───────────────┘
                           │ Tern mesh (QUIC, LAN)
          ┌────────────────┴────────────────┐
┌─────────┴──────────┐            ┌─────────┴──────────┐
│ Mini PC (Windows)  │            │ HP Omen (Ubuntu)   │
│ Ryzen CPU, AMD iGPU│            │ NVIDIA GTX (CUDA)  │
│ agent/CPU tasks    │            │ GPU tasks          │
└────────────────────┘            └────────────────────┘
```

The Pi is the **control plane**: it can't compute much, but it's always on and runs
the agent. PCs are the **muscle**. This is the bridge to the Agent OS project:
Tern is the substrate the Agent OS runs on.

**Demo script:** *"Transcribe these 10 videos and summarize them."*
The agent on the Pi asks the mesh → Whisper jobs go to the Omen GTX → summary agents
go to the mini PC → the user starts working on the mini PC → Tern pauses or moves
work and the user notices nothing.

---

## 3. Architecture

Every node runs the same daemon, `ternd`. There is no master: the node that submits
a job owns that job's state.

### Crates
```
tern/
├── crates/
│   ├── tern-proto/   # message types (serde + postcard), versioned
│   ├── tern-net/     # QUIC (quinn), mDNS discovery, pairing, cert pinning
│   ├── tern-node/    # daemon: resources, presence, journal, task runner
│   ├── tern-mcp/     # MCP server exposing the mesh to agents
│   └── tern-cli/     # `tern nodes`, `tern run --on omen -- ...`
└── DESIGN.md
```

### Transport: one QUIC connection per peer, separate channels
| Channel | Kind | Used for |
|---|---|---|
| control | reliable stream | hello, heartbeats, resources, job state |
| bulk | reliable streams | content-addressed chunks (inputs, outputs, models) |
| logs | reliable stream | live job stdout/stderr |

### Node state (heartbeat every ~2 s)
- CPU %, free RAM, load
- GPU: vendor, compute API (`cuda` / none), utilization, free VRAM (NVML on NVIDIA)
- **Presence**: seconds since last human input (`GetLastInputInfo` on Windows,
  logind/X11/Wayland idle on Linux), full-screen app, on battery, temperature
- Capabilities: `container`, `wasm`, `agent`, `llama-rpc`

---

## 4. Tasks

A task is a **self-contained bundle**: `task.toml` plus content-hashed inputs.

```toml
id          = "01JF…"            # ULID, also the idempotency key
kind        = "container"        # container | wasm | agent | command
image       = "ghcr.io/…/vit:1"  # kind-specific entry
command     = ["python", "infer.py", "--in", "/in", "--out", "/out"]

[requires]
gpu     = "cuda"
vram_gb = 4
ram_gb  = 4
cpus    = 2

[io]
inputs  = ["blake3:…", "blake3:…"]
outputs = ["/out"]

[policy]
timeout_s    = 1800
max_retries  = 2
idempotent   = true
checkpoint   = "/checkpoint"     # optional
yield_to_human = true            # pause/slow when a human is on this node
```

- **agent** kind: prompt + allowed tools + budget, run headless by an agent runtime
  (e.g. Claude Code) on the target node.
- **Dependencies**: GPU work runs in containers; small CPU work in WASM (no deps,
  sandboxed). `command` is for trusted personal use only.

### Lifecycle
`Queued → Leased → Running → Done | Failed | Lost | Cancelled`
- Journaled in SQLite on the submitter **and** the worker → survives crashes and reboots.
- **Lease**: the worker renews with heartbeats; a missed deadline → `Lost` → retried
  elsewhere if `idempotent`.
- **Checkpoints**: synced periodically; a retry resumes rather than restarting from zero.

### Placement
1. Filter nodes by `requires` and capabilities.
2. Exclude or penalize nodes with a **present human** (if `yield_to_human`).
3. Score: estimated compute time (learned profile) + transfer time (missing chunks
   only) + current load.

### Transfer
- Files are split into chunks addressed by BLAKE3 hash and cached on every node.
- Only missing chunks are sent → a model goes over once, then jobs are KB-sized.
- zstd compression; outputs stream back while the job runs.

---

## 5. MCP interface (`tern-mcp`)

| Tool | Purpose |
|---|---|
| `list_nodes` | nodes, capabilities, presence, live resources |
| `estimate` | where a task could run + estimated time per node |
| `submit_task` | submit a bundle, optional `on` / placement hints |
| `task_status` / `task_logs` | state and streaming logs |
| `cancel_task` | cancel |
| `fetch_outputs` | pull results |
| `read_file` / `send_file` | cross-node file access inside allowed roots |
| `run_command` | **approval required**, allowed roots only |

---

## 6. Security (non-negotiable: agents act across machines)

- **Pairing**: a short code exchanged once; each node pins its peers' certificates.
  No unknown node is ever trusted.
- **Per-peer capabilities**: which peer may submit which task kinds, read which roots.
- **Approval policy**: `run_command`, `agent` tasks and file writes outside the sandbox
  ask the human (on the node they're using) unless the policy allows them.
- **Sandbox**: containers / WASM, read-only inputs, a writable `/out` only.
- **Audit log**: every cross-node action is journaled.

---

## 7. Roadmap

| Phase | Goal | Done when |
|---|---|---|
| **0. Mesh core** | daemon, mDNS discovery, pairing, QUIC, heartbeats | `tern nodes` on Windows shows the Omen with live CPU/RAM/GPU |
| **1. Remote run** | run a command on another node, stream logs | `tern run --on omen -- nvidia-smi` prints on Windows |
| **2. MCP gateway** | `list_nodes`, `run_command`, `read_file` over MCP | Claude Code on Windows lists nodes and runs `nvidia-smi` on the Omen |
| **3. Tasks** | bundles, CAS transfer, journal, leases, retries | kill the Omen mid-job → job marked Lost and retried |
| **4. GPU + agents** | containers with CUDA, `agent` kind, llama.cpp RPC wrapper | ViT inference on the Omen submitted by an agent on Windows |
| **5. Human-aware** | presence signals, yield/pause, learned estimates | start typing on the Omen → its job pauses and the scheduler moves new work |
| **6. Raspberry Pi** | `ternd` on aarch64, Pi as the always-on brain | the demo script in §2 runs end to end |

Out of scope: mouse/keyboard/clipboard sharing. That's a separate personal tool.

---

## 8. Stack

Rust stable · `tokio` · `quinn` + `rustls` + `rcgen` · `mdns-sd` · `serde` + `postcard` ·
`rusqlite` · `blake3` · `zstd` · `sysinfo` · `nvml-wrapper` (feature `nvidia`) ·
`rmcp` (MCP) · `tracing` · `anyhow` / `thiserror` · `clap`

Targets: `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu` (Pi).
