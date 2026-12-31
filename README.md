<p align="center">
  <img src="assets/ledvar-256.png" alt="Ledvar" width="88">
</p>

# ledvar-ingest

> The Ledvar collector→gateway **ingest wire contract** — the gRPC `Submit` service and its messages.
> Transport, not protocol.

**Documentation:** [ledvar.org](https://ledvar.org)

`ledvar-ingest` is the single artifact the **collector** (client) and the **gateway** (server) share so
they cannot disagree about the wire. Two services that each defined their own envelope would drift on the
first new field; the contract lives here instead, exactly as `ledvar-core` is the shared data model.

It is **transport, not protocol.** The Ledvar [SPEC](https://github.com/ledvar/ledvar/blob/main/SPEC.md) is
encoding-agnostic and explicitly excludes the wire and the serialization format, so this gRPC contract is
an ecosystem convention — another ecosystem on the same protocol may carry facts over something else and
stay conformant.

- **Opaque payload.** [`SubmitRequest`](proto/ingest.proto) is `{ instance, snapshot_json }`:
  `snapshot_json` is the snapshot as **verbatim UTF-8 JSON bytes**, and `instance` rides *outside* the
  fact (`origin`/`provider` come from inside the snapshot). The gateway validates and re-hashes the bytes
  but **never re-serializes** them — N HA gateways must persist one identical byte form of the same fact.
- **One source per call, unary, synchronous ack.** A complete snapshot per `Submit`. That is
  also what **lets a client keep snapshots and send them later**: a replay is a sequence of these
  calls, one at a time, each acked before the next of the same source, so the timeline never records
  out of order. Keeping them or not is the caller's decision — the contract allows it and does not
  require it. (Why unary and not a stream: the workload is periodic and small, per-source acks are needed,
  and a long stream pins a collector to one gateway — worse for the stateless-gateway HA.)
- **Auth is transport, never a field.** mTLS is the default; the peer cert binds its **DNS SAN** to
  `origin_id` (the Common Name is never consulted — RFC 9525 no longer accepts it as an identity),
  which the gateway checks against the origin inside the snapshot. There is deliberately no credential
  field in any message, so mTLS drops in underneath without touching the contract.
- **Dependency-light** (`tonic` + `prost`), `#![forbid(unsafe_code)]`.

## The contract

```proto
service Ingest {
  rpc Submit(SubmitRequest) returns (SubmitResponse);   // one source, unary, synchronous ack
}

message SubmitRequest {
  string instance      = 1;   // outside the fact; origin/provider are inside snapshot_json
  bytes  snapshot_json = 2;   // UTF-8 JSON, verbatim, opaque — the seal is in the snapshot's `fingerprint`
}

message SubmitResponse {
  enum Outcome { OUTCOME_UNSPECIFIED = 0; OUTCOME_STORED = 1; OUTCOME_DUPLICATE = 2; }
  Outcome outcome = 1;        // only the two SUCCESSFUL outcomes; rejections are gRPC statuses
}
```

The full file, with the `RejectReason`/`SubmitError` details, is [`proto/ingest.proto`](proto/ingest.proto).

## Outcome ↔ gRPC status

Success is `OK` with `OUTCOME_STORED` or `OUTCOME_DUPLICATE` in the body. Every rejection is a **gRPC status** — visible
to retry and observability middleware, never a silent OK.

**How the reason travels today:** as the **prefix of the status message**, e.g.
`"Oversize: snapshot is 20000000 bytes …"`. The typed `SubmitError` is defined for the status *details*,
but implementations do not populate it yet — so branch on the status code and that prefix, and do not
depend on details being present. Adopting them later is additive: details start arriving, the prefix
stays.

**The prefix is not the enum value's name, and must not be derived from it.** The wire spells the value
`REJECT_REASON_BAD_IDENTITY`; the prefix is `BadIdentity`. These five literals are the contract:

| `RejectReason` | status-message prefix |
|---|---|
| `REJECT_REASON_QUOTA_RATE` | `QuotaRate` |
| `REJECT_REASON_QUOTA_CARDINALITY` | `QuotaCardinality` |
| `REJECT_REASON_OVERSIZE` | `Oversize` |
| `REJECT_REASON_MALFORMED` | `Malformed` |
| `REJECT_REASON_BAD_IDENTITY` | `BadIdentity` |

`REJECT_REASON_UNSPECIFIED` is never sent and has no prefix. Rust consumers should not hand-write these:
`RejectReason::status_prefix()` and `RejectReason::from_status_message()` carry them, and a test in this
crate freezes the spelling.

| Situation | gRPC status | `RejectReason` | What the client does |
|---|---|---|---|
| written | `OK` | — | done (`OUTCOME_STORED`) |
| same as last | `OK` | — | done (`OUTCOME_DUPLICATE`) |
| rate quota | `RESOURCE_EXHAUSTED` | `REJECT_REASON_QUOTA_RATE` | retry with jittered backoff |
| cardinality quota | `RESOURCE_EXHAUSTED` | `REJECT_REASON_QUOTA_CARDINALITY` | do **not** auto-retry; wait for an admin bump |
| over `max_snapshot_bytes` | `RESOURCE_EXHAUSTED` | `REJECT_REASON_OVERSIZE` | do **not** resend the same bytes — the refusal repeats until the limit is raised or the source is split by instance; a client that keeps snapshots may hold this one until then |
| malformed / hash mismatch | `INVALID_ARGUMENT` | `REJECT_REASON_MALFORMED` | log and drop — it is the client's own bug, and resending cures nothing, so never keep it |
| invalid provider/instance | `INVALID_ARGUMENT` | `REJECT_REASON_BAD_IDENTITY` | log and drop |
| certificate not authorized for the origin | `UNAUTHENTICATED` | — (no prefix) | fail loud |
| over `max_transport_bytes` | `OUT_OF_RANGE` (cut at the codec, never parsed) | — (no prefix) | fail loud |

Any other status — `INTERNAL` included — is not a verdict on the snapshot. Treat it as the transport
failures below: log it, and do not conclude the fact was stored or refused.

**Reading `outcome` from a newer peer.** The generated accessor `outcome()` maps a value this version
does not know to `OUTCOME_UNSPECIFIED`, so a future outcome and an unset field look the same through
it. `Outcome::try_from(response.outcome)` tells them apart, and a test in this crate pins both.

**Transport failures are different.** `UNAVAILABLE`, `DEADLINE_EXCEEDED` or a dropped connection leave
the outcome *unknown* — the fact may or may not have landed. The contract does not prescribe a
strategy; it guarantees the property that makes either one safe: **resubmission is idempotent.**
Storage keys write-on-change on the `record_hash`, so resending the same bytes appends nothing and
answers `OUTCOME_DUPLICATE`. That holds while the call is still the source's **last** record — which is
what the one-at-a-time rule buys — so sending the source's next snapshot before retrying the ambiguous
one forfeits it and writes the older fact after the newer.

A polling client may equally do nothing: its next cycle carries the current state, whose `record_hash`
is unchanged if the fact did not change. What that trades away is a fact that appears and disappears
between cycles. Neither path is free — every call spends rate quota and moves the source's liveness
timestamp.

## Implementing it in another language

The `.proto` is the contract, and it is meant to be copied. Point the reference compiler at it and
generate for whatever you are writing:

```sh
protoc -I proto --python_out=. proto/ingest.proto     # or --java_out, --cpp_out, …
```

CI compiles the file with `protoc --fatal_warnings` on every pull request, so what is published is
what the reference compiler accepts — not merely what this crate's pure-Rust builder tolerates.

Two things to know. The file carries no `option go_package` / `java_package`: a Ledvar-owned import
path for a language this project does not ship would be a lie, so generators that require one take it
at the call site instead — for Go, `--go_opt=Mingest.proto=your.module/path` (the name is the file as
seen under `-I proto`, without the directory). And the
`instance` rule below is yours to enforce; nothing in the generated code does it for you.

## Only the wire — not the validation rules

The normative `instance` rule (non-empty, ≤ 512 UTF-8 bytes, trimmed, no control characters) is
**not** in this crate. It is a validation contract, not the wire, so each implementation keeps
its own copy — the collector in its config layer, the gateway in the gateway, each pinned by that
implementation's own tests. Separate copies on purpose, not one shared library, so a third-party
collector in any language stays a first-class citizen. This crate is the envelope; who is allowed to
say what through it is the endpoints' job.

## Build

Pure Rust, **no `protoc`**: [`protox`](https://crates.io/crates/protox) compiles the `.proto` at build
time and hands the descriptor set to `tonic-prost-build`, so `cargo` fetches everything.

```bash
cargo build
cargo test
```

### Which tonic and prost

The generated stubs speak in `tonic::Status`, `tonic::Request`/`Response` and `prost::Message`, so those
two crates are **part of this crate's public API, not an implementation detail**. Pulling your own copy
at a different major version puts two of them in one dependency graph, and the compiler will not tell
you that. Building a server against `tonic = "0.13"` while this crate resolves 0.14 reports ``cannot
find `async_trait` in `tonic` `` and ``lifetime parameters or bounds on method `submit` do not match
the trait declaration`` — both pointing at your impl rather than at the real cause. Both crates are
re-exported: reach them as `ledvar_ingest::tonic` and `ledvar_ingest::prost` and the same build
succeeds untouched.

So `ledvar-ingest` 0.1.x speaks tonic 0.14.x and prost 0.14.x, and a major bump of either is a breaking
release of this crate: the wire does not move, the Rust API does. You still declare `tonic` yourself for
the transport half you need — `channel` for a client, `server` and `router` for a server — on that same
0.14.x line.

### There is no `IngestClient::connect()`

The stubs are generated with tonic's transport-convenience codegen **off** — that is what keeps this
crate free of hyper and axum. The visible consequence is that the generated client has no
`connect(dst)` constructor: the tonic hello-world line `IngestClient::connect("http://…")` does not
compile here, and the error (``no function or associated item named `connect` found``) points at the
generated file rather than at the cause.

Build the channel yourself and hand it over. It is one extra line, and the line every real client
wants anyway — TLS, timeouts and keep-alive are configured on the `Endpoint`, not on the stub:

```rust
use ledvar_ingest::tonic::transport::Endpoint;
use ledvar_ingest::v1::ingest_client::IngestClient;

let channel = Endpoint::from_shared(endpoint)?.connect().await?;  // or .connect_lazy()
let mut client = IngestClient::new(channel);
```

The server half has no equivalent gap: `IngestServer::new(svc)` is exactly what a tonic router expects.

## License

Apache-2.0. See [`LICENSE`](LICENSE) and [`NOTICE`](NOTICE).
