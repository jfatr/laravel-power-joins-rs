# Conventions for laravel-power-joins

This crate is a package for [laravel-rust](https://docs.rs/laravel-rust), a port of
[`kirschbaum-development/eloquent-power-joins`](https://github.com/kirschbaum-development/eloquent-power-joins).
It follows the conventions of Spatie's laravel-rust packages (`spatie-laravel-query-builder`,
`spatie-laravel-permission`) and of the framework itself. Review every change against these rules.

## Rust API

1. Follow the [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/).
2. Every public type implements `Debug` (the `missing_debug_implementations` lint enforces it).
3. Every public item has documentation (`missing_docs`). A public function whose result fails documents
   its failures in an `# Errors` section (`clippy::missing_errors_doc`, part of `clippy::pedantic`).
4. Expected failures return `laravel::Error`, never panic. A panic is acceptable only for a broken
   invariant of this crate, with `unreachable!` and the reason.
5. No `unsafe` (`unsafe_code = "forbid"`).

## laravel-rust

6. Depend on `laravel-rust` with a caret requirement (`version = "0.3"`), never an exact pin (`=0.3.x`):
   an exact pin cannot be combined with applications on a newer patch.
7. Use the framework's public facade (`laravel::…`), never `laravel-rust-database` directly and never a
   `#[doc(hidden)]` item (`__name`, `AnyRelation`, `Definition`, `JoinTable`, `Variant`). The keys of
   a `#[model]` relation are behind those items, so relations are described again with this crate's
   functions (`has_many`, `belongs_to`, ...) from the models' public `Column`s.
8. Reuse what the framework owns: joins are the query builder's `join` / `left_join` / `right_join`,
   conditions are `Condition`s, and model queries keep selecting their own table's columns
   (`table.*`, which laravel-rust adds when it reads models). Never build SQL text by hand.
9. The query's clauses are private to the framework. Read them only from `Builder::to_sql`, only in
   `src/support/`, and only to tell whether a query already holds a join. When in doubt, join again:
   a duplicate join fails loudly, a wrong skip returns wrong rows.

## Shared primitives

10. Join primitives that don't depend on this crate's types (a table with its alias and soft-delete
    column, join kinds, generated aliases, soft-delete conditions, the "already joined" check) live in
    `src/support/`. The sibling ports keep theirs the same way, so a shared crate can be extracted
    later if the duplication proves real. Don't add a dependency on a sibling crate.

## Behaviour

11. Behaviour follows the PHP package unless the README's comparison table says otherwise.

## Tests and docs

12. A bug fix comes with a regression test. Integration tests run a real laravel-rust application on
    in-memory SQLite (`tests/sqlite.rs`) through the scenarios of `tests/common`, which the ignored
    `tests/postgres.rs` and `tests/mysql.rs` run on real servers. Scenarios compare the models a query
    returns; `tests/sqlite.rs` also checks the SQL the joins compile to.
13. A change to the public API updates the README example and the comparison table with the PHP package.
14. `Cargo.lock` stays committed, including for this library, so CI and advisory checks are reproducible.
15. Nothing is pushed or published without the maintainer's say-so.
16. `scripts/check` must pass: formatting, clippy with `-D warnings`, tests, doctests, docs with
    `-D warnings` and `cargo publish --dry-run`.
