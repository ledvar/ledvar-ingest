# Changelog

All notable changes to `ledvar-ingest` are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/). This project uses pre-1.0 SemVer (`0.y.z`): the
**minor** bumps for features or breaking changes, the **patch** for fixes.

## [0.1.0] — 2026-12-31

First release: the Ledvar collector→gateway ingest wire contract.

### Added
- The **`ledvar.ingest.v1`** gRPC contract (`proto/ingest.proto`): a single unary `Ingest.Submit` RPC
  that carries one source's complete snapshot per call — `SubmitRequest { instance, snapshot_json }`,
  where `snapshot_json` is the snapshot as verbatim UTF-8 JSON bytes and `instance` rides outside the
  fact. `SubmitResponse` returns the two successful outcomes (`OUTCOME_STORED` / `OUTCOME_DUPLICATE`).
- **How a refusal arrives.** Every rejection is a gRPC status, never a silent `OK`, and the reason is
  the **prefix of the status message** — `"Oversize: …"`, `"Malformed: …"`, `"BadIdentity: …"`,
  `"QuotaRate: …"`, `"QuotaCardinality: …"`. `SubmitError` is defined for the status *details* so both
  ends can adopt them later without a wire change: details start arriving, the prefix stays. The full
  `Outcome ↔ gRPC status` table, including which refusals a client should retry, is in the README.
- **The status-message prefixes are part of the wire, and the crate carries them.** While
  `SubmitError` details stay empty by design, the prefix is the only machine-readable reason a client
  gets, and it is the one part of this contract that cannot be derived from the `.proto`: the value is
  spelled `REJECT_REASON_BAD_IDENTITY`, the prefix is `BadIdentity`. That gap is simply what Rust
  codegen produces, and an implementer in another language — the reason a `.proto` is published at
  all — would reasonably emit `REJECT_REASON_BAD_IDENTITY:` and be unparseable to every other end. So
  the five literals are stated in the `.proto`, in the README and in the crate docs;
  `RejectReason::status_prefix()` and `RejectReason::from_status_message()` provide them so no Rust
  consumer hand-writes one; and a test freezes the spelling.
- The generated tonic client and server stubs (`v1::ingest_client` / `v1::ingest_server`) and prost
  message types, built from the `.proto` via `protox` + `tonic-prost-build` — pure Rust, no `protoc`
  needed to build. Transport codegen is off, so the stubs are generic over the transport and the
  contract pulls in neither the hyper client nor the hyper/axum server; each consumer adds the half it
  uses.
- **`tonic` and `prost` re-exported.** They appear in the generated signatures, so they are part of
  this crate's public API. Reaching them as `ledvar_ingest::tonic` / `ledvar_ingest::prost` keeps a
  single copy of each in the graph; two copies produce errors that name the wrong culprit (built
  against tonic 0.13, the compiler reports a missing `async_trait` and a lifetime mismatch on your own
  impl, never the duplicate crate). `0.1.x` speaks tonic 0.14.x and prost 0.14.x, and a major bump of
  either is a breaking release here even though the wire does not move.
- **The client has no `connect()`, and the README says so.** The stubs are built with
  `build_transport(false)`, which is what keeps hyper and axum out of the contract crate — and which
  also removes the line every tonic tutorial opens with (`IngestClient::connect(dst)`); the compiler
  answers with ``no function or associated item named `connect` found``, pointing at the generated
  file. The README shows the two-line `Endpoint` form: `IngestClient::new(channel)` and
  `IngestServer::new(svc)`, with tonic and prost reached through the re-exports.
- **Contract vectors** in `tests/wire.rs`: the proto3 field tags and enum numbers; the gRPC route
  `/ledvar.ingest.v1.Ingest/Submit`; a byte-for-byte envelope round-trip; an old decoder surviving a
  message that carries a future field, and an outcome it has no name for staying distinguishable
  from an unset one; the enum-prefix discipline, read off the `.proto` itself; and a
  set of hostile byte strings — truncated, wrong wire type, invalid UTF-8 in the `string` field, a tag
  varint that never terminates, and six bytes declaring a four-gigabyte payload — each of which must
  come back as an error rather than a panic or an allocation.
- **Documentation for someone implementing this in another language**: the `protoc` invocation, the
  note that generators requiring an import-path option (Go, Java) must supply it at the call site since
  the file deliberately declares none, and an SPDX + copyright + canonical-source header on the
  `.proto` itself, which is the one file here designed to be copied into another repository.
- `#![forbid(unsafe_code)]`; runtime dependencies are `tonic` + `tonic-prost` + `prost` only.
- **CI gates**: `fmt`, `clippy -D warnings` and `test`, all `--locked`; a job that runs the whole
  suite on the declared MSRV, read from `Cargo.toml` so the gate cannot drift from the promise; `cargo audit`; a
  `registry-only` job that refuses any dependency not resolved from crates.io (a sibling directory, a
  git URL, a `[patch]`); and a `contract` job that compiles the `.proto` with **protoc itself**,
  warnings fatal — protox is a reimplementation, and the implementers this contract is published for
  all use the reference compiler.

### Not here, on purpose
- The normative `instance` rule is a validation contract, not the wire — it stays with each
  implementation (the collector's config layer, the gateway), pinned by that implementation's own
  tests, not centralized in this crate. Separate copies are the point, so a third-party collector in
  any language stays a first-class citizen.
- Authentication. mTLS is transport, and there is deliberately no credential field in any message: one
  would make mTLS redundant and let the contract be spoofed at the application layer.

### Design decisions
- **Transport, not protocol:** the SPEC is encoding-agnostic — its §3 "Scope" puts "the wire transport"
  and "the serialization format used for transport or storage" out of scope — so this contract is an
  ecosystem convention, kept out of `ledvar-core`.
- **Opaque, verbatim payload:** the snapshot travels as `bytes` (not `string`) so the proto layer never
  renormalizes it; the gateway persists the exact bytes the collector produced (one byte form across N
  HA gateways). The seal (`record_hash`) is inside the snapshot's `fingerprint`. The mirror of that
  choice is that a byte sequence which makes `instance` invalid must still cross the wire inside
  `snapshot_json` — the gateway cannot refuse with a typed verdict what the wire refused to carry.
- **Unary, one source per call:** the workload is periodic and small, per-source acks are required, and
  a long stream would pin a collector to one gateway — worse for the stateless-gateway HA. Streaming
  stays a future additive option if a real high-rate case ever appears.
- **Resubmission is idempotent.** A lost ack leaves the outcome unknown; this contract prescribes no
  strategy but guarantees the property that makes any choice safe — storage keys write-on-change on the
  `record_hash`, so resending the same bytes appends nothing and answers `OUTCOME_DUPLICATE`. That
  holds while the call is still the source's *last* record, which is exactly what the one-at-a-time
  rule buys. A polling client may equally do nothing and let its next cycle carry the current state.
- **Auth is transport:** mTLS binds the peer certificate's **DNS SAN** to `origin_id` underneath the
  contract. The Common Name is never consulted — RFC 9525 no longer accepts it as an identity.
- **Additive evolution:** proto3 field and enum numbers are the contract — a new field takes a new tag,
  a tag is never reused. Every enum value carries its enum's name as a prefix, because in proto3 an
  enum's values live in the *enclosing package's* namespace: an unprefixed `MALFORMED` would claim
  `ledvar.ingest.v1.MALFORMED` for the whole package, and a later enum declaring the same value would
  fail to compile — making a purely additive change impossible.
- **The route is part of the wire.** `/ledvar.ingest.v1.Ingest/Submit` is composed from the package,
  the service and the rpc name. Renaming any of the three compiles silently on both sides and leaves
  every deployed collector receiving `UNIMPLEMENTED`, so all three are frozen and pinned by a test.
- **MSRV: Rust 1.96**, edition 2024.
