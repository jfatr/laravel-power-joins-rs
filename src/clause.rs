//! The `on` clause of one relation's join, which callbacks and scopes add conditions to.

use std::fmt;
use std::marker::PhantomData;

use laravel::db::{Builder, Condition, Expr, IntoCondition};
use laravel::model::{Column, Model};

use crate::support::{JoinType, Trashed, qualified};

/// The join of one table of a relation, as a callback of
/// [`PowerRelation::on`](crate::PowerRelation::on) receives it: the PHP package's
/// `PowerJoinClause`.
///
/// Conditions added with [`filter`](Self::filter) go into the join's `on` clause. Name the joined
/// table's columns with [`qualify`](Self::qualify), which uses the table's alias when the join has
/// one, as the PHP package rewrites `posts.title` into `alias.title`.
///
/// `N` is the joined model, or `()` for a join table or a through relation's intermediate table.
#[must_use]
pub struct JoinClause<N> {
    pub(crate) table: &'static str,
    pub(crate) qualifier: String,
    pub(crate) alias: Option<String>,
    pub(crate) conditions: Vec<Condition>,
    pub(crate) kind: JoinType,
    pub(crate) trashed: Trashed,
    pub(crate) soft_deletes: bool,
    marker: PhantomData<fn() -> N>,
}

impl<N> JoinClause<N> {
    pub(crate) fn new(
        table: &'static str,
        alias: Option<String>,
        kind: JoinType,
        soft_deletes: bool,
    ) -> Self {
        Self {
            table,
            qualifier: alias.clone().unwrap_or_else(|| table.to_owned()),
            alias,
            conditions: Vec::new(),
            kind,
            trashed: Trashed::Without,
            soft_deletes,
            marker: PhantomData,
        }
    }

    /// This clause as the clause of another model, so callbacks of both types can run on it.
    pub(crate) fn retyped<R>(self) -> JoinClause<R> {
        JoinClause {
            table: self.table,
            qualifier: self.qualifier,
            alias: self.alias,
            conditions: self.conditions,
            kind: self.kind,
            trashed: self.trashed,
            soft_deletes: self.soft_deletes,
            marker: PhantomData,
        }
    }

    /// Adds `condition` to the join's `on` clause, as the PHP package's `$join->where(...)`.
    /// Passing `None` adds nothing.
    pub fn filter(mut self, condition: impl IntoCondition) -> Self {
        self.conditions.extend(condition.into_condition());
        self
    }

    /// The column `name` of the joined table, qualified with its alias or name, such as
    /// `p.title`. Use it for a join table's columns, which have no [`Column`].
    #[must_use]
    pub fn column(&self, name: &str) -> Expr {
        qualified(&self.qualifier, name)
    }

    /// The joined table's name, such as `posts`.
    #[must_use]
    pub fn table(&self) -> &'static str {
        self.table
    }

    /// The joined table's alias, if the join has one.
    #[must_use]
    pub fn alias(&self) -> Option<&str> {
        self.alias.as_deref()
    }

    /// The name that qualifies the joined table's columns: its alias, or else its name.
    #[must_use]
    pub fn qualifier(&self) -> &str {
        &self.qualifier
    }

    /// Keeps the soft-deleted rows of the joined table too, as the PHP package's
    /// `$join->withTrashed()`. Does nothing for a table without a soft-delete column.
    pub fn with_trashed(mut self) -> Self {
        self.trashed = Trashed::With;
        self
    }

    /// Keeps only the soft-deleted rows of the joined table, as the PHP package's
    /// `$join->onlyTrashed()`. Does nothing for a table without a soft-delete column.
    pub fn only_trashed(mut self) -> Self {
        if self.soft_deletes {
            self.trashed = Trashed::Only;
        }
        self
    }

    /// Turns this join into an `inner join`, as the PHP package's `$join->inner()`.
    pub fn inner(mut self) -> Self {
        self.kind = JoinType::Inner;
        self
    }

    /// Turns this join into a `left join`, as the PHP package's `$join->left()`.
    pub fn left(mut self) -> Self {
        self.kind = JoinType::Left;
        self
    }

    /// Turns this join into a `right join`, as the PHP package's `$join->right()`.
    pub fn right(mut self) -> Self {
        self.kind = JoinType::Right;
        self
    }

    /// Applies `scope` to this join, such as a model scope written for [`Filterable`]:
    /// `join.scope(published)`, as the PHP package's `$join->published()`.
    pub fn scope(self, scope: impl FnOnce(Self) -> Self) -> Self {
        scope(self)
    }
}

impl<N: Model> JoinClause<N> {
    /// `column` of the joined model, qualified with the join's alias or table, such as
    /// `p.title` for `Post::title` under the alias `p`.
    #[must_use]
    pub fn qualify<T>(&self, column: Column<N, T>) -> Expr {
        qualified(&self.qualifier, column.name())
    }
}

impl<N> fmt::Debug for JoinClause<N> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("JoinClause")
            .field("table", &self.table)
            .field("alias", &self.alias)
            .field("kind", &self.kind)
            .field("conditions", &self.conditions.len())
            .finish_non_exhaustive()
    }
}

/// What a model scope filters: a model query, or the join of the model's table.
///
/// laravel-rust has no scope methods on models. Write a scope as a function generic over this
/// trait, and it works on both, as a PHP model scope works on a query and, with this package,
/// inside a join:
///
/// ```
/// use laravel::model::model;
/// use laravel_power_joins::Filterable;
///
/// #[model]
/// pub struct Post {
///     pub id: i64,
///     pub published: bool,
/// }
///
/// /// The PHP model's `scopePublished`.
/// pub fn published<Q: Filterable<Post>>(query: Q) -> Q {
///     let column = query.qualify(Post::published);
///     query.filter(column.eq(true))
/// }
///
/// let posts = Post::query().scope(published);
/// ```
pub trait Filterable<N: Model>: Sized {
    /// `column`, qualified with the table or the alias it reads under.
    fn qualify<T>(&self, column: Column<N, T>) -> Expr;

    /// Keeps the rows that meet `condition`.
    #[must_use]
    fn filter(self, condition: impl IntoCondition) -> Self;
}

impl<N: Model> Filterable<N> for Builder<N> {
    fn qualify<T>(&self, column: Column<N, T>) -> Expr {
        qualified(N::META.table, column.name())
    }

    fn filter(self, condition: impl IntoCondition) -> Self {
        Builder::filter(self, condition)
    }
}

impl<N: Model> Filterable<N> for JoinClause<N> {
    fn qualify<T>(&self, column: Column<N, T>) -> Expr {
        JoinClause::qualify(self, column)
    }

    fn filter(self, condition: impl IntoCondition) -> Self {
        JoinClause::filter(self, condition)
    }
}
