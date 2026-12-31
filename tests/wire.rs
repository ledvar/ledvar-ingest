//! Contract vectors for the wire itself: the envelope round-trips byte-for-byte, and the enum tags are
//! frozen (proto3 field/enum numbers are the contract — changing one is a breaking wire change).

use ledvar_ingest::v1::{RejectReason, SubmitError, SubmitRequest, SubmitResponse, submit_response::Outcome};
use prost::Message;

#[test]
fn the_envelope_round_trips_and_preserves_bytes_verbatim() {
    let req = SubmitRequest {
        instance: "5432".to_owned(),
        snapshot_json: br#"{"protocol_version":"0.1.0"}"#.to_vec(),
    };
    let back = SubmitRequest::decode(&req.encode_to_vec()[..]).expect("decodes");
    assert_eq!(back.instance, "5432");
    assert_eq!(back.snapshot_json, br#"{"protocol_version":"0.1.0"}"#);
}

#[test]
fn the_success_outcomes_have_the_frozen_wire_numbers() {
    // Only the two OK outcomes live in the body; rejections are gRPC statuses, not values here.
    assert_eq!(Outcome::Unspecified as i32, 0);
    assert_eq!(Outcome::Stored as i32, 1);
    assert_eq!(Outcome::Duplicate as i32, 2);
}

#[test]
fn the_reject_reasons_have_the_frozen_wire_numbers() {
    assert_eq!(RejectReason::Unspecified as i32, 0);
    assert_eq!(RejectReason::QuotaRate as i32, 1);
    assert_eq!(RejectReason::QuotaCardinality as i32, 2);
    assert_eq!(RejectReason::Oversize as i32, 3);
    assert_eq!(RejectReason::Malformed as i32, 4);
    assert_eq!(RejectReason::BadIdentity as i32, 5);
}

#[test]
fn a_reject_carries_a_typed_reason() {
    let err = SubmitError {
        reason: RejectReason::Oversize as i32,
        detail: "over max_snapshot_bytes".into(),
    };
    let back = SubmitError::decode(&err.encode_to_vec()[..]).unwrap();
    assert_eq!(back.reason(), RejectReason::Oversize);
}

#[test]
fn the_field_tags_are_frozen() {
    // The enum numbers were already pinned; the FIELD numbers are just as much the contract, and
    // renumbering one is a silent wire break — an old peer would read the new field as the old one.
    // In proto3 the key byte is `(field_number << 3) | wire_type`, so the encoded prefix pins the tag.
    let req = SubmitRequest {
        instance: "i".into(),
        snapshot_json: b"j".to_vec(),
    };
    let bytes = req.encode_to_vec();
    // instance = field 1, length-delimited → (1 << 3) | 2 = 0x0A, then len 1, then 'i'.
    assert_eq!(
        &bytes[0..3],
        &[0x0A, 0x01, b'i'],
        "instance must stay field 1: {bytes:02x?}"
    );
    // snapshot_json = field 2, length-delimited → (2 << 3) | 2 = 0x12.
    assert_eq!(
        &bytes[3..6],
        &[0x12, 0x01, b'j'],
        "snapshot_json must stay field 2: {bytes:02x?}"
    );

    // SubmitError: reason = field 1 (varint → 0x08), detail = field 2 (length-delimited → 0x12).
    let err = SubmitError {
        reason: RejectReason::Oversize as i32,
        detail: "d".into(),
    };
    let bytes = err.encode_to_vec();
    assert_eq!(
        &bytes[0..2],
        &[0x08, 0x03],
        "reason must stay field 1 (Oversize = 3)"
    );
    assert_eq!(&bytes[2..5], &[0x12, 0x01, b'd'], "detail must stay field 2");

    // SubmitResponse: outcome = field 1 (varint → 0x08).
    let bytes = SubmitResponse {
        outcome: Outcome::Duplicate as i32,
    }
    .encode_to_vec();
    assert_eq!(bytes, [0x08, 0x02], "outcome must stay field 1 (Duplicate = 2)");
}

/// An additive release may add an outcome. An old client then receives a number it has no name for,
/// and the generated `outcome()` accessor answers `Unspecified` — the same answer as a field that was
/// never set. A client that branches on the accessor would report a gateway bug that does not exist.
/// The raw field keeps the number, and `try_from` is what tells the two cases apart.
#[test]
fn an_unknown_outcome_is_distinguishable_from_an_unset_one() {
    const FROM_THE_FUTURE: i32 = 99;
    let future = SubmitResponse::decode(&[0x08, FROM_THE_FUTURE as u8][..]).expect("decodes");
    assert_eq!(future.outcome, FROM_THE_FUTURE, "the number survives decoding");
    assert_eq!(future.outcome(), Outcome::Unspecified, "the accessor hides it");
    assert!(Outcome::try_from(future.outcome).is_err(), "try_from reveals it");

    let unset = SubmitResponse::decode(&[][..]).expect("decodes");
    assert_eq!(Outcome::try_from(unset.outcome), Ok(Outcome::Unspecified));
}

/// The crate docs and SECURITY.md warn that `{:?}` on a request prints the whole payload, at more than
/// four times its size for ASCII JSON. This holds the warning to account: every printable ASCII byte
/// is written as its decimal value plus a separator, which is four or five characters.
#[test]
fn debug_prints_the_whole_payload_at_over_four_times_its_size() {
    let payload = br#"{"protocol_version":"0.1.0","nodes":[{"path":"kernel.hostname","value":"h"}]}"#;
    let req = SubmitRequest {
        instance: "i".into(),
        snapshot_json: payload.to_vec(),
    };
    let printed = format!("{req:?}");
    assert!(
        printed.len() > 4 * payload.len(),
        "{} printed bytes for a {}-byte payload",
        printed.len(),
        payload.len()
    );
    // And it is the payload itself, recoverable: the first bytes `{"p` are 123, 34, 112.
    assert!(printed.contains("[123, 34, 112, "));
}

#[test]
fn the_payload_is_bytes_not_a_string() {
    // `snapshot_json` is `bytes` on purpose: the gateway must RECEIVE a malformed payload in order to
    // refuse it. Were this a proto3 `string`, non-UTF-8 could not cross the wire at all, and the
    // collector would get an encoding error instead of the gateway's typed MALFORMED verdict.
    let junk = vec![0xff, 0xfe, 0x00, 0x80];
    let req = SubmitRequest {
        instance: "i".into(),
        snapshot_json: junk.clone(),
    };
    let back = SubmitRequest::decode(&req.encode_to_vec()[..]).expect("non-UTF-8 must cross the wire");
    assert_eq!(back.snapshot_json, junk);
}

#[test]
fn an_empty_payload_round_trips() {
    // proto3 omits default values on the wire, so an empty payload encodes to nothing for that field.
    // It must still decode back to an empty vec — the gateway refuses it as MALFORMED, which it can
    // only do if it arrives.
    let req = SubmitRequest {
        instance: "i".into(),
        snapshot_json: Vec::new(),
    };
    let back = SubmitRequest::decode(&req.encode_to_vec()[..]).unwrap();
    assert!(back.snapshot_json.is_empty());
    assert_eq!(back.instance, "i");
}

/// CONTRIBUTING.md says this crate validates nothing: a malformed, over-long or empty `instance` is
/// **not** refused here, and a huge payload still crosses intact — refusing is the endpoint's job, and
/// it can only refuse what arrives. Each of those is an input the gateway turns into a typed verdict.
#[test]
fn what_the_endpoint_must_refuse_still_crosses_the_wire() {
    const OVER_THE_INSTANCE_CEILING: usize = 2048; // the endpoints' ceiling is 512 bytes
    const A_LARGE_PAYLOAD: usize = 1024 * 1024;
    let instances = [
        String::new(),
        "k".repeat(OVER_THE_INSTANCE_CEILING),
        "line\nbreak\u{0}nul".to_owned(),
        "  padded  ".to_owned(),
    ];
    for instance in instances {
        let req = SubmitRequest {
            instance: instance.clone(),
            snapshot_json: b"{}".to_vec(),
        };
        let back = SubmitRequest::decode(&req.encode_to_vec()[..]).expect("the wire validates nothing");
        assert_eq!(back.instance, instance);
    }

    let payload: Vec<u8> = (0..A_LARGE_PAYLOAD).map(|i| (i % 251) as u8).collect();
    let req = SubmitRequest {
        instance: "i".into(),
        snapshot_json: payload.clone(),
    };
    let back = SubmitRequest::decode(&req.encode_to_vec()[..]).expect("a large payload crosses");
    assert!(
        back.snapshot_json == payload,
        "the large payload arrives byte for byte"
    );
}

/// The header of `ingest.proto` promises the contract "evolves additively — a new field takes a new
/// tag, a tag is never reused or repurposed". That promise only means something if an **old** peer
/// survives a **new** peer's message: it must read the fields it knows and skip the one it does not,
/// rather than failing to decode. Without this test, a change to the codec settings could turn every
/// additive release into a breaking one, and the first symptom would be a fleet of collectors that
/// cannot talk to an upgraded gateway.
#[test]
fn an_old_decoder_survives_a_future_field() {
    let mut buf = SubmitRequest {
        instance: "kernel".into(),
        snapshot_json: br#"{"protocol_version":"0.1.0"}"#.to_vec(),
    }
    .encode_to_vec();
    // What a newer peer would append: field 3, wire type 2 → (3 << 3) | 2 = 0x1A, length 2, "xy".
    buf.extend_from_slice(&[0x1A, 0x02, b'x', b'y']);

    let back = SubmitRequest::decode(&buf[..]).expect("an unknown field must not break decoding");
    assert_eq!(back.instance, "kernel", "the known fields still arrive");
    assert_eq!(back.snapshot_json, br#"{"protocol_version":"0.1.0"}"#);

    // The same for the response and the error, so no message type is left out of the guarantee.
    let mut resp = SubmitResponse {
        outcome: Outcome::Duplicate as i32,
    }
    .encode_to_vec();
    resp.extend_from_slice(&[0x1A, 0x02, b'x', b'y']);
    assert_eq!(
        SubmitResponse::decode(&resp[..])
            .expect("unknown field")
            .outcome(),
        Outcome::Duplicate
    );

    let mut err = SubmitError {
        reason: RejectReason::Oversize as i32,
        detail: "d".into(),
    }
    .encode_to_vec();
    err.extend_from_slice(&[0x22, 0x02, b'x', b'y']); // field 4
    let back = SubmitError::decode(&err[..]).expect("unknown field");
    assert_eq!(back.reason(), RejectReason::Oversize);
    assert_eq!(
        back.detail, "d",
        "the detail survives alongside the unknown field"
    );
}

/// In proto3 an enum's values live in the **enclosing package's** namespace, not inside the enum.
/// An unprefixed value such as `MALFORMED` therefore claims `ledvar.ingest.v1.MALFORMED` for the whole
/// package, and a second enum declaring the same value anywhere in it fails to compile — turning a
/// change this contract promises is additive into one that cannot be made at all. Prost strips the
/// prefix, so the generated Rust is identical either way and no Rust test can catch a regression; this
/// one reads the contract itself.
#[test]
fn every_enum_value_is_prefixed_with_its_enum_name() {
    let proto = include_str!("../proto/ingest.proto");
    let mut enclosing: Option<String> = None;
    let mut depth_of_enum = 0usize;
    let mut checked = 0usize;

    for line in proto.lines() {
        let code = line.split("//").next().unwrap_or("").trim();
        if let Some(rest) = code.strip_prefix("enum ") {
            // `RejectReason` -> `REJECT_REASON`, so `OVERSIZE` must read `REJECT_REASON_OVERSIZE`.
            let name = rest.split_whitespace().next().unwrap_or_default();
            let mut screaming = String::new();
            for (i, ch) in name.char_indices() {
                if ch.is_uppercase() && i != 0 {
                    screaming.push('_');
                }
                screaming.push(ch.to_ascii_uppercase());
            }
            enclosing = Some(screaming);
            depth_of_enum = 0;
            continue;
        }
        let Some(prefix) = enclosing.as_deref() else {
            continue;
        };
        depth_of_enum += code.matches('{').count();
        if code.starts_with('}') && depth_of_enum == 0 {
            enclosing = None;
            continue;
        }
        if let Some((value, _)) = code.split_once('=')
            && !value.trim().is_empty()
        {
            let value = value.trim();
            assert!(
                value.starts_with(&format!("{prefix}_")),
                "`{value}` must be `{prefix}_{value}`: unprefixed enum values squat on the package \
                 namespace and make a later additive enum impossible to compile"
            );
            checked += 1;
        }
    }
    assert_eq!(
        checked, 9,
        "the contract declares 9 enum values (3 outcomes + 6 reasons)"
    );
}

/// gRPC routes on the HTTP/2 `:path`, and for this contract those bytes are
/// `/ledvar.ingest.v1.Ingest/Submit` — composed from the `package`, the `service` and the `rpc` name.
/// It is as much a frozen part of the wire as any field tag, and more brutal when it moves: a wrong
/// tag corrupts one field, a wrong path means every deployed collector gets `UNIMPLEMENTED` and
/// nothing is ingested at all. Renaming any of the three is a silent, compiling change on both sides,
/// so it is pinned here against the contract file *and* against what codegen actually produced.
#[test]
fn the_grpc_route_is_frozen() {
    let proto = include_str!("../proto/ingest.proto");
    let field = |keyword: &str| {
        proto
            .lines()
            .map(|l| l.split("//").next().unwrap_or("").trim())
            .find_map(|l| l.strip_prefix(keyword))
            .map(|rest| {
                rest.trim()
                    .trim_end_matches([';', '{'])
                    .trim()
                    .split(['(', ' '])
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            })
            .unwrap_or_else(|| panic!("the contract declares no `{keyword}`"))
    };

    let (package, service, method) = (field("package "), field("service "), field("rpc "));
    assert_eq!(
        format!("/{package}.{service}/{method}"),
        "/ledvar.ingest.v1.Ingest/Submit",
        "the route deployed peers already speak"
    );

    // And the generated stubs agree with the file they were generated from.
    assert_eq!(
        ledvar_ingest::v1::ingest_server::SERVICE_NAME,
        "ledvar.ingest.v1.Ingest"
    );
}

/// SECURITY.md names one concrete threat for this crate: *"a panic or unbounded allocation while
/// decoding a hostile message — the gateway points this at untrusted input; decoding must fail with an
/// error, not die."* Every case below is a byte string an attacker can send instead of a message, and
/// each must come back as `Err`.
///
/// The declared-length case is the allocation one and the test is its own guard: six bytes declare a
/// four-gigabyte payload, so a decoder that trusted the length before checking the buffer would take
/// the machine down here rather than fail an assertion.
#[test]
fn a_hostile_byte_string_is_refused_not_fatal() {
    let good = SubmitRequest {
        instance: "kernel".into(),
        snapshot_json: b"{}".to_vec(),
    }
    .encode_to_vec();

    let hostile: [(&str, Vec<u8>); 7] = [
        ("a message cut short", good[..good.len() - 1].to_vec()),
        // Field 2, length-delimited, declaring 0xFFFFFFFF bytes — and carrying none.
        (
            "a declared length of 4 GiB",
            vec![0x12, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F],
        ),
        ("a length pointing past the buffer", vec![0x12, 0x64, b'a', b'b']),
        // Field 1 is `string`, so length-delimited; this claims varint.
        ("the wrong wire type for a known field", vec![0x08, 0x01]),
        // `instance` is `string`: the decoder, not the gateway, must reject invalid UTF-8.
        ("invalid UTF-8 in the string field", vec![0x0A, 0x01, 0xFF]),
        ("a tag varint that never terminates", vec![0xFF; 12]),
        ("plain garbage", vec![0xFF, 0xFF, 0xFF, 0xFF]),
    ];

    for (what, bytes) in hostile {
        assert!(
            SubmitRequest::decode(&bytes[..]).is_err(),
            "decoding {what} must fail with an error, never panic or succeed"
        );
    }

    // The mirror of the case above, and the reason `snapshot_json` is `bytes`: the payload is opaque,
    // so the same byte that makes `instance` invalid must travel through it untouched. Judging the
    // snapshot is the gateway's job, and it cannot judge what the wire refused to carry.
    let opaque = SubmitRequest {
        instance: "kernel".into(),
        snapshot_json: vec![0xFF, 0xFE, 0x00],
    };
    let back =
        SubmitRequest::decode(&opaque.encode_to_vec()[..]).expect("a `bytes` payload carries anything");
    assert_eq!(back.snapshot_json, vec![0xFF, 0xFE, 0x00]);
}

/// The status-message prefix is, today, the **only** machine-readable reason a client gets: the typed
/// `SubmitError` details are defined and deliberately not populated yet. So the prefix is wire, and
/// wire is frozen.
///
/// It is also the one part of this contract that cannot be derived from the `.proto` by reading it:
/// the value is spelled `REJECT_REASON_BAD_IDENTITY` and the prefix is `BadIdentity`. That gap exists
/// only because it is what Rust codegen produces, and an implementer in another language — the whole
/// reason a `.proto` is published — would reasonably emit `REJECT_REASON_BAD_IDENTITY:` and be
/// unparseable to every other end. These five literals are the contract; this test is what stops them
/// moving.
#[test]
fn the_status_prefix_of_every_reason_is_frozen() {
    let expected = [
        (RejectReason::QuotaRate, "QuotaRate"),
        (RejectReason::QuotaCardinality, "QuotaCardinality"),
        (RejectReason::Oversize, "Oversize"),
        (RejectReason::Malformed, "Malformed"),
        (RejectReason::BadIdentity, "BadIdentity"),
    ];
    for (reason, prefix) in expected {
        assert_eq!(reason.status_prefix(), Some(prefix), "{reason:?}");
        // And it round-trips out of a real refusal message.
        let message = format!("{prefix}: some human detail");
        assert_eq!(
            RejectReason::from_status_message(&message),
            Some(reason),
            "{message}"
        );
    }
    // Unspecified is never sent and therefore has no prefix.
    assert_eq!(RejectReason::Unspecified.status_prefix(), None);
}

/// Parsing must not guess. A message with no prefix, or one whose reason word is only human detail,
/// is "refused, reason unknown" — which is exactly what a status from an older or foreign
/// implementation looks like, and treating it as a known reason would branch a collector wrongly.
#[test]
fn a_message_without_a_real_prefix_yields_no_reason() {
    for message in [
        "",
        "no colon here",
        "the snapshot was Oversize but this is prose",
        ": leading colon",
        "REJECT_REASON_OVERSIZE: the wire spelling is not the prefix",
        "oversize: lower case is a different string",
        " Oversize: a leading space is not the prefix",
    ] {
        assert_eq!(
            RejectReason::from_status_message(message),
            None,
            "{message:?} must not be read as a reason"
        );
    }
}
