# Rupirate Documentation Style

The house style for every rupirate package README and DOCUMENTATION guide.
Set by the user on 2026-12-18: proper docs, the way Laravel and Spatie
write them, confident packages, full code examples, properly organized.

## Voice

- Write as rupirate, full stop. The package is the subject. Never write
  "inspired by", "port of", "in the spirit of", or "not affiliated with"
  lines. No hedging about origin anywhere in README or DOCUMENTATION.
- Confident and plain. State what the package does, what it needs, and
  what it does not do. Limitations are stated plainly and confidently,
  never apologetically and never hidden.
- Second person, present tense, short paragraphs of 1 to 3 sentences.
  Plain direct English. No marketing fluff, no superlatives you cannot
  prove, no em-dashes, no testbed mentions.

## Accuracy

- Read the crate source, config, migrations, and tests before writing.
  Document only what the code actually does. Never invent APIs, env
  vars, defaults, or behavior.
- Every code example is complete: imports, setup, usage, and the result
  or output where it matters. No fragments that cannot compile in
  context. Examples use the facade path (`rupirate::<module>::...`)
  with one line telling direct-install users to swap the prefix.
- Compile-verify examples where feasible (doctest or a scratch check
  against the crate). Record in the work report which examples were
  compile-verified and which were read-verified against source/tests.
- Version numbers in install snippets match the current live version.
  Grep every version mention before committing.
- If behavior is unproven (no live provider proof, database-specific
  path), the Limitations section says so plainly. Confident docs never
  overclaim.

## README.md

Scannable, Spatie-style. Depth lives in DOCUMENTATION.md; do not
duplicate content verbatim between the two files.

Order:

1. Title (`# rupirate-<name>`)
2. Badge row: crates.io version, downloads, license, docs.rs. Absolute
   URLs, crates.io-safe:
   `[![crates.io](https://img.shields.io/crates/v/rupirate-<name>.svg)](https://crates.io/crates/rupirate-<name>)`
   `[![downloads](https://img.shields.io/crates/d/rupirate-<name>.svg)](https://crates.io/crates/rupirate-<name>)`
   `[![license](https://img.shields.io/crates/l/rupirate-<name>.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-<name>/LICENSE)`
   `[![docs.rs](https://docs.rs/rupirate-<name>/badge.svg)](https://docs.rs/rupirate-<name>)`
3. One-paragraph pitch: what it does and why you would use it.
4. Features: short bullet list, one line each.
5. Installation: facade first ("Recommended"), direct crate second,
   provider registration, migrate command if the package ships
   migrations.
6. Quick start: one complete, real example.
7. Configuration: env var table with defaults only, if the package has
   env config.
8. Documentation: absolute GitHub blob link to DOCUMENTATION.md.
9. Limitations: 2 to 4 plain bullets.
10. License: MIT, absolute link.

Plain `**Note:**` callouts only. No GitHub-only callout syntax, it does
not render on crates.io. All links absolute.

## DOCUMENTATION.md

The full guide, Laravel-docs quality.

Order:

1. Title and nested-bullet table of contents with `#slug` anchors.
   Every link matches a real heading slug. No HTML anchor tags.
2. Introduction: what it does, why you use it, the core pieces named
   briefly, then one running example introduced and used consistently
   through the whole guide.
3. Installation: facade first, direct second, provider, migrations,
   publishing config if supported.
4. Getting Started: a complete working walkthrough end to end.
5. One section per feature. Each section: explanation, full code
   example, result or edge case. `###` subsections, not walls of text.
   Reference the source file name where the reader would look.
6. Configuration reference: every env var and option, default, effect,
   in a table.
7. API reference where it helps: the main types and methods in tables.
8. Limitations: plain and complete.
9. License: MIT, absolute link.

Callouts sparingly, plain `**Note:**` / `**Warning:**` so they render
everywhere. Tables for options, methods, env vars, and commands.

## Images and diagrams

- Badge row in every README, always.
- A Mermaid diagram only where a flow or architecture is clearer drawn
  than written (webhook flow, token flow, queue lifecycle). Mermaid
  renders on GitHub. Keep diagrams small and accurate to the code.
- No decorative stock imagery. Any image URL is absolute.

## Consistency

- Same heading order in every package. Same install presentation. Same
  facade-first convention with the direct-install prefix note.
- One concept, one name, used consistently across README, guide, and
  code examples.
- Docs links are absolute GitHub blob URLs:
  `https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-<name>/DOCUMENTATION.md`
