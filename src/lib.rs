//! Joins through relations for [laravel-rust](https://docs.rs/laravel-rust) model queries, ported
//! from [`kirschbaum-development/eloquent-power-joins`](https://github.com/kirschbaum-development/eloquent-power-joins).
//!
//! Instead of writing the joins by hand:
//!
//! ```sql
//! select users.* from users
//! inner join posts on posts.user_id = users.id
//! inner join comments on comments.post_id = posts.id
//! ```
//!
//! name the relations:
//!
//! ```no_run
//! use laravel::db::Direction;
//! use laravel::model::{HasMany, model};
//! use laravel_power_joins::{PowerJoins, PowerRelation, has_many};
//!
//! #[model]
//! pub struct User {
//!     pub id: i64,
//!     pub name: String,
//!     #[has_many]
//!     pub posts: HasMany<Post>,
//! }
//!
//! #[model]
//! pub struct Post {
//!     pub id: i64,
//!     pub user_id: i64,
//!     pub title: String,
//!     #[has_many]
//!     pub comments: HasMany<Comment>,
//! }
//!
//! #[model]
//! pub struct Comment {
//!     pub id: i64,
//!     pub post_id: i64,
//!     pub votes: i64,
//! }
//!
//! /// The joins of the models' relations.
//! mod join {
//!     use super::*;
//!
//!     pub fn posts() -> PowerRelation<User, Post> {
//!         has_many(Post::user_id)
//!     }
//!
//!     pub fn comments() -> PowerRelation<Post, Comment> {
//!         has_many(Comment::post_id)
//!     }
//! }
//!
//! # async fn example() -> laravel::Result<()> {
//! // User::joinRelationship('posts.comments')
//! let users = User::query()
//!     .join_relationship(join::posts().then(join::comments()))
//!     .get()
//!     .await?;
//!
//! // User::powerJoinHas('posts')
//! let authors = User::query().power_join_has(join::posts()).get().await?;
//!
//! // Post::orderByPowerJoinsSum('comments.votes', 'desc')
//! let popular = Post::query()
//!     .order_by_power_joins_sum(join::comments(), Comment::votes, Direction::Desc)
//!     .get()
//!     .await?;
//! # Ok(()) }
//! # fn main() {}
//! ```
//!
//! laravel-rust 0.2 keeps the keys of a `#[model]` relation private, so the joins describe each
//! relation again with the functions that mirror the relation attributes ([`belongs_to`],
//! [`has_many`], [`belongs_to_many`], [`has_many_through`], [`morph_many`], [`morph_to`], ...),
//! from the models' typed columns.

mod clause;
mod joins;
mod relation;
mod support;

pub use crate::clause::{Filterable, JoinClause};
pub use crate::joins::PowerJoins;
pub use crate::relation::{
    Direct, Intermediate, PowerRelation, belongs_to, belongs_to_many, has_many, has_many_through,
    has_one, has_one_through, morph_many, morph_one, morph_to, morph_to_many, morphed_by_many,
};
pub use crate::support::JoinType;
