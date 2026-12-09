//! The relations a query joins: which tables, on which keys.

use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use laravel::model::{Column, Model};

use crate::clause::JoinClause;
use crate::support::Table;

/// A callback that adds conditions to one table's join.
pub(crate) type Callback = Arc<dyn Fn(JoinClause<()>) -> JoinClause<()> + Send + Sync>;

/// One table that a relation joins, and how it matches the table before it.
#[derive(Clone)]
pub(crate) struct Step {
    pub(crate) table: Table,
    /// The column of this table that the join compares.
    pub(crate) own_key: String,
    /// The column of the table before this one that the join compares.
    pub(crate) previous_key: String,
    /// A type column of this table and the morph name it must hold.
    pub(crate) own_morph: Option<(String, &'static str)>,
    /// A type column of the table before this one and the morph name it must hold.
    pub(crate) previous_morph: Option<(String, &'static str)>,
    /// The key of the model this table holds, or `None` for a join table.
    pub(crate) key: Option<&'static str>,
    /// The relation's own conditions, which `without_extra_conditions` skips.
    pub(crate) constraints: Vec<Callback>,
    /// The caller's callbacks for this join.
    pub(crate) callbacks: Vec<Callback>,
    /// Whether the join skips the relation's own conditions and soft deletes.
    pub(crate) plain: bool,
}

impl Step {
    fn new(
        table: &'static str,
        own_key: impl Into<String>,
        previous_key: impl Into<String>,
        key: Option<&'static str>,
    ) -> Self {
        Self {
            table: Table::new(table),
            own_key: own_key.into(),
            previous_key: previous_key.into(),
            own_morph: None,
            previous_morph: None,
            key,
            constraints: Vec::new(),
            callbacks: Vec::new(),
            plain: false,
        }
    }
}

impl fmt::Debug for Step {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Step")
            .field("table", &self.table)
            .field("own_key", &self.own_key)
            .field("previous_key", &self.previous_key)
            .field("own_morph", &self.own_morph)
            .field("previous_morph", &self.previous_morph)
            .field("constraints", &self.constraints.len())
            .field("callbacks", &self.callbacks.len())
            .field("plain", &self.plain)
            .finish_non_exhaustive()
    }
}

/// Marks a relation that joins the related table directly: `belongs_to`, `has_one`, `has_many`,
/// `morph_one`, `morph_many` and `morph_to`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Direct;

/// Marks a relation that joins an intermediate table before the related table:
/// `belongs_to_many`, `morph_to_many`, `morphed_by_many`, `has_one_through` and
/// `has_many_through`. Its intermediate table takes an alias, callbacks and soft deletes of its
/// own.
#[derive(Clone, Copy, Debug, Default)]
pub struct Intermediate;

/// A relation from `P` to `N` that a query joins, or a path of relations, such as
/// `posts().then(comments())` for the PHP package's `'posts.comments'`.
///
/// laravel-rust 0.3 keeps the keys of a `#[model]` relation private, so a power join describes
/// the relation again from the models' columns, with the functions of this crate that mirror the
/// relation attributes: [`belongs_to`], [`has_many`], [`belongs_to_many`],
/// [`has_many_through`], [`morph_many`], [`morph_to`] and the others. The compiler checks that
/// each column belongs to the right model, and that each relation of a path starts at the model
/// where the previous one ends.
///
/// The settings ([`alias`](Self::alias), [`on`](Self::on), [`soft_deletes`](Self::soft_deletes),
/// ...) apply to the relation's related table, the last table of a path. Set them on each
/// relation before [`then`](Self::then).
#[must_use]
pub struct PowerRelation<P, N, S = Direct> {
    pub(crate) steps: Vec<Step>,
    /// The index of the first table of the last relation of the path.
    pub(crate) last: usize,
    marker: PhantomData<fn(&P, S) -> N>,
}

impl<P, N, S> Clone for PowerRelation<P, N, S> {
    fn clone(&self) -> Self {
        Self {
            steps: self.steps.clone(),
            last: self.last,
            marker: PhantomData,
        }
    }
}

impl<P, N, S> fmt::Debug for PowerRelation<P, N, S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PowerRelation")
            .field("steps", &self.steps)
            .field("last", &self.last)
            .finish()
    }
}

impl<P, N, S> PowerRelation<P, N, S> {
    fn of(steps: Vec<Step>) -> Self {
        Self {
            steps,
            last: 0,
            marker: PhantomData,
        }
    }

    fn related(&mut self) -> &mut Step {
        self.steps
            .last_mut()
            .unwrap_or_else(|| unreachable!("every relation joins a table"))
    }

    /// Continues the path with `next`, a relation of `N`: the PHP package's nested relations,
    /// such as `'posts.comments'`.
    pub fn then<R, T>(mut self, next: PowerRelation<N, R, T>) -> PowerRelation<P, R, T> {
        let last = self.steps.len() + next.last;
        self.steps.extend(next.steps);
        PowerRelation {
            steps: self.steps,
            last,
            marker: PhantomData,
        }
    }

    /// Joins the related table under `alias`, as the PHP package's `$join->as('alias')`.
    ///
    /// Give an alias when a query joins the same table twice, such as a post's author and its
    /// last editor. Conditions name the aliased columns with [`JoinClause::qualify`].
    pub fn alias(mut self, alias: impl Into<String>) -> Self {
        self.related().table.alias = Some(alias.into());
        self
    }

    /// Runs `callback` on the related table's join, to add conditions to its `on` clause, apply
    /// a scope, change the join type or keep trashed rows, as the PHP package's join callback.
    ///
    /// ```
    /// # use laravel::model::model;
    /// # #[model] pub struct User { pub id: i64 }
    /// # #[model] pub struct Post { pub id: i64, pub user_id: i64, pub published: bool }
    /// use laravel_power_joins::{PowerJoins, has_many};
    ///
    /// let users = User::query().join_relationship(
    ///     has_many::<User, Post, _>(Post::user_id).on(|join| {
    ///         let published = join.qualify(Post::published);
    ///         join.filter(published.eq(true))
    ///     }),
    /// );
    /// ```
    pub fn on(
        mut self,
        callback: impl Fn(JoinClause<N>) -> JoinClause<N> + Send + Sync + 'static,
    ) -> Self {
        self.related()
            .callbacks
            .push(Arc::new(move |join| callback(join.retyped()).retyped()));
        self
    }

    /// Adds conditions that belong to the relation itself, as the PHP package applies the `where`
    /// clauses of a relation's definition, such as `hasMany(Post::class)->where('published', true)`,
    /// to its joins. [`without_extra_conditions`](Self::without_extra_conditions) skips them.
    pub fn constrain(
        mut self,
        constraint: impl Fn(JoinClause<N>) -> JoinClause<N> + Send + Sync + 'static,
    ) -> Self {
        self.related()
            .constraints
            .push(Arc::new(move |join| constraint(join.retyped()).retyped()));
        self
    }

    /// Marks the related model as soft-deleting, with its rows deleted when `deleted_at` isn't
    /// NULL, as the PHP package does for a model with Laravel's `SoftDeletes` trait.
    ///
    /// Joins then skip soft-deleted rows, unless the join callback calls
    /// [`JoinClause::with_trashed`] or [`JoinClause::only_trashed`].
    pub fn soft_deletes(self) -> Self {
        self.soft_deletes_column("deleted_at")
    }

    /// [`soft_deletes`](Self::soft_deletes) with another column than `deleted_at`, as Laravel's
    /// `DELETED_AT` constant.
    pub fn soft_deletes_column(mut self, column: impl Into<String>) -> Self {
        self.related().table.deleted_at = Some(column.into());
        self
    }

    /// Joins without the relation's own conditions ([`constrain`](Self::constrain)) and soft
    /// deletes, on every table of the path so far, as the PHP package's
    /// `disableExtraConditions: true`.
    pub fn without_extra_conditions(mut self) -> Self {
        for step in &mut self.steps {
            step.plain = true;
        }
        self
    }
}

impl<P: Model, N, S> PowerRelation<P, N, S> {
    /// Compares `column` of `P`, instead of its default, with the first joined table: the
    /// PHP relation's `localKey`, `parentKey` or, for `belongs_to`, `foreignKey`.
    pub fn parent_key<T>(mut self, column: Column<P, T>) -> Self {
        column.name().clone_into(&mut self.steps[0].previous_key);
        self
    }
}

impl<P, N: Model, S> PowerRelation<P, N, S> {
    /// Compares `column` of `N`, instead of its default, with the table before it: the PHP
    /// relation's `ownerKey`, `relatedKey` or `secondKey`.
    pub fn related_key<T>(mut self, column: Column<N, T>) -> Self {
        column.name().clone_into(&mut self.related().own_key);
        self
    }
}

impl<P, N> PowerRelation<P, N, Intermediate> {
    fn intermediate(&mut self) -> &mut Step {
        &mut self.steps[self.last]
    }

    /// Joins the join table or intermediate table under `alias`, as the PHP package's alias for
    /// the pivot table or the through parent.
    pub fn intermediate_alias(mut self, alias: impl Into<String>) -> Self {
        self.intermediate().table.alias = Some(alias.into());
        self
    }

    /// Runs `callback` on the join table's or intermediate table's join, as the PHP package's
    /// callback keyed by the pivot or through table's name.
    pub fn on_intermediate(
        mut self,
        callback: impl Fn(JoinClause<()>) -> JoinClause<()> + Send + Sync + 'static,
    ) -> Self {
        self.intermediate().callbacks.push(Arc::new(callback));
        self
    }

    /// Marks the intermediate model of a through relation as soft-deleting, like
    /// [`soft_deletes`](Self::soft_deletes).
    pub fn intermediate_soft_deletes(self) -> Self {
        self.intermediate_soft_deletes_column("deleted_at")
    }

    /// [`intermediate_soft_deletes`](Self::intermediate_soft_deletes) with another column than
    /// `deleted_at`.
    pub fn intermediate_soft_deletes_column(mut self, column: impl Into<String>) -> Self {
        self.intermediate().table.deleted_at = Some(column.into());
        self
    }
}

/// The `#[belongs_to]` relation from `P` to `N`, where `P`'s `foreign_key` holds `N`'s key:
/// `belongs_to::<Post, User, _>(Post::user_id)`.
///
/// [`related_key`](PowerRelation::related_key) compares another column of `N` than its key, as
/// the PHP relation's `ownerKey`.
pub fn belongs_to<P: Model, N: Model, T>(foreign_key: Column<P, T>) -> PowerRelation<P, N> {
    let key = N::META.key.name();
    PowerRelation::of(vec![Step::new(
        N::META.table,
        key,
        foreign_key.name(),
        Some(key),
    )])
}

/// The `#[has_one]` relation from `P` to `N`, where `N`'s `foreign_key` holds `P`'s key:
/// `has_one::<User, Profile, _>(Profile::user_id)`. It joins as [`has_many`] does.
pub fn has_one<P: Model, N: Model, T>(foreign_key: Column<N, T>) -> PowerRelation<P, N> {
    has_many(foreign_key)
}

/// The `#[has_many]` relation from `P` to `N`, where `N`'s `foreign_key` holds `P`'s key:
/// `has_many::<User, Post, _>(Post::user_id)`.
///
/// [`parent_key`](PowerRelation::parent_key) compares another column of `P` than its key, as
/// the PHP relation's `localKey`.
pub fn has_many<P: Model, N: Model, T>(foreign_key: Column<N, T>) -> PowerRelation<P, N> {
    PowerRelation::of(vec![Step::new(
        N::META.table,
        foreign_key.name(),
        P::META.key.name(),
        Some(N::META.key.name()),
    )])
}

/// The `#[morph_one]` relation from `P` to `N`, whose `type_column` holds `P`'s morph name and
/// `id_column` its key: `morph_one::<Post, Image, _, _>(Image::imageable_type, Image::imageable_id)`.
/// It joins as [`morph_many`] does.
pub fn morph_one<P: Model, N: Model, T, K>(
    type_column: Column<N, T>,
    id_column: Column<N, K>,
) -> PowerRelation<P, N> {
    morph_many(type_column, id_column)
}

/// The `#[morph_many]` relation from `P` to `N`, whose `type_column` holds `P`'s morph name and
/// `id_column` its key: `morph_many::<Post, Comment, _, _>(Comment::commentable_type,
/// Comment::commentable_id)`.
pub fn morph_many<P: Model, N: Model, T, K>(
    type_column: Column<N, T>,
    id_column: Column<N, K>,
) -> PowerRelation<P, N> {
    let mut step = Step::new(
        N::META.table,
        id_column.name(),
        P::META.key.name(),
        Some(N::META.key.name()),
    );
    step.own_morph = Some((type_column.name().to_owned(), P::META.morph));
    PowerRelation::of(vec![step])
}

/// The `#[morph_to]` relation from `P` to one of the models it may hold, `N`: the PHP package's
/// `joinRelationship('commentable', morphable: Post::class)`. `P`'s `type_column` holds the
/// morph name and `id_column` the key:
/// `morph_to::<Comment, Post, _, _>(Comment::commentable_type, Comment::commentable_id)`.
///
/// The join keeps only the rows whose type column holds `N`'s morph name.
pub fn morph_to<P: Model, N: Model, T, K>(
    type_column: Column<P, T>,
    id_column: Column<P, K>,
) -> PowerRelation<P, N> {
    let key = N::META.key.name();
    let mut step = Step::new(N::META.table, key, id_column.name(), Some(key));
    step.previous_morph = Some((type_column.name().to_owned(), N::META.morph));
    PowerRelation::of(vec![step])
}

/// The `#[belongs_to_many]` relation from `P` to `N` through the join table `table`, whose
/// `foreign_pivot_key` holds `P`'s key and `related_pivot_key` `N`'s key:
/// `belongs_to_many::<Post, Tag>("post_tag", "post_id", "tag_id")`.
pub fn belongs_to_many<P: Model, N: Model>(
    table: &'static str,
    foreign_pivot_key: &'static str,
    related_pivot_key: &'static str,
) -> PowerRelation<P, N, Intermediate> {
    let key = N::META.key.name();
    PowerRelation::of(vec![
        Step::new(table, foreign_pivot_key, P::META.key.name(), None),
        Step::new(N::META.table, key, related_pivot_key, Some(key)),
    ])
}

/// The `#[morph_to_many]` relation from `P` to `N` through the join table `table`, whose
/// `{name}_type` and `{name}_id` columns hold `P`'s morph name and key, and whose
/// `related_pivot_key` holds `N`'s key: `morph_to_many::<Post, Tag>("taggables", "taggable",
/// "tag_id")`.
pub fn morph_to_many<P: Model, N: Model>(
    table: &'static str,
    name: &str,
    related_pivot_key: &'static str,
) -> PowerRelation<P, N, Intermediate> {
    let key = N::META.key.name();
    let mut pivot = Step::new(table, format!("{name}_id"), P::META.key.name(), None);
    pivot.own_morph = Some((format!("{name}_type"), P::META.morph));
    PowerRelation::of(vec![
        pivot,
        Step::new(N::META.table, key, related_pivot_key, Some(key)),
    ])
}

/// The `#[morphed_by_many]` relation from `P` to `N` through the join table `table`, whose
/// `foreign_pivot_key` holds `P`'s key, and whose `{name}_type` and `{name}_id` columns hold
/// `N`'s morph name and key: `morphed_by_many::<Tag, Post>("taggables", "taggable", "tag_id")`.
pub fn morphed_by_many<P: Model, N: Model>(
    table: &'static str,
    name: &str,
    foreign_pivot_key: &'static str,
) -> PowerRelation<P, N, Intermediate> {
    let key = N::META.key.name();
    let mut related = Step::new(N::META.table, key, format!("{name}_id"), Some(key));
    related.previous_morph = Some((format!("{name}_type"), N::META.morph));
    PowerRelation::of(vec![
        Step::new(table, foreign_pivot_key, P::META.key.name(), None),
        related,
    ])
}

/// The `#[has_one_through]` relation from `P` to `N` through `I`. It joins as
/// [`has_many_through`] does.
pub fn has_one_through<P: Model, I: Model, N: Model, T, U>(
    first_key: Column<I, T>,
    second_key: Column<N, U>,
) -> PowerRelation<P, N, Intermediate> {
    has_many_through(first_key, second_key)
}

/// The `#[has_many_through]` relation from `P` to `N` through `I`, where `I`'s `first_key` holds
/// `P`'s key and `N`'s `second_key` holds `I`'s key:
/// `has_many_through::<Country, User, Post, _, _>(User::country_id, Post::user_id)`.
pub fn has_many_through<P: Model, I: Model, N: Model, T, U>(
    first_key: Column<I, T>,
    second_key: Column<N, U>,
) -> PowerRelation<P, N, Intermediate> {
    PowerRelation::of(vec![
        Step::new(
            I::META.table,
            first_key.name(),
            P::META.key.name(),
            Some(I::META.key.name()),
        ),
        Step::new(
            N::META.table,
            second_key.name(),
            I::META.key.name(),
            Some(N::META.key.name()),
        ),
    ])
}
