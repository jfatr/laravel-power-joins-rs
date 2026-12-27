# laravel-power-joins

Joins through relations for [laravel-rust](https://docs.rs/laravel-rust) model queries, ported from
[`kirschbaum-development/eloquent-power-joins`](https://github.com/kirschbaum-development/eloquent-power-joins).

Instead of writing joins by hand:

```sql
select users.* from users
inner join posts on posts.user_id = users.id
inner join comments on comments.post_id = posts.id
```

join the relations, query their existence with joins instead of `where exists`, and order by
related columns or aggregates:

```rust,ignore
User::query().join_relationship(join::posts().then(join::comments()));  // User::joinRelationship('posts.comments')
User::query().power_join_has(join::posts());                              // User::powerJoinHas('posts')
User::query().order_by_power_joins(join::profile(), UserProfile::city, Direction::Asc);
Post::query().order_by_power_joins_count(join::comments(), Comment::id, Direction::Desc);
```

```toml
[dependencies]
laravel = { package = "laravel-rust", version = "0.7", features = ["database-sqlite"] }
laravel-power-joins = "0.5"
```

For Laravel Rust 0.5 applications, keep `laravel-power-joins` on the 0.4.x series.

Requires Rust 1.99 and laravel-rust 0.7. The dependency on laravel-rust is a caret requirement,
so it combines with any 0.7.x application. An application still on laravel-rust 0.4 uses
`laravel-power-joins = "0.3"`, and one on laravel-rust 0.3 uses `"0.2"` (0.2.1). The crate's
`database-sqlite` (default), `database-postgres` and `database-mysql` features only matter when it
is built on its own; an application already picks its driver on its own `laravel` dependency.

### Upgrading from laravel-rust 0.4

The crate's API didn't change. Two things that laravel-rust 0.5 changed reach the joins:

- **Lost connections.** laravel-rust 0.5 runs a statement again, once, when its connection drops,
  except cursors and statements inside a transaction. Repeating a read changes nothing. A joined
  query can also write (`update`, `increment`, `delete`), and if the server had already run it, an
  `increment` through a join is added twice. Run it inside `db::transaction`, where it fails
  instead.
- **Texts in vector searches.** A join condition takes a text in `cosine_distance` with
  laravel-rust's `ai` feature, and so does `similar_to` on the joined query: see
  [Vector searches](#vector-searches).

### Upgrading from laravel-rust 0.3

laravel-rust 0.4 and later bind and store a `laravel::str::Ulid` in lowercase, where 0.3 stored
it in uppercase. Joins compare key columns with each other, so keys
stored in one case still join, but on PostgreSQL and SQLite, which compare text by case, a
lowercase foreign key written since 0.4 doesn't join an uppercase key stored by 0.3, and a `Ulid`
in a join condition (`on`, `constrain`) doesn't match it. Lowercase the stored keys and the
columns that reference them, as
[laravel-rust's upgrade guide](https://github.com/laravel/rust-framework/blob/v0.4.0/docs/upgrade.md#v0-4-0)
describes. MySQL's default collations ignore case, so rows there still join.

## Describing the relations

The PHP package reads the keys of the relations a model already declares. laravel-rust keeps
the keys of a `#[model]` relation private (see [What laravel-rust is missing](#what-laravel-rust-is-missing)),
so a join describes each relation once more, with the functions that mirror the relation
attributes, from the models' typed columns. The compiler checks that each column belongs to the
right model and that each relation of a path starts where the previous one ends.

```rust,ignore
use laravel::model::{HasMany, model};
use laravel_power_joins::{Intermediate, PowerRelation, belongs_to, belongs_to_many, has_many};

#[model]
pub struct User {
    pub id: i64,
    pub name: String,
    #[has_many]
    pub posts: HasMany<Post>,
}

#[model]
pub struct Post {
    pub id: i64,
    pub user_id: i64,
    pub title: String,
    pub published: bool,
}

/// The joins of the models' relations: one function per relation, in a module of its own so the
/// names don't clash with the relation methods that `#[model]` generates.
pub mod join {
    use super::*;

    pub fn posts() -> PowerRelation<User, Post> {
        has_many(Post::user_id)
    }

    pub fn author() -> PowerRelation<Post, User> {
        belongs_to(Post::user_id)
    }

    pub fn tags() -> PowerRelation<Post, Tag, Intermediate> {
        belongs_to_many("post_tag", "post_id", "tag_id")
    }
}
```

| `#[model]` relation | Join | Joins |
| --- | --- | --- |
| `#[belongs_to]` | `belongs_to(Post::user_id)` | `users.id = posts.user_id` |
| `#[has_one]`, `#[has_many]` | `has_one(Profile::user_id)`, `has_many(Post::user_id)` | `posts.user_id = users.id` |
| `#[morph_one]`, `#[morph_many]` | `morph_many(Comment::commentable_type, Comment::commentable_id)` | `comments.commentable_id = posts.id and comments.commentable_type = 'post'` |
| `#[morph_to]` (one model of it) | `morph_to::<Comment, Post, _, _>(Comment::commentable_type, Comment::commentable_id)` | `posts.id = comments.commentable_id and comments.commentable_type = 'post'` |
| `#[belongs_to_many]` | `belongs_to_many("post_tag", "post_id", "tag_id")` | the join table, then the related table |
| `#[morph_to_many]` | `morph_to_many("taggables", "taggable", "tag_id")` | the join table with its type column, then the related table |
| `#[morphed_by_many]` | `morphed_by_many("taggables", "taggable", "tag_id")` | the join table, then the related table with the type column |
| `#[has_one_through]`, `#[has_many_through]` | `has_many_through::<Country, User, Post, _, _>(User::country_id, Post::user_id)` | the intermediate table, then the related table |

`parent_key(column)` and `related_key(column)` replace the default keys (the PHP relation's
`localKey` / `ownerKey` / `parentKey` / `relatedKey`). Morph names are the models'
`Model::META.morph`, as `#[model(morph = "..")]` sets them.

## Joins

```rust,ignore
use laravel::db::col;
use laravel_power_joins::{JoinClause, PowerJoins};

// joinRelationship('posts.comments'), leftJoinRelationship, rightJoinRelationship
User::query().join_relationship(join::posts().then(join::comments()));
User::query().left_join_relationship(join::posts());
User::query().right_join_relationship(join::posts());

// Extra join conditions: joinRelationship('posts', fn ($join) => $join->where('posts.published', true))
User::query().join_relationship(join::posts().on(|join| {
    let published = join.qualify(Post::published);
    join.filter(published.eq(true))
}));

// Aliases: joinRelationship('posts', fn ($join) => $join->as('p'))
User::query()
    .join_relationship(join::posts().alias("p"))
    .filter(col("p.title").eq("Hello"));
Post::query().join_relationship(join::tags().intermediate_alias("pt").alias("t"));

// joinRelationshipUsingAlias: every table gets a generated alias, such as `power_join_3`
Category::query().join_relationship_using_alias(join::parent());
```

The callback of `on` receives a [`JoinClause`](src/clause.rs), the PHP package's
`PowerJoinClause`: `filter` adds to the `on` clause, `qualify(Post::title)` names a column under
the join's alias or table, `with_trashed` / `only_trashed` keep soft-deleted rows, `left` /
`right` / `inner` change the join type, and `scope` applies a scope. A join table's or intermediate
table's callback goes to `on_intermediate`, and its columns are named with `join.column("featured")`.

### Relation conditions, scopes and soft deletes

```rust,ignore
use laravel_power_joins::Filterable;

/// hasMany(Comment::class)->where('approved', true): joins apply it, unless disabled.
pub fn approved_comments() -> PowerRelation<Post, Comment> {
    has_many(Comment::post_id).constrain(|join| {
        let approved = join.qualify(Comment::approved);
        join.filter(approved.eq(true))
    })
}
Post::query().join_relationship(approved_comments().without_extra_conditions());

/// A model scope works on queries and joins alike: Post::query().scope(published) and
/// join.scope(published), as the PHP package's `$join->published()`.
pub fn published<Q: Filterable<Post>>(query: Q) -> Q {
    let column = query.qualify(Post::published);
    query.filter(column.eq(true))
}
User::query().join_relationship(join::posts().on(|join| join.scope(published)));

/// A soft-deleting model: joins skip its rows whose `deleted_at` isn't NULL.
User::query().join_relationship(join::posts().soft_deletes());
User::query().join_relationship(join::posts().soft_deletes().on(JoinClause::with_trashed));
User::query().join_relationship(join::posts().soft_deletes().on(JoinClause::only_trashed));
Country::query().join_relationship(join::country_posts().intermediate_soft_deletes());
```

A relation already joined with the same condition (keys, morph type, relation conditions,
callbacks and soft deletes), under the same alias, isn't joined again, so
`join_relationship(posts())` followed by `order_by_power_joins(posts(), ...)` joins `posts` once,
as in the PHP package. Another relation over the same table, such as `approved_comments()` after
`comments()`, is joined again and fails as a duplicate table unless one of them has an alias.
Existence queries (`power_join_has` and the rest) always add their own joins, as `powerJoinHas`
does.

### Vector searches

On the databases whose vectors laravel-rust supports, a join condition compares embeddings, given
as numbers or, with laravel-rust's `ai` feature, as a text that it embeds when the query runs:

```rust,ignore
let about_wine = || join::chapters().on(|join| {
    let embedding = join.qualify(Chapter::embedding);
    join.filter(embedding.cosine_distance("Napa Valley wineries").le(0.4))
});
Post::query().join_relationship(about_wine());
```

A join with a text is never taken for one the query already holds, because laravel-rust doesn't
show the text before the query runs. Joining `about_wine()` twice, or ordering by it after joining
it, fails as a duplicate table: give one an alias, or order by the joined column with `order_by`. A
join with an embedding given as numbers is still joined once.

## Querying relationship existence with joins

```rust,ignore
// powerJoinHas('posts'): left join posts, group by users.id, having count(posts.id) >= 1
User::query().power_join_has(join::posts());
User::query().power_join_has(join::posts().then(join::comments()));

// powerJoinHas('posts', '>=', 3)
User::query().power_join_has_count(join::posts(), |count| count.ge(3));

// powerJoinWhereHas('posts', fn ($join) => $join->where('posts.published', true))
User::query().power_join_where_has(join::posts(), |join| join.scope(published));

// powerJoinDoesntHave('posts')
User::query().power_join_doesnt_have(join::posts());
```

## Ordering by related columns and aggregates

```rust,ignore
use laravel::db::Direction;

// orderByPowerJoins('profile.city'), orderByLeftPowerJoins
User::query().order_by_power_joins(join::profile(), UserProfile::city, Direction::Asc);
User::query().order_by_left_power_joins(join::profile(), UserProfile::city, Direction::Asc);

// orderByPowerJoinsCount('comments.id', 'desc'): group by posts.id, order by count(comments.id) desc
Post::query().order_by_power_joins_count(join::comments(), Comment::id, Direction::Desc);
// ..._sum, _avg, _min, _max, and the order_by_left_power_joins_* variants
Post::query().order_by_left_power_joins_sum(join::comments(), Comment::votes, Direction::Desc);
```

## How it works

- Each relation is a list of tables. `then` appends the next relation's tables, so
  `posts().then(comments())` joins `posts` on `users`, then `comments` on `posts`.
- Each table's `on` clause is its key comparison, then the morph type, the relation's own
  conditions (`constrain`), the caller's conditions (`on`) and the soft-delete condition, all in
  the join itself, as the PHP package builds them. An alias renames the table in all of them.
- Model queries still read only the model's columns: laravel-rust selects `users.*` when it reads
  models from a query with joins, as the PHP package sets the select. The SQL that `to_sql`
  shows reads `select *`, but the query that runs reads `users.*`.
- The joins are part of the query, so they run on the query's connection: a related model on
  another connection (`#[model(connection = "..")]`) is joined only if its table is in the same
  database, as in the PHP package.
- `power_join_has` and the aggregate orderings group by the model's key, which PostgreSQL and MySQL
  accept beside `users.*` because the key determines the other columns.
- laravel-rust keeps a query's joins private, so the crate tells whether a query already joins a
  table by compiling the query with `Builder::to_sql` and looking for the whole join, with its bound
  values, in the outer statement, not in a subquery. The SQL text is read with the crate's own
  lexer and the reading is checked against the bindings the framework returns; whenever it can't
  be checked, and for a query built outside the application, where it can't compile, the crate
  joins again.
  Bound values count as the same only when they are: two values of different types that a driver
  happens to send alike, such as a decimal `1` and an integer `1`, count as different, so the
  join is added again and fails as a duplicate. So is a join with a text that laravel-rust hasn't
  embedded yet, for which `to_sql` shows an empty string whatever the text.

## Compared with eloquent-power-joins (PHP)

| Feature | PHP | This crate |
| --- | --- | --- |
| `joinRelationship`, `leftJoinRelationship`, `rightJoinRelationship` | ✓ | ✓ `join_relationship`, `left_join_relationship`, `right_join_relationship` |
| `joinRelation`, `leftJoinRelation`, `rightJoinRelation` (aliases of the above) | ✓ | — (use the `_relationship` names) |
| Relations named by the model's relation methods | ✓ (`'posts.comments'`) | — (described again with `has_many(..)`, `.then(..)`: laravel-rust keeps relation keys private) |
| belongs to, has one, has many, belongs to many, has one/many through | ✓ | ✓ |
| morph one, morph many, morph to many, morphed by many | ✓ | ✓ |
| morph to (`morphable: Post::class`) | ✓ | ✓ `morph_to::<Comment, Post, _, _>(..)` |
| Nested relations | ✓ `'posts.comments'` | ✓ `posts().then(comments())` |
| Join callback, extra conditions | ✓ `fn ($join) => $join->where(..)` | ✓ `.on(\|join\| join.filter(..))` |
| Callbacks per nested relation / pivot table | ✓ (array keyed by relation or table name) | ✓ (`.on` on each relation, `.on_intermediate`) |
| Table aliases | ✓ `$join->as('alias')`, `'posts as p'` | ✓ `.alias("p")`, `.intermediate_alias(..)` |
| `joinRelationshipUsingAlias` (generated aliases) | ✓ (MD5 hashes) | ✓ (`power_join_N`) |
| Relation's own `where` clauses applied to the join | ✓ | ✓ `.constrain(..)` |
| `disableExtraConditions` | ✓ | ✓ `.without_extra_conditions()` |
| Model scopes inside joins | ✓ `$join->published()` | ✓ `join.scope(published)` with a scope generic over `Filterable` |
| Global scopes (`$join->withGlobalScopes()`) | ✓ | — (laravel-rust 0.5 has no global scopes) |
| Soft deletes | ✓ (`SoftDeletes` trait) | ✓ `.soft_deletes()` on the relation (laravel-rust 0.5 has no soft deletes) |
| `withTrashed`, `onlyTrashed` inside joins | ✓ | ✓ `JoinClause::with_trashed`, `JoinClause::only_trashed` |
| Join type inside the callback (`$join->left()`) | ✓ | ✓ `left`, `right`, `inner` |
| Skip a relation already joined | ✓ (by relation name) | ✓ (same whole join condition and alias, read from the compiled SQL; existence queries never skip) |
| `powerJoinHas`, `powerJoinWhereHas`, `powerJoinDoesntHave` | ✓ | ✓ `power_join_has`, `power_join_where_has`, `power_join_doesnt_have` |
| `powerJoinHas` operator and count | ✓ `('posts', '>=', 3)` | ✓ `power_join_has_count(posts(), \|count\| count.ge(3))` |
| `powerJoinHas` with `or` boolean | `$boolean` parameter, unused | — |
| `orderByPowerJoins`, `orderByLeftPowerJoins` | ✓ | ✓ |
| `orderByPowerJoins{Count,Sum,Avg,Min,Max}` and left variants | ✓ | ✓ `order_by_power_joins_{count,sum,avg,min,max}`, `order_by_left_power_joins_*` |
| Aggregate in the select list (`posts_comments_count`) | ✓ (`selectRaw`) | — (model queries have no `select` in laravel-rust; the ordering uses the aggregate directly) |
| `orderByPowerJoins` with a raw expression column | ✓ | — (a typed `Column` of the related model) |
| One-of-many relations (`latestOfMany`) in joins | ✓ | — (no `of_many` relation; filter with `.on(..)`) |
| Main table with an alias (`from('posts as p')`) | ✓ | — (model queries read their own table) |
| `powerJoin`, `leftPowerJoin`, `rightPowerJoin` (plain joins with the model) | ✓ | — (use the query builder's `join`) |
| Typed checks of keys and paths | — | ✓ |

## What laravel-rust is missing

These framework APIs would let the crate join the relations that `#[model]` declares, as the PHP
package does, instead of describing them again:

- **The keys of a relation.** `laravel::model::Relation` (the trait of `User::posts`) exposes the
  relation's `exists` and `count` subqueries, but its keys live in `Definition` and
  `AnyRelation` (`#[doc(hidden)]`, reached through `Relation::__relation`). A public
  `Relation::join_on(parent: &str, alias: Option<&str>) -> (Source, Condition)`, or public
  accessors for the parent column, the related column, the join table (`JoinTable`, hidden) and
  the morph type, would replace this crate's relation functions.
- **Reading a query's joins.** `BuilderInternals` (`filters`) is public in `laravel-rust-database`
  but not exported by `laravel`, and has no `joins`. The crate tells whether a query already
  holds a join from `Builder::to_sql` instead, whose `Sql` doesn't show the texts that wait for
  their embedding.
- **Soft deletes and global scopes.** laravel-rust 0.5 has neither, so the relation marks its model
  as soft-deleting, and scopes are functions over `Filterable`.

## Development

`scripts/check` runs every check a change must pass: formatting, clippy with `-D warnings` (with
each driver), the unit and integration tests (in-memory SQLite), doctests, docs and
`cargo publish --dry-run`. The PostgreSQL and MySQL tests are ignored unless a server is given, as
`tests/postgres.rs` and `tests/mysql.rs` describe. PostgreSQL needs the pgvector extension, for the
vector searches. See [`AGENTS.md`](AGENTS.md) for the
conventions.
