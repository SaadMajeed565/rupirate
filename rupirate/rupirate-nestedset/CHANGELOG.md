# Changelog

## 0.3.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.2.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-nestedset` will be documented in this file.

## 0.1.0 - 2026-12-15

- First release. Port of `kalnoy/nestedset` for Laravel Rust: nested-set trees on parent, left, right, and depth columns, scoped trees per tenant or menu, roots placed on create, transactional dense-renumbering moves (append, prepend, insert before and after, make root, sibling up and down) that refuse moves into the node's own subtree or across scopes, ancestor, descendant, child, and sibling range queries, subtree and promote-children deletes, a maximum depth, and integrity verification and repair from the parent column.
