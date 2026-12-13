# Hexagonal plan: one port for every surface

Status: draft for review. Nothing here is built yet.
Written 2026-11-24 from the code on main at `fd6fe1e`.

## The problem in 3 sentences

okyra drives two surfaces today, Chrome pages and native Mac apps, and each one
is wired into the daemon by hand. There is no shared interface, so each surface
has its own plan runner, its own settle rule, its own result shape and its own
branch in the daemon. A third surface, such as a terminal, would copy all of
that a third time.

## What the code looks like today

Facts read from the code on `fd6fe1e`:

| Concern | Browser | Desktop |
|---|---|---|
| Action vocabulary | `okyra_engine::Action` (goto, click, drag, paste, type, select, upload, hover, ...) | `okyra_desktop::AppAction` (snapshot, click, type, press, menu, open, wait) |
| Entry point | `Session::run(&self, label, &Action) -> Result<Value>` | `Desktop::run(&self, app, AppAction) -> Result<String, Error>` |
| Many steps in one call | `Session::run_plan`, in `crates/okyra-engine/src/plan.rs` (515 lines) | `Desktop::run_steps` and `run_plan`, in `crates/okyra-desktop/src/lib.rs` |
| Settle rule | `crates/okyra-engine/src/settle.rs` (310 lines) | `crates/okyra-desktop/src/settle.rs` (130 lines) |
| Policy | none | `crates/okyra-desktop/src/policy.rs` (allowlist, off switch) |
| Result shape | JSON `Value` | plain `String` |

The daemon matches on `Request` and calls each concrete type itself:

```rust
// crates/okyra/src/daemon.rs, fn handle
Request::Act { page, group, action } => state.session.in_group(group, state.session.run(&page, &action)).await ...
Request::App { app, steps, apps } => state.desktop.run_steps(&app, steps, apps).await ...
```

`grep -rn "pub trait " crates` finds no trait that both surfaces share.

What is already good and stays:

* The inbound side is clean. The CLI (`main.rs`) and MCP (`mcp.rs`) both build
  one `Request` and send it over one socket. That is already an inbound port.
* `okyra-desktop` builds a stub off macOS, so Linux CI stays green.
* Fakes exist for the browser (`fake-browser`, `fake-extension` features).
* Crates point one way: `okyra` uses `okyra-engine` and `okyra-desktop`, and
  `okyra-engine` uses `okyra-cdp`. Nothing points back.

## The target shape

```mermaid
flowchart LR
  subgraph In[Inbound adapters]
    CLI[CLI main.rs]
    MCP[MCP mcp.rs]
  end
  CLI --> Sock[Socket protocol.rs Request]
  MCP --> Sock
  Sock --> D[Daemon handle]
  subgraph Core[okyra-core: domain and use cases]
    UC[RunSteps use case]
    Pol[Policy guard]
    Port{{Surface port}}
  end
  D --> UC
  UC --> Pol
  UC --> Port
  subgraph Out[Outbound adapters]
    B[Browser surface: okyra-engine over okyra-cdp]
    A[Desktop surface: okyra-desktop over AX]
    T[Terminal surface: okyra-term over a pty, later]
  end
  Port --> B
  Port --> A
  Port --> T
```

In Rust the hexagon maps to crates, not folders:

* **Domain and application**: a new crate `okyra-core`. Plain Rust plus
  `serde_json` and `thiserror`. No tokio, no CDP, no AX.
* **Outbound adapters**: `okyra-engine` (browser) and `okyra-desktop`
  (Mac apps). Each depends on `okyra-core` and implements its port.
* **Inbound adapters**: the `okyra` crate (CLI, MCP, daemon socket).
* **Wiring**: the daemon builds the adapters once and hands them to the
  use case. That is the only place that names a concrete surface.

## The port

One small trait. The vocabulary stays per surface through an associated type,
because a browser `upload` or a desktop `menu` has no twin on the other side.
Forcing one shared verb list would lose those.

```rust
// crates/okyra-core/src/lib.rs
pub trait Surface: Send + Sync {
    /// What a step acts on: a page label and group, an app name.
    type Target: Send + Sync;
    /// The surface's own command list: `Action`, `AppAction`.
    type Step: Send;

    fn kind(&self) -> SurfaceKind;

    /// Runs one step on the target, waits for it to settle, and answers.
    fn run(&self, target: &Self::Target, step: Self::Step)
        -> impl Future<Output = Result<Value, SurfaceError>> + Send;

    /// A fresh view of the target, for recovery after a failed step.
    fn snapshot(&self, target: &Self::Target, max_lines: usize)
        -> impl Future<Output = Result<String, SurfaceError>> + Send;
}
```

* `Target` and `Step` are associated types, set by each adapter. They cannot
  be enums in `okyra-core`, because `Action` lives in `okyra-engine` and
  `AppAction` in `okyra-desktop`, and both of those depend on `okyra-core`.
  An enum in the core would make the arrows point outward.
* The use case is generic over `S: Surface`, so there is no `dyn` and no
  boxed future. The daemon holds one field per surface; a new surface adds
  one field and one match arm.
* The answer is JSON `Value` for every surface. A desktop `String` becomes
  `Value::String`, so the wire answer stays the same.
* The future must be `Send`, because the daemon runs each call on tokio's
  thread pool. A test in `okyra-core` pins that.

(First draft of this section used one `Step` enum and `Box<dyn Surface>`.
It was changed in commit 1, for the dependency reason above.)

## The use case

`RunSteps` in `okyra-core` owns what both plan runners do today:

1. Ask the policy guard whether this target is allowed.
2. Run each step through the port, in order.
3. Stop at the first failure and attach a fresh `snapshot` to the error.
4. Return every step's answer in one reply.

Browser only features of `plan.rs` (repeat, each, until) stay in the browser
adapter for now. They move to the use case only when a second surface needs
them. That keeps the change free of guesses.

## Commits, in order

Each commit builds and passes `scripts/check.sh` on its own. Refactors come
before any behaviour change. No commit changes the wire protocol.

1. **Add `okyra-core` with the domain types and the `Surface` port.** No users
   yet. Unit tests with a fake surface.
2. **Browser adapter.** `okyra-engine` implements `Surface` by calling
   `Session::run`. Tests on the existing fake browser.
3. **Desktop adapter.** `okyra-desktop` implements `Surface` by calling
   `Desktop::run`. Tests on the stub, so they run on Linux too.
4. **`RunSteps` use case in `okyra-core`.** Fake surface tests for: steps run in
   order, the first failure stops the run, the error carries a snapshot, a
   refused target never reaches the surface.
5. **Daemon routes `Request::App` through `RunSteps`.** Same answers as before.
   A test pins the old answer text against the new path first.
6. **Daemon routes `Request::Act` through the port.** Same answers as before.
7. **Move the desktop policy behind a `Policy` port in `okyra-core`.** The
   allowlist and off switch stay where they read their settings; only the
   check moves.
8. **Remove the desktop `run_plan`** once commit 5 has replaced it.

The terminal surface is a separate plan after commit 8. It is the proof that
the port works: it should touch only a new crate and one line of wiring.

## Where this helps the two bench gaps

* **Full text read** (t18). A `read` step joins the port contract, so every
  surface must answer a field's full text, not the 40 character cut from
  `clean(value, 40)` in `crates/okyra-desktop/src/line.rs`.
* **Keys to the save sheet** (t19). Stays inside the desktop adapter. The port
  makes the rule testable: "press goes to the target's focused window".

## Known limits

* `Request` stays as it is. A generic `Request::Run { surface, steps }` is a
  later, separate change, because agents and skills already use today's shape.
* `okyra-cdp` stays a detail of the browser adapter. It gets no port of its own.
* The browser plan features (repeat, each, until) are not shared yet.
* This plan does not fix either bench gap. It makes the fixes land in one
  shape.

## Open questions for review

1. Is `okyra-core` the right name, or should the port live in `okyra` itself?
2. Should commit 6 (browser through the port) wait until the terminal surface
   needs it, to keep the first round small?
