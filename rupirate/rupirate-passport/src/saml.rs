//! The SAML2 bearer grant (RFC 7522) — DOCUMENTED BLOCK.
//!
//! This module exists to record, in code, why the SAML2 bearer
//! grant is not implemented — not to fake it. The grant requires the
//! server to verify the XML signature on a SAML2 assertion
//! (RFC 7522 §2.1, XMLDSig): canonicalize the signed XML
//! (Exclusive XML Canonicalization, C14N), hash it, and verify the
//! RSA signature against the registered IdP certificate, then check
//! the assertion's Conditions (NotBefore / NotOnOrAfter, Audience =
//! the token endpoint) and extract the NameID as the subject.
//!
//! What is available: XML parsing (`quick-xml`, `roxmltree` are in
//! the dependency tree) and RSA signature verification (`ring`,
//! via `jsonwebtoken`). What was missing when this was written:
//! XML canonicalization and XMLDSig verification — no crate that
//! implemented them was available to this workspace.
//! Canonicalization is not a small helper: Exclusive C14N has to
//! reproduce, byte for byte, the canonical form the IdP signed —
//! namespace handling, attribute ordering, whitespace rules — and
//! a hand-rolled version that gets any of it wrong silently
//! accepts forgeries or rejects valid assertions. An implementation
//! that parses the XML and trusts the NameID without verifying the
//! signature would be worse than no implementation: anyone could
//! mint an assertion for any user.
//!
//! Re-checked 2026-12-17: the laravel-rust 0.4 framework still
//! ships nothing SAML- or XMLDSig-shaped (a search of every
//! laravel-rust 0.4.0 crate for `saml`, `xmlsec`, `xmldsig`, and
//! `canonicali` finds only filesystem path canonicalization). The
//! crate landscape has moved, though: pure-Rust XMLDSig/C14N
//! crates now exist on crates.io (for example `xml-sec` and
//! `bergshamra`). They are new, small, and unaudited, and taking
//! one into the signature-verification path of an OAuth server is
//! a dependency and trust decision, not a routine bump — so the
//! grant stays unbuilt until that decision is made deliberately,
//! with an evaluation against real IdP-signed assertions
//! (signature-wrapping resistance included). The block is now
//! "no vetted XMLDSig dependency", not "no XMLDSig crate exists".
//!
//! So the grant is not shipped, and `urn:ietf:params:oauth:
//! grant-type:saml2-bearer` is deliberately absent from the RFC
//! 8414 metadata's `grant_types_supported` and from discovery.
//! The pieces that would be needed, when an XMLDSig crate becomes
//! available: base64-decode the assertion, parse it, verify the
//! XML signature against the IdP certificate (config
//! `saml_idp_cert_pem`, per-IdP), check Conditions and Audience,
//! extract the NameID, and map it to a user id through an app hook
//! parallel to `with_userinfo_claims` (default: the NameID must be
//! a numeric user id). The hook and config are not added today,
//! because adding them without the verification behind them would
//! imply a grant that does not exist.
