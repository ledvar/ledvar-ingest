#![forbid(unsafe_code)]
//! The Ledvar collector→gateway **ingest wire contract**.
//!
//! This crate is the single artifact the collector (client) and the gateway (server) share so they
//! cannot disagree about the wire. It is **transport, not protocol**: the Ledvar SPEC is
//! encoding-agnostic and explicitly excludes the wire and the serialization format, so this contract
//! lives here in the ecosystem, not in [`ledvar-core`](https://github.com/ledvar/ledvar-rs).
//!
//! It carries the fact **opaquely**: [`v1::SubmitRequest`] is `{ instance, snapshot_json }`, where
//! `snapshot_json` is the snapshot as verbatim UTF-8 JSON bytes and `instance` rides *outside* the fact
//! (`origin`/`provider` come from inside the snapshot). The gateway validates and re-hashes the bytes
//! but never re-serializes them — N HA gateways must persist one identical byte form of the same fact.
//!
//! Authentication is **not** modeled here: mTLS is transport, the peer cert binds its
//! **DNS SAN** to `origin_id` (the Common Name is never consulted — RFC 9525 no longer accepts it
//! as an identity), and there is deliberately no credential field in any message.
//!
//! This crate is **only the wire.** The normative `instance` rule is a validation
//! contract, not part of the wire, so it lives with each implementation — the collector's copy in its
//! own config layer, the gateway's copy in the gateway — each pinned by that implementation's own
//! tests, not centralized here.
//!
//! # Reading a refusal
//!
//! Success is `OK` with [`v1::submit_response::Outcome`] in the body — `Stored` or `Duplicate` (the
//! wire spells them `OUTCOME_STORED` / `OUTCOME_DUPLICATE`), both of which mean the call worked. Read it
//! with `Outcome::try_from(response.outcome)`: the generated `outcome()` accessor maps a value this
//! version does not know — one a newer gateway may send — to `Unspecified`, hiding it. Every
//! refusal is a **gRPC status**, never a silent OK, and today the reason is the **prefix of the status
//! message**: `"Oversize: …"`, `"Malformed: …"`,
//! `"BadIdentity: …"`, `"QuotaRate: …"`, `"QuotaCardinality: …"`, followed by human detail. Note the
//! spelling: the wire value is `REJECT_REASON_BAD_IDENTITY`, the prefix is `BadIdentity` — do not
//! derive one from the other, use [`v1::RejectReason::status_prefix`] and
//! [`v1::RejectReason::from_status_message`]. [`v1::SubmitError`] is defined for the status *details*, but
//! implementations do not populate it yet, so branch on the status code and that prefix and do not
//! require details to be present. Adopting them later is additive: details start arriving, the prefix
//! stays. The full table, including which refusals a client should retry, is in the crate's README.
//!
//! A **transport** failure — `UNAVAILABLE`, `DEADLINE_EXCEEDED`, a dropped connection — is not a
//! refusal: the outcome is *unknown*. The contract prescribes no strategy, but guarantees that
//! **resubmission is idempotent**: storage keys write-on-change on the `record_hash`, so resending
//! the same bytes appends nothing and answers `Duplicate`. That holds while the call is still that
//! source's **last** record, which is what sending one at a time buys.
//!
//! ```
//! use ledvar_ingest::v1::{RejectReason, SubmitRequest, SubmitResponse, submit_response::Outcome};
//! use ledvar_ingest::prost::Message; // the re-export: one prost in the graph, guaranteed
//!
//! // The envelope: the fact travels opaquely, the instance rides outside it.
//! let req = SubmitRequest {
//!     instance: "kernel".to_owned(),
//!     snapshot_json: br#"{"protocol_version":"0.1.0"}"#.to_vec(),
//! };
//! let back = SubmitRequest::decode(&req.encode_to_vec()[..])?;
//! assert_eq!(back.snapshot_json, req.snapshot_json); // verbatim, byte for byte
//!
//! // The success path: both outcomes mean the call worked — DUPLICATE is write-on-change
//! // keeping the prior row, not a failure to store.
//! let ok = SubmitResponse { outcome: Outcome::Duplicate as i32 };
//! assert_eq!(ok.outcome(), Outcome::Duplicate);
//!
//! // A refusal, as a client reads it today — from the contract, not by hand-spelling a prefix.
//! let status =
//!     ledvar_ingest::tonic::Status::resource_exhausted("Oversize: snapshot is 20000000 bytes");
//! assert_eq!(RejectReason::from_status_message(status.message()), Some(RejectReason::Oversize));
//! assert_eq!(RejectReason::Oversize.status_prefix(), Some("Oversize"));
//! assert_eq!(RejectReason::Oversize as i32, 3); // the wire number is frozen
//! # Ok::<(), ledvar_ingest::prost::DecodeError>(())
//! ```
//!
//! One caution before you log: the generated messages derive `Debug`, and `snapshot_json` is `bytes`,
//! so `{:?}` on a [`v1::SubmitRequest`] prints the whole payload as decimal byte values — the fact in
//! full, at more than four times its size for ASCII JSON. Log `instance` and `snapshot_json.len()`, never the message
//! itself.
//!
//! # What is in the box
//! - [`v1`] — the generated tonic client + server stubs and prost message types for `ledvar.ingest.v1`.
//! - [`tonic`] and [`prost`] — re-exported, because they are part of this crate's public API.
//!
//! # Which tonic and prost
//!
//! The generated stubs speak in `tonic::Status`, `tonic::Request`/`Response` and `prost::Message`, so
//! those two crates are **part of this crate's surface, not an implementation detail**. A consumer
//! that pulls its own copy at a different major version ends up with two of them in one graph, and
//! the compiler does not say so. Building a server against tonic 0.13 while this crate resolves 0.14
//! reports `cannot find \`async_trait\` in \`tonic\`` and `lifetime parameters or bounds on method
//! \`submit\` do not match the trait declaration` — errors that point at the impl, not at the real
//! cause. Reaching both crates through `ledvar_ingest::tonic` / `ledvar_ingest::prost` makes that
//! situation unreachable: the same build succeeds untouched.
//!
//! Consequently `ledvar-ingest` 0.1.x speaks tonic 0.14.x and prost 0.14.x, and a major bump of
//! either is a breaking release of this crate — the wire does not move, but the Rust API does. A
//! consumer still declares `tonic` directly for the transport half it needs (`channel` for a client,
//! `server` and `router` for a server); it must be the same 0.14.x line.

/// Generated tonic client + server stubs and message types for the `ledvar.ingest.v1` package.
///
/// See [`v1::ingest_client::IngestClient`] (collector side) and
/// [`v1::ingest_server::IngestServer`] (gateway side).
pub mod v1 {
    tonic::include_proto!("ledvar.ingest.v1");

    impl RejectReason {
        /// The literal prefix this reason takes in a refusal's status message, without the `": "`.
        ///
        /// **This is not the enum value's name.** On the wire the value is spelled
        /// `REJECT_REASON_QUOTA_CARDINALITY`; the prefix is `QuotaCardinality`. The difference is not a
        /// rule worth re-deriving in each implementation — it exists because that is what Rust codegen
        /// produces — so the five literals are pinned here and in the `.proto`, and a test fixes them.
        ///
        /// `Unspecified` has no prefix (it is never sent) and returns `None`.
        pub const fn status_prefix(self) -> Option<&'static str> {
            match self {
                RejectReason::Unspecified => None,
                RejectReason::QuotaRate => Some("QuotaRate"),
                RejectReason::QuotaCardinality => Some("QuotaCardinality"),
                RejectReason::Oversize => Some("Oversize"),
                RejectReason::Malformed => Some("Malformed"),
                RejectReason::BadIdentity => Some("BadIdentity"),
            }
        }

        /// Read the reason back out of a refusal's status message — the direction a client needs while
        /// the typed [`SubmitError`] details stay empty.
        ///
        /// Matches only a prefix that is followed by `':'`, so human detail containing a reason word
        /// cannot be mistaken for the reason itself. Returns `None` for a message that carries no
        /// recognised prefix, which is what a status from an older or foreign implementation looks
        /// like — treat that as "refused, reason unknown" rather than guessing.
        pub fn from_status_message(message: &str) -> Option<Self> {
            let (head, _) = message.split_once(':')?;
            [
                RejectReason::QuotaRate,
                RejectReason::QuotaCardinality,
                RejectReason::Oversize,
                RejectReason::Malformed,
                RejectReason::BadIdentity,
            ]
            .into_iter()
            .find(|r| r.status_prefix() == Some(head))
        }
    }
}

pub use prost;
pub use tonic;
