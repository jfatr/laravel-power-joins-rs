//! The query methods: joins, existence through joins, and orderings through joins.

use laravel::db::{Builder, Condition, Direction, Expr, all};
use laravel::model::{Column, Model};

use crate::clause::JoinClause;
use crate::relation::{PowerRelation, Step};
use crate::support::{
    JoinType, already_joined, push_join, qualified, soft_delete_condition, unique_alias,
};

/// How a path of relations is joined.
#[derive(Clone, Copy, Debug)]
struct Plan {
    kind: JoinType,
    /// Whether tables without an alias of their own get a generated one.
    use_alias: bool,
    /// Whether a table the query already joins with the same condition isn't joined again, as
    /// the PHP package's `joinRelationship` and orderings skip a relation they joined before.
    /// Existence queries never reuse a join: their count needs their own left join.
    reuse: bool,
}

/// The last table that a path joined.
struct Joined {
    qualifier: String,
    key: Option<&'static str>,
}

/// Joins every table of `steps` to `query`, which reads `M`'s table, and returns the query with
/// the last table's qualifier and key.
fn join_path<M: Model>(mut query: Builder<M>, steps: &[Step], plan: Plan) -> (Builder<M>, Joined) {
    let mut joined = Joined {
        qualifier: M::META.table.to_owned(),
        key: Some(M::META.key.name()),
    };
    for step in steps {
        let mut table = step.table.clone();
        if table.alias.is_none() && plan.use_alias {
            table.alias = Some(unique_alias());
        }
        let qualifier = table.qualifier().to_owned();
        let keys = qualified(&qualifier, &step.own_key)
            .eq(qualified(&joined.qualifier, &step.previous_key));
        let source = table.source();

        let mut join = JoinClause::<()>::new(
            table.name,
            table.alias,
            plan.kind,
            table.deleted_at.is_some(),
        );
        join = join.filter(keys);
        if let Some((column, morph)) = &step.own_morph {
            join = join.filter(qualified(&qualifier, column).eq(*morph));
        }
        if let Some((column, morph)) = &step.previous_morph {
            join = join.filter(qualified(&joined.qualifier, column).eq(*morph));
        }
        if !step.plain {
            for constraint in &step.constraints {
                join = constraint(join);
            }
        }
        for callback in &step.callbacks {
            join = callback(join);
        }
        if !step.plain
            && let Some(deleted_at) = &table.deleted_at
        {
            let trashed = soft_delete_condition(&qualifier, deleted_at, join.trashed);
            join = join.filter(trashed);
        }

        let on = all(join.conditions);
        if !(plan.reuse && already_joined(&query, &source, &on)) {
            query = push_join(query, join.kind, source, on);
        }
        joined = Joined {
            qualifier,
            key: step.key,
        };
    }
    (query, joined)
}

/// An aggregate that [`PowerJoins`] orders by.
#[derive(Clone, Copy, Debug)]
enum Aggregate {
    Count,
    Sum,
    Avg,
    Min,
    Max,
}

impl Aggregate {
    fn of(self, column: Expr) -> Expr {
        match self {
            Self::Count => column.count(),
            Self::Sum => column.sum(),
            Self::Avg => column.avg(),
            Self::Min => column.min(),
            Self::Max => column.max(),
        }
    }
}

/// The qualified key of `M`, which queries that aggregate over joined rows group by.
fn model_key<M: Model>() -> Expr {
    qualified(M::META.table, M::META.key.name())
}

/// Joins, existence queries and orderings through relations, on model queries: the PHP
/// package's `joinRelationship`, `powerJoinHas` and `orderByPowerJoins` families.
///
/// Every method takes a [`PowerRelation`] that starts at the query's model, or a path of them
/// built with [`PowerRelation::then`].
///
/// The model query still reads only the model's columns, as the PHP package selects `users.*`:
/// the joined tables serve the conditions, the orderings and the groups.
pub trait PowerJoins<M: Model>: Sized {
    /// Joins `relation` with `inner join`s, as the PHP package's `joinRelationship`.
    ///
    /// A table that the query already joins with the same condition (keys, morph type, relation
    /// conditions, callbacks and soft deletes), under the same alias, isn't joined again, as the
    /// PHP package skips a relation it already joined. The joins and orderings skip it; another
    /// relation over the same table needs an alias, or the duplicate join fails. So does a
    /// condition with a text that laravel-rust embeds when the query runs
    /// (`cosine_distance("..")`): it can't be compared before, so it is always joined again.
    #[must_use]
    fn join_relationship<N, S>(self, relation: PowerRelation<M, N, S>) -> Self;

    /// Joins `relation` with `left join`s, as the PHP package's `leftJoinRelationship`.
    #[must_use]
    fn left_join_relationship<N, S>(self, relation: PowerRelation<M, N, S>) -> Self;

    /// Joins `relation` with `right join`s, as the PHP package's `rightJoinRelationship`.
    #[must_use]
    fn right_join_relationship<N, S>(self, relation: PowerRelation<M, N, S>) -> Self;

    /// Joins `relation` with `inner join`s, giving every table without an alias of its own a
    /// generated one, as the PHP package's `joinRelationshipUsingAlias`. Use it to join a table
    /// that the query already reads, such as a model's parent of the same model.
    #[must_use]
    fn join_relationship_using_alias<N, S>(self, relation: PowerRelation<M, N, S>) -> Self;

    /// [`join_relationship_using_alias`](Self::join_relationship_using_alias) with `left join`s,
    /// as the PHP package's `leftJoinRelationshipUsingAlias`.
    #[must_use]
    fn left_join_relationship_using_alias<N, S>(self, relation: PowerRelation<M, N, S>) -> Self;

    /// [`join_relationship_using_alias`](Self::join_relationship_using_alias) with `right join`s,
    /// as the PHP package's `rightJoinRelationshipUsingAlias`.
    #[must_use]
    fn right_join_relationship_using_alias<N, S>(self, relation: PowerRelation<M, N, S>) -> Self;

    /// Keeps the models with at least one related row of `relation`, with `left join`s, a group by
    /// the model's key and `having count(related key) >= 1`, as the PHP package's `powerJoinHas`.
    ///
    /// The conditions of the relation's callbacks ([`PowerRelation::on`]) go into the joins.
    /// Existence queries always add their own joins, as the PHP package's `powerJoinHas`: after
    /// a join of the same relation, give one of them an alias ([`PowerRelation::alias`]).
    #[must_use]
    fn power_join_has<N: Model, S>(self, relation: PowerRelation<M, N, S>) -> Self;

    /// Keeps the models whose number of related rows meets `count`, such as `|count| count.ge(3)`,
    /// as the PHP package's `powerJoinHas($relation, '>=', 3)`.
    #[must_use]
    fn power_join_has_count<N: Model, S>(
        self,
        relation: PowerRelation<M, N, S>,
        count: impl FnOnce(Expr) -> Condition,
    ) -> Self;

    /// Keeps the models with at least one related row that `callback`'s join conditions accept,
    /// as the PHP package's `powerJoinWhereHas`.
    #[must_use]
    fn power_join_where_has<N: Model, S>(
        self,
        relation: PowerRelation<M, N, S>,
        callback: impl Fn(JoinClause<N>) -> JoinClause<N> + Send + Sync + 'static,
    ) -> Self;

    /// Keeps the models without related rows, as the PHP package's `powerJoinDoesntHave`.
    #[must_use]
    fn power_join_doesnt_have<N: Model, S>(self, relation: PowerRelation<M, N, S>) -> Self;

    /// Joins `relation` with `inner join`s and orders by `column` of its related table, as the
    /// PHP package's `orderByPowerJoins('profile.city')`.
    #[must_use]
    fn order_by_power_joins<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self;

    /// [`order_by_power_joins`](Self::order_by_power_joins) with `left join`s, which keeps the
    /// models without related rows, as the PHP package's `orderByLeftPowerJoins`.
    #[must_use]
    fn order_by_left_power_joins<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self;

    /// Orders by the number of related rows with a value in `column`, grouped by the model's key,
    /// as the PHP package's `orderByPowerJoinsCount('comments.id')`.
    #[must_use]
    fn order_by_power_joins_count<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self;

    /// [`order_by_power_joins_count`](Self::order_by_power_joins_count) with `left join`s, as the
    /// PHP package's `orderByLeftPowerJoinsCount`.
    #[must_use]
    fn order_by_left_power_joins_count<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self;

    /// Orders by the sum of `column` over the related rows, as the PHP package's
    /// `orderByPowerJoinsSum`.
    #[must_use]
    fn order_by_power_joins_sum<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self;

    /// [`order_by_power_joins_sum`](Self::order_by_power_joins_sum) with `left join`s, as the
    /// PHP package's `orderByLeftPowerJoinsSum`.
    #[must_use]
    fn order_by_left_power_joins_sum<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self;

    /// Orders by the average of `column` over the related rows, as the PHP package's
    /// `orderByPowerJoinsAvg`.
    #[must_use]
    fn order_by_power_joins_avg<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self;

    /// [`order_by_power_joins_avg`](Self::order_by_power_joins_avg) with `left join`s, as the
    /// PHP package's `orderByLeftPowerJoinsAvg`.
    #[must_use]
    fn order_by_left_power_joins_avg<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self;

    /// Orders by the smallest `column` of the related rows, as the PHP package's
    /// `orderByPowerJoinsMin`.
    #[must_use]
    fn order_by_power_joins_min<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self;

    /// [`order_by_power_joins_min`](Self::order_by_power_joins_min) with `left join`s, as the
    /// PHP package's `orderByLeftPowerJoinsMin`.
    #[must_use]
    fn order_by_left_power_joins_min<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self;

    /// Orders by the largest `column` of the related rows, as the PHP package's
    /// `orderByPowerJoinsMax`.
    #[must_use]
    fn order_by_power_joins_max<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self;

    /// [`order_by_power_joins_max`](Self::order_by_power_joins_max) with `left join`s, as the
    /// PHP package's `orderByLeftPowerJoinsMax`.
    #[must_use]
    fn order_by_left_power_joins_max<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self;
}

/// `query` joined to `relation` with `kind`, ordered by `column` of the related table, or by
/// `aggregate` of it grouped by the model's key.
fn order_by<M: Model, N, S, T>(
    query: Builder<M>,
    relation: &PowerRelation<M, N, S>,
    column: Column<N, T>,
    direction: Direction,
    kind: JoinType,
    aggregate: Option<Aggregate>,
) -> Builder<M> {
    let plan = Plan {
        kind,
        use_alias: false,
        reuse: true,
    };
    let (query, joined) = join_path(query, &relation.steps, plan);
    let column = qualified(&joined.qualifier, column.name());
    match aggregate {
        Some(aggregate) => query
            .group_by([model_key::<M>()])
            .order_by(aggregate.of(column).order(direction)),
        None => query.order_by(column.order(direction)),
    }
}

/// `query` with the models whose number of related rows of `relation` meets `count`.
fn has<M: Model, N, S>(
    query: Builder<M>,
    relation: &PowerRelation<M, N, S>,
    count: impl FnOnce(Expr) -> Condition,
) -> Builder<M> {
    let plan = Plan {
        kind: JoinType::Left,
        use_alias: false,
        reuse: false,
    };
    let (query, joined) = join_path(query, &relation.steps, plan);
    let key = joined
        .key
        .unwrap_or_else(|| unreachable!("a relation's last table is a model's, which has a key"));
    query
        .group_by([model_key::<M>()])
        .having(count(qualified(&joined.qualifier, key).count()))
}

impl<M: Model> PowerJoins<M> for Builder<M> {
    fn join_relationship<N, S>(self, relation: PowerRelation<M, N, S>) -> Self {
        let plan = Plan {
            kind: JoinType::Inner,
            use_alias: false,
            reuse: true,
        };
        join_path(self, &relation.steps, plan).0
    }

    fn left_join_relationship<N, S>(self, relation: PowerRelation<M, N, S>) -> Self {
        let plan = Plan {
            kind: JoinType::Left,
            use_alias: false,
            reuse: true,
        };
        join_path(self, &relation.steps, plan).0
    }

    fn right_join_relationship<N, S>(self, relation: PowerRelation<M, N, S>) -> Self {
        let plan = Plan {
            kind: JoinType::Right,
            use_alias: false,
            reuse: true,
        };
        join_path(self, &relation.steps, plan).0
    }

    fn join_relationship_using_alias<N, S>(self, relation: PowerRelation<M, N, S>) -> Self {
        let plan = Plan {
            kind: JoinType::Inner,
            use_alias: true,
            reuse: true,
        };
        join_path(self, &relation.steps, plan).0
    }

    fn left_join_relationship_using_alias<N, S>(self, relation: PowerRelation<M, N, S>) -> Self {
        let plan = Plan {
            kind: JoinType::Left,
            use_alias: true,
            reuse: true,
        };
        join_path(self, &relation.steps, plan).0
    }

    fn right_join_relationship_using_alias<N, S>(self, relation: PowerRelation<M, N, S>) -> Self {
        let plan = Plan {
            kind: JoinType::Right,
            use_alias: true,
            reuse: true,
        };
        join_path(self, &relation.steps, plan).0
    }

    fn power_join_has<N: Model, S>(self, relation: PowerRelation<M, N, S>) -> Self {
        has(self, &relation, |count| count.ge(1))
    }

    fn power_join_has_count<N: Model, S>(
        self,
        relation: PowerRelation<M, N, S>,
        count: impl FnOnce(Expr) -> Condition,
    ) -> Self {
        has(self, &relation, count)
    }

    fn power_join_where_has<N: Model, S>(
        self,
        relation: PowerRelation<M, N, S>,
        callback: impl Fn(JoinClause<N>) -> JoinClause<N> + Send + Sync + 'static,
    ) -> Self {
        has(self, &relation.on(callback), |count| count.ge(1))
    }

    fn power_join_doesnt_have<N: Model, S>(self, relation: PowerRelation<M, N, S>) -> Self {
        has(self, &relation, |count| count.lt(1))
    }

    fn order_by_power_joins<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self {
        order_by(self, &relation, column, direction, JoinType::Inner, None)
    }

    fn order_by_left_power_joins<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self {
        order_by(self, &relation, column, direction, JoinType::Left, None)
    }

    fn order_by_power_joins_count<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self {
        order_by(
            self,
            &relation,
            column,
            direction,
            JoinType::Inner,
            Some(Aggregate::Count),
        )
    }

    fn order_by_left_power_joins_count<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self {
        order_by(
            self,
            &relation,
            column,
            direction,
            JoinType::Left,
            Some(Aggregate::Count),
        )
    }

    fn order_by_power_joins_sum<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self {
        order_by(
            self,
            &relation,
            column,
            direction,
            JoinType::Inner,
            Some(Aggregate::Sum),
        )
    }

    fn order_by_left_power_joins_sum<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self {
        order_by(
            self,
            &relation,
            column,
            direction,
            JoinType::Left,
            Some(Aggregate::Sum),
        )
    }

    fn order_by_power_joins_avg<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self {
        order_by(
            self,
            &relation,
            column,
            direction,
            JoinType::Inner,
            Some(Aggregate::Avg),
        )
    }

    fn order_by_left_power_joins_avg<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self {
        order_by(
            self,
            &relation,
            column,
            direction,
            JoinType::Left,
            Some(Aggregate::Avg),
        )
    }

    fn order_by_power_joins_min<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self {
        order_by(
            self,
            &relation,
            column,
            direction,
            JoinType::Inner,
            Some(Aggregate::Min),
        )
    }

    fn order_by_left_power_joins_min<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self {
        order_by(
            self,
            &relation,
            column,
            direction,
            JoinType::Left,
            Some(Aggregate::Min),
        )
    }

    fn order_by_power_joins_max<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self {
        order_by(
            self,
            &relation,
            column,
            direction,
            JoinType::Inner,
            Some(Aggregate::Max),
        )
    }

    fn order_by_left_power_joins_max<N, S, T>(
        self,
        relation: PowerRelation<M, N, S>,
        column: Column<N, T>,
        direction: Direction,
    ) -> Self {
        order_by(
            self,
            &relation,
            column,
            direction,
            JoinType::Left,
            Some(Aggregate::Max),
        )
    }
}
