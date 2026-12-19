# Changelog

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-sortable` will be documented in this file.

## 0.1.0 - 2026-12-15

- First release. Port of `spatie/eloquent-sortable` for Laravel Rust: an order column maintained in model `Hooks`, move up/down/to start/to end/to position, swap, scoped ordering per parent or category with `OrderScope`, a permutation-checked `reorder_scope` for drag-and-drop endpoints, `set_new_order` and `set_new_order_by`, `ordered`/`ordered_desc` queries, positions and neighbours, and an `Ordering` service. Moves run in a transaction and rewrite the scope densely, so gaps and duplicates are repaired instead of accumulating; a unique index over the scope and order columns is safe.
