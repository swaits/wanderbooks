# Remote access: native Tailscale, WASM GUI, no relay

Status: **approved design, not yet implemented** (Stephen, 2026-12-17).
This doc is the spec for the implementing agents. Read `AGENTS.md` first;
the non-negotiables there (money, posted-is-forever, clean room, verification
protocol) all apply. Nothing in this design may weaken them: remote access
is a transport and authorization layer *around* the existing command
surface, never a second mutation path.

## The decision in one paragraph

wanderbooks gets **native Tailscale support** so any agent, anywhere, can
connect to a user's books with almost no setup — and so the GUI can be
viewed and used remotely, live, from a browser. The previously planned
**relay service is removed from the design** (see "Relay: deleted" below).
Tailscale already operates identity, NAT traversal, encryption, and
revocation better than we ever will; building a relay would make us the
custodian of a pipe into people's books. The product claim becomes:
**your books never touch our servers.**

Reference implementation to study (behavior, not code): Rune 1.4's
Tailscale integration — `tailscale://` workspaces, LocalAPI on machines a
human sits at, embedded tsnet on headless machines, identity via `WhoIs`
plus Tailscale policy app capabilities.
<https://tailscale.com/blog/rune-remote-workspace-tsnet>

## Goals

1. A user enables remote access in the GUI in under a minute, with a
   secret they set, and an agent (local or remote) can then do their
   accounting over MCP.
2. Browser-based agents (Claude, ChatGPT) work too — see the Funnel
   caveat below; this is a deliberate, explicit opt-in, never the default.
3. The GUI is usable remotely in a browser and feels totally live — same
   GUI, not a streamed picture of it.
4. Zero wanderbooks-operated infrastructure in the data path. No relay,
   no accounts with us, no telemetry requirement.
5. Authorization is per-agent, scoped, revocable, and audited. Accounting
   writes are exactly where a human should consciously widen access.

## Non-goals

- Multi-user collaboration / concurrent editors. One books directory, one
  owner, agents acting for the owner.
- A hosted/cloud version. If that ever happens it is a different product
  decision, not an extension of this design.
- Replacing stdio MCP. Local stdio remains the zero-config path; remote
  access is additive.

## Architecture: three front doors, one command surface

```
                        ┌─────────────────────────────────────────┐
  native GUI (GPUI) ───▶│                                         │
  WASM GUI (browser) ──▶│  command surface (Ledger commands +     │──▶ ledger-store
  MCP agents ──────────▶│  MCP tool layer, receipt policy, etc.)  │    (journal = truth)
                        └─────────────────────────────────────────┘
        ▲                              ▲
        │ transport + authz            │ existing, unchanged
   tailnet / Funnel / localhost
```

- All mutations still go through `Ledger` commands via the existing MCP
  tool layer (`docs/mcp-interface.md`), including server-side receipt
  policy. Remote access adds **no** new way to mutate books.
- The WASM GUI talks to the same API surface the agents use, plus a
  WebSocket (or SSE) channel for push updates so an open GUI reflects
  agent-posted entries live, and vice versa.
- `ledger-core` stays pure: no networking, no async, no new dependencies.
  All of this lives in outer crates (`ledger-mcp`, a new `ledger-remote`
  crate if needed, and the GUI crate), depending inward as always.

## Transport: Tailscale, two modes

### Mode A — machine already on a tailnet (the common case)

- Auto-detect via the Tailscale LocalAPI (same interface the `tailscale`
  CLI uses): is Tailscale running, is this machine on a tailnet, what are
  its tailnet addresses, who owns it.
- If detected, the GUI offers one-click enable: "You're on a tailnet
  (machine `laptop`). Let agents connect?" Serving binds **only to
  tailnet addresses, only while Tailscale is connected** — never
  `0.0.0.0`, never the LAN, never a public interface. If Tailscale
  disconnects, the listener goes away.
- Caller identity comes from LocalAPI `WhoIs`: which tailnet user/device
  is connecting. This is a second factor alongside the secret (below):
  a valid token presented from an unrecognized node is rejected.

### Mode B — no tailnet / headless (embedded tsnet)

- If no Tailscale client is detected, the GUI still offers remote access
  and walks the user through setup in plain language: what Tailscale is,
  why wanderbooks uses it, a link to install/join, and what happens next.
  Simple instructions, no jargon wall. The option is present even when
  Tailscale is absent — discoverability is the point.
- For headless machines (build box, VM, home server), embed **tsnet** so
  wanderbooks joins the tailnet as its own node: no Tailscale client, no
  published ports. Join via an auth key the user pastes in the GUI/CLI,
  or an interactive sign-in link. Use a wanderbooks-specific env var for
  the auth key (never consume `TS_AUTHKEY`, which belongs to other
  processes — Rune's precaution, worth copying).
- tsnet is a Go library. Embedding it in a Rust binary means either a
  small Go sidecar process or FFI via a static archive. **This is the
  main implementation risk in this design** — spike it first and record
  the outcome here before building on it. Mode A (LocalAPI over its Unix
  socket / HTTP) is plain Rust and should ship first regardless.

### Funnel: browser agents, explicit opt-in only

Browser-based Claude/ChatGPT connectors run in the vendor's cloud and
require a **public HTTPS** MCP endpoint — they cannot reach into a
tailnet. The only Tailscale-native way to serve them is **Tailscale
Funnel**, which exposes the node publicly.

- Funnel is **off by default**, behind its own GUI toggle with a plain
  warning: "This makes your books reachable from the public internet.
  Anyone with your secret can connect. Tailnet-only is safer."
- When Funnel is on, the secret/token requirements below are mandatory
  and non-negotiable (no anonymous mode, ever), rate limiting applies,
  and the audit log is the user's friend.
- Local agents (Claude Code, Codex, Muse, anything on the user's
  machines) never need Funnel. The GUI copy should steer users there
  first.

## Secrets: Rune as the exemplar — identity first, tokens as fallback

Stephen, 2026-12-17: use Rune as the exemplar for pairing/tokens. What
Rune actually does is instructive: **it has no pairing codes and no
tokens at all.** Opening a workspace is treated like a Tailscale SSH
login. On an untagged (user-owned) machine, only that same user's other
untagged machines can connect, whatever the policy says. On a tagged
machine, only callers the policy grants the `rune.build/cap/workspace`
app capability (or an `ssh` accept rule) get in. Removing the grant
locks a machine out within ~10 seconds, even mid-session. No accounts,
no enrollment, no secrets to leak, rotate, or phish.

Adopt that model as the primary path:

- **Tailnet transport = identity only.** `WhoIs` + ownership/app
  capability decide access, exactly as Rune does. The owner's own
  untagged machines are in; everyone else needs an explicit policy grant
  of a wanderbooks app capability (e.g. `wanderbooks/cap/books`, with
  scope encoded in the capability value — see Scopes). No pairing flow,
  no token for the common case. This is simpler *and* safer than the
  token design below, which is why Rune is the exemplar.
- **Revocation = policy edit**, effective in seconds, including live
  sessions. The GUI should deep-link/explain the exact policy grant to
  add or remove, and show current callers by tailnet identity in the
  audit log.
- **Tokens exist only where identity doesn't:** Funnel (browser agents
  arrive from the public internet with no tailnet identity) and any
  non-tailnet agent connection. There, Stephen's instinct — secrets
  should be short-lived — is right for *pairing* and wrong for a
  *standing agent connection* (an agent that loses access every few
  minutes is useless). Split it:

1. **Pairing code (short-lived).** The GUI shows a code valid for
   minutes, single-use. The user gives it to the agent (paste into the
   agent's MCP config / connector setup, or the agent prompts for it).
2. **Per-agent token (long-lived, revocable).** Pairing exchanges the
   code for a token bound to that agent: name ("Claude on laptop",
   "Muse"), scope (below), created/last-used timestamps. Shown once.
   Stored hashed at rest in the books directory. Constant-time comparison.
3. **Revocation is per-agent and instant** from the GUI list of paired
   agents. Revoking one agent never disturbs the others. Rotating the
   master secret invalidates outstanding pairing codes, not necessarily
   existing tokens (user's choice in the GUI: "also revoke all agents").
4. **Defense in depth:** on Funnel, token plus rate limit plus audit;
   identity is unavailable, which is exactly why Funnel carries the
   warning. On tailnet transports there is no token to defend — identity
   and policy are the whole mechanism, per Rune.

## Scopes

Chosen by the user at pairing time, defaulting to the narrowest:

| Scope | Can do |
|---|---|
| `read` | Reports, digest, search, export. No drafts, no posts. |
| `write` | Everything in `read`, plus drafts, receipt attach, and posting through the existing preview/confirm flow. |
| `admin` | Everything in `write`, plus pairing/revoking other agents and changing remote-access settings. GUI-only by default; pairing an `admin` agent requires an explicit extra confirmation. |

On tailnet transports, scope rides in the Tailscale app capability value
(e.g. `wanderbooks/cap/books` granted with `{"scope": "read"}`), Rune-style;
the owner's own machines default to `write` (configurable in the GUI).
On Funnel/token transports, scope is chosen at pairing time as above.
Scope checks live in the MCP/tool layer, next to receipt policy — the
engine stays policy-free. A scope violation is a typed error the agent
can relay to the user ("this connection is read-only; ask the owner to
re-pair with write access"), never a silent failure.

## Audit log

Every remote session and every mutating call is appended to an audit log
in the books directory: timestamp, agent identity (token name + tailnet
`WhoIs` where available), scope, tool called, and for posts the entry id.
The GUI shows it ("who did what, when") with a filter per agent. The
audit log is append-only like the journal; it is evidence, not state —
reports never depend on it.

## Remote GUI via WASM: ship the GUI, don't stream it

The GUI is GPUI. The remote-GUI plan is the **same GUI compiled to WASM**
and served by wanderbooks itself over the tailnet (or Funnel, same
warnings), talking back over the API + push channel above. It feels live
because it *is* the native GUI running locally in the browser — no pixel
streaming, no VNC lag, no second web UI to maintain. One codebase, three
front doors: native, WASM-over-tailnet, MCP for agents.

Known work items / risks to spike early:

- **GPUI's web/WASM support maturity.** Verify current state before
  committing the schedule to it; if it isn't ready, the transport/auth
  work (Modes A/B, pairing, scopes, audit) still ships first and the
  WASM GUI follows when GPUI allows. Do not fork the GUI into a separate
  web stack as a shortcut — that is the maintenance trap this design
  exists to avoid.
- **Platform services** need web equivalents: file dialogs (receipt
  upload via browser file picker / drag-drop), printing/export
  (download), clipboard, keyboard shortcuts, font loading.
- **Bundle size and load time**: measure, budget, and lazy-load; a books
  GUI that takes 20 s to open will not be used remotely.
- **Live updates**: agent posts an entry while the WASM GUI is open →
  GUI updates without refresh (push channel). Native GUI gets the same
  treatment for consistency.
- **Auth for the GUI itself**: same pairing/token machinery, `admin`
  scope, session cookie derived from the token; tailnet identity as the
  second factor where available.

## Relay: deleted

The relay service previously under consideration (and the domain
registered for it, e.g. wander.link or similar) is **removed from the
design**:

- Every relay use case is covered: local agents → tailnet; browser
  agents → Funnel; remote GUI → tailnet/Funnel.
- A relay makes us the operator of infrastructure in the path of
  people's financial records: uptime, abuse, subpoenas, breach blast
  radius. Tailscale already carries that burden professionally.
- "Your books never touch our servers" is a claim no cloud accounting
  tool can make. It is worth more than the relay ever would have been.
- Keep the domain for docs/marketing or a friendly redirect. Do not
  build the relay behind it. Delete any relay code/plan artifacts in the
  same pass as implementing this design, so it does not zombie.

## GUI settings surface (what the user sees)

One settings panel, plain language:

- **Remote access**: off / tailnet-only / tailnet + Funnel (with the
  Funnel warning inline). Auto-detected tailnet state shown honestly:
  "Tailscale detected: machine `laptop`, tailnet `example.ts.net`" or
  "No tailnet detected — here's how to set one up" with instructions.
- **Pair an agent**: pick scope (default read), get a short-lived code +
  copy-paste connection snippet for common agents (Claude Code, ChatGPT,
  generic MCP URL).
- **Paired agents**: name, scope, created, last used, revoke button.
- **Audit log**: recent remote activity, filterable by agent.
- **Remote GUI link**: the URL to open the GUI from another device,
  shown when remote access is on.

## Implementation sequence

1. **Spike tsnet embedding** (Go sidecar vs FFI) and **GPUI WASM
   maturity**. Record outcomes in this doc. Neither blocks step 2.
2. **Mode A transport + pairing + scopes + audit** over the existing
   Streamable HTTP MCP endpoint, bound to tailnet addresses only,
   `WhoIs` second factor. This alone unlocks "any local agent anywhere
   on my tailnet" — including the owner's own agents doing real books.
3. **GUI settings panel** for the above (native first).
4. **Mode B (embedded tsnet)** per the spike outcome; setup instructions
   flow for users without Tailscale.
5. **Funnel toggle** with warnings, rate limiting, and browser-agent
   connection snippets.
6. **WASM GUI** served over the same transport, push updates, platform
   service equivalents.
7. **Delete relay** code/plans; update docs/marketing copy to the
   never-touch-our-servers claim.

Each step: tests per `AGENTS.md` (authz is accounting-adjacent law:
"a read-scope token cannot post" is an invariant test, not a UI test),
demonstrated through the public API with human-readable output, parity
catalog updated in the same commit where applicable.

## Open questions (decide during implementation, record here)

- Token format and storage details (hash algorithm, file location in the
  books dir, backup implications — tokens in a git-backed journal repo
  must be hashed, never plaintext).
- Whether pairing codes are numeric PINs or word phrases (usability vs
  entropy, given minutes-long validity + rate limiting).
- Funnel hostname UX: the `*.ts.net` name is ugly; is there an acceptable
  custom-domain story, or do we document the ugly name honestly?
- Rate-limit thresholds for Funnel and pairing attempts.
- Whether `admin` scope should exist at all for agents, or stay
  GUI-only permanently. (Leaning: GUI-only until a real need appears.)
