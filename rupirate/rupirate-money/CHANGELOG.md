# Changelog

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.1.0

- Initial release: `Money` in integer minor units with a built-in ISO 4217 currency table (zero, two, and three decimal currencies), strict parsing, overflow-checked arithmetic with currency-mismatch refusal, explicit rounding modes, split and weighted allocation that sums back exactly, exact rational exchange rates, display formatting, a `MoneyRule` validation rule, a `MoneyCast` storage pair, serde object form, and an exact bridge to the framework `Decimal`.
