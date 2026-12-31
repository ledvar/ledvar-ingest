# Contributing to ledvar-ingest

`ledvar-ingest` is the wire contract the [Ledvar](https://github.com/ledvar/ledvar) collector and gateway
**both** depend on. It is a **contract**, not an implementation detail: the two ends must agree on it
byte-for-byte, so a change here can break the seam between two separately-deployed services.

## Before you start

- **A bug, a missing test, a clearer doc, a build fix?** Send the PR.
- **A change to the `.proto`?** proto3 field and enum numbers are the contract. **Additive only:** a new
  field or enum value takes a new tag; an existing tag is **never** reused, renumbered, or repurposed,
  and a field is never removed (deprecate it instead). Anything else is a breaking wire change that
  desynchronizes collectors and gateways at different versions — open an issue first.
- **Looking for the `instance` validation rule?** It is **not** here — it is a validation contract
  not the wire, so it lives with each implementation (the collector's config layer, the gateway),
  pinned by that implementation's own tests. Do not add it to this crate: separate copies are the
  point, so a third-party collector in any language stays a first-class citizen.
- **A change to the transport semantics** (unary vs streaming, the outcome↔status mapping)? That is a
  design decision, not an implementation detail — open an issue, do not just change the code.
- **A new dependency?** Open an issue first. At runtime the crate is deliberately `tonic`,
  `tonic-prost` and `prost` and nothing else, plus `protox` + `tonic-prost-build` to build.

## Getting set up

Stable Rust, **1.96+** (the MSRV). Building needs **no `protoc`** — `protox` compiles the `.proto` in
pure Rust, so `cargo` fetches everything. The `--locked` flags match the gate: without them a stale
`Cargo.lock` passes here and fails in CI.

```bash
cargo fmt --all
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo audit
```

If you touched `proto/ingest.proto`, reproduce the one gate the commands above do not cover — CI
compiles the contract with the *reference* compiler, because implementers in other languages use it and
protox is a reimplementation:

```bash
protoc --fatal_warnings -I proto --descriptor_set_out=/dev/null proto/ingest.proto
```

Run all of it before you push.

## The wire numbers are the contract

`tests/wire.rs` pins the field and enum numbers (`OUTCOME_STORED = 1`, `REJECT_REASON_QUOTA_RATE = 1`,
…), the gRPC route, and round-trips the envelope, so any accidental renumbering or rename breaks the
build on purpose. When you touch the `.proto`, those
vectors must still hold; if a number genuinely must change, that is a breaking version bump, not a tweak.

## Auth is transport — never a message field

There is no credential field in any message, by design: underneath the contract, mTLS binds the peer's
**DNS SAN** to `origin_id`. A PR that adds a token/api-key/identity field to a message is wrong — it would
make mTLS redundant and let the contract be spoofed at the application layer. Keep the envelope auth-free.

## Tests

Every change comes with tests. For a wire crate that means three things, and the last is the one people
forget.

The happy path: the envelope round-trips and the payload survives byte for byte. The frozen vectors: the
field tags and the enum numbers, asserted against the encoded bytes, so an accidental renumbering breaks
the build. And the hostile half — but note what "hostile" means *here*. This crate validates nothing: a
malformed, over-long or empty `instance` is **not** refused, because refusing is the endpoint's job, not
the envelope's. What must hold is that hostile input still **crosses** the wire intact — non-UTF-8 bytes,
an empty payload, a huge one — precisely so the gateway can receive it and answer with a typed refusal.
A wire that rejected malformed input would turn a diagnosable `REJECT_REASON_MALFORMED` verdict into an
encoding error at the sender.

## Pull requests

Work on a topic branch and open a PR against `main`, keep the diff to one idea. `main` is the released
line and is reached only by pull request, never directly. Every job of the gate must be green. No CLA,
no sign-off ritual.

## License

By contributing, you agree that your contribution is licensed under **Apache-2.0**
([`LICENSE`](LICENSE)). You keep your copyright; nothing is assigned to anyone.
