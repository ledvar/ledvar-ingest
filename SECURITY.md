# Security policy

## Reporting a vulnerability

**Do not open a public issue.**

Report privately through GitHub: **[Security → Report a vulnerability](https://github.com/ledvar/ledvar-ingest/security/advisories/new)**.
If that is unavailable to you, email **maykon.lma@gmail.com** — encrypted with the
[project signing key](https://ledvar.org/ledvar-public-key.asc) if you prefer
(fingerprint `750F 73CA 0EC5 9FB3 D945  CA12 911C CB7A 80D3 49FB`).

Please include the version, the message or `instance` that triggers it, and what you expected instead. A
failing test is the most useful thing you can send.

You will get an acknowledgement within **7 days**. There is no bounty; there is credit, if you want it.

## What counts as a vulnerability

This crate is the contract between the collector and the gateway — a security boundary. It defines the
envelope; it does **not** authenticate (that is mTLS, at the transport, in the consumer) and it does
**not** hold the `instance` validation rule (that lives with each endpoint). Treat as
security issues:

- **A panic or unbounded allocation while decoding a hostile message.** The gateway points this at
  untrusted input; decoding must fail with an error, not die. `tests/wire.rs` holds this to account
  with truncated messages, bad wire types, invalid UTF-8 in the `string` field, and a six-byte message
  declaring a four-gigabyte payload — send us a byte string they miss.
- **An added message field that carries authentication** (a token, an api-key, a claimed identity). Auth
  is transport by design; a credential in the payload is a spoofing surface and is itself a vulnerability.
- **A dependency with a known advisory.** `cargo audit` runs on every change; tell us if you spot one it
  misses.

Ordinary bugs — a confusing message, a slow path — are not security issues. Open them publicly.

This crate does **not** own mTLS, certificate handling, or the `DNS SAN = origin_id` binding — those
live in the gateway (server) and collector (client). A weakness there belongs to that repository, not
here.

## One thing to know before you log a message

The generated messages derive `Debug`, and `snapshot_json` is `bytes`, so `{:?}` on a `SubmitRequest`
prints the **entire payload** as a list of decimal byte values — the fact in full, and more than four
times its size for ASCII JSON. A 16 MiB snapshot becomes a log line of more than 64 MiB, and whatever the fact contains
is plainly recoverable from it. Log the fields you mean (`instance`, `snapshot_json.len()`), never the
message. This is not a defect in the generated code — every language's generated `.proto` types behave
this way — but a `tracing::error!(?request)` on an error path is an easy reflex, and this is the one
place to warn you about it.

## Supported versions

Only the **latest** published version. Pre-1.0, a fix ships as a new MINOR or PATCH — there are no
backports to older lines. A breaking change to what this crate actually owns — a renumbered field tag,
a renumbered enum value, or a renamed package, service or rpc, which together compose the route
`/ledvar.ingest.v1.Ingest/Submit` — is a coordinated version bump across collector and gateway,
announced, not a silent patch. (The `instance` ceiling is not one of these: it is documented here but
enforced by each endpoint, so changing it is an ecosystem announcement rather than a wire break.)

## The unsafe surface

`#![forbid(unsafe_code)]`. The crate depends only on `tonic`, `tonic-prost`, and `prost` at runtime,
plus `protox` + `tonic-prost-build` at build time (no `protoc`); the generated code is safe Rust.
