# Changelog

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-nestedset` will be documented in this file.

## 0.1.0 - 2026-12-15

- First release. Port of `kalnoy/nestedset` for Laravel Rust: nested-set trees on parent, left, right, and depth columns, scoped trees per tenant or menu, roots placed on create, transactional dense-renumbering moves (append, prepend, insert before and after, make root, sibling up and down) that refuse moves into the node's own subtree or across scopes, ancestor, descendant, child, and sibling range queries, subtree and promote-children deletes, a maximum depth, and integrity verification and repair from the parent column.
