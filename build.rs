// Compiles `proto/ingest.proto` into the tonic client + server stubs and prost message types at build
// time. `protoc`-free: protox parses the `.proto` in pure Rust and hands the descriptor set to
// tonic-prost-build, so the crate needs no protobuf compiler installed — `cargo` fetches everything.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fds = protox::compile(["proto/ingest.proto"], ["proto"])?;
    tonic_prost_build::configure()
        .build_client(true)
        .build_server(true)
        // No transport-convenience codegen (the client `connect(dst)` helper &c.), so the stubs
        // reference no `tonic::transport` and the crate compiles against `codegen`-only tonic —
        // no hyper/axum pulled into the contract. Consumers construct via `IngestClient::new(channel)`
        // (collector, `channel` feature) and `IngestServer::new(svc)` (gateway, `server` feature).
        .build_transport(false)
        .compile_fds(fds)?;
    Ok(())
}
