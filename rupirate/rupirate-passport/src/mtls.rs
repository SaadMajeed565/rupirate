//! mTLS certificate-bound tokens (RFC 8705) — DOCUMENTED BLOCK.
//!
//! This module exists to record, in code, why mTLS is not
//! implemented — not to fake it. The check the task required was
//! done first, and re-done against the installed laravel-rust 0.4
//! source on 2026-12-17: the framework still does not expose the
//! TLS peer certificate to handlers. Its HTTP server is built on
//! axum, and the only connection information a handler can read is
//! the socket address, via `ConnectInfo<SocketAddr>` in the request
//! extensions (`laravel-rust-http` 0.4.0 reads exactly that in
//! `http/request.rs` and `http/middleware/proxies.rs`, and its
//! `Request` exposes no `peer_certificate`, `client_certificate`,
//! or TLS extension at all). A search of every laravel-rust 0.4.0
//! crate for `peer_cert`, `client_cert`, `certificate`, and
//! `tls_client` finds only: the Reverb server's own TLS certificate
//! configuration (the certificate the server proves its identity
//! with, not a client's), the database config's `ssl_client_cert`
//! (the certificate this app presents to Postgres/MySQL as a
//! client — outbound, not inbound), and the HTTP client's reqwest
//! transport configuration. There is no `tls_client_auth`
//! configuration, no mTLS listener option, and no way for a handler
//! — or middleware — to learn which certificate a client
//! presented, or whether it presented one.
//!
//! Without the peer certificate, neither part of RFC 8705 can be
//! built honestly:
//!
//! * `tls_client_auth` (RFC 8705 §2.1) needs the certificate's
//!   subject/SAN to match against a registered client. There is no
//!   certificate to match against.
//! * Certificate-bound access tokens (RFC 8705 §3) need the
//!   SHA-256 thumbprint of the client certificate, both at issuance
//!   and at every presentation. There is no thumbprint to store or
//!   compare.
//!
//! A version that read the certificate from a header (for example
//! `X-Client-Cert`, as some proxies send) would be a fake: any
//! caller could forge the header, so the "binding" would bind
//! nothing. That is not implemented either.
//!
//! What is reserved for the day the framework exposes the peer
//! certificate: the `oauth_clients.tls_client_auth_subject_dn`
//! column (added by migration 000015) and the metadata field
//! `tls_client_auth` — neither is advertised or read today, and the
//! RFC 8414 metadata deliberately omits `tls_client_auth` from
//! `token_endpoint_auth_methods_supported` until it ships.
//!
//! Unblocking this needs a framework change: the server must
//! request client certificates, and hand the verified peer
//! certificate (or at least its SHA-256 thumbprint and subject DN)
//! to handlers through the request extensions.
