//! Every scenario on a real PostgreSQL server. Ignored by default:
//!
//! ```sh
//! POWER_JOINS_TEST_POSTGRES_URL=postgres://postgres:postgres@127.0.0.1/power_joins \
//!   cargo test --features database-postgres --test postgres -- --ignored --test-threads=1
//! ```
//!
//! Each test wipes the URL's database and seeds the scenarios' rows. The server needs the pgvector
//! extension.

#![cfg(feature = "database-postgres")]
#![allow(missing_docs)]

mod common;

use laravel::Application;

fn url() -> String {
    std::env::var("POWER_JOINS_TEST_POSTGRES_URL")
        .expect("set POWER_JOINS_TEST_POSTGRES_URL to run the PostgreSQL tests")
}

fn postgres() -> Application {
    common::app("postgres", &url())
}

scenario_tests!(
    #[ignore = "needs POWER_JOINS_TEST_POSTGRES_URL"]
    app = postgres
);

#[laravel::test(app = common::lost_connection::app)]
#[ignore = "needs POWER_JOINS_TEST_POSTGRES_URL"]
async fn joins_survive_a_lost_connection() -> laravel::Result<()> {
    common::lost_connection::joined_queries(&url()).await
}

/// A NaN bound by another filter is still the same value: the identical join is reused.
#[laravel::test(app = postgres)]
#[ignore = "needs POWER_JOINS_TEST_POSTGRES_URL"]
async fn a_nan_binding_elsewhere_still_reuses_the_join() -> laravel::Result<()> {
    use common::{Post, User, ids, join};
    use laravel::db::Direction;
    use laravel_power_joins::PowerJoins;

    let nan = f64::NAN;
    let query = User::query()
        .join_relationship(join::posts())
        .filter(laravel::db::raw!(
            "cast({nan} as double precision) is not null"
        ))
        .order_by_power_joins(join::posts(), Post::title, Direction::Asc);
    assert_eq!(ids(query).await?, [3, 4, 1, 2, 1]);
    Ok(())
}

/// PostgreSQL's `#` is an operator, not a comment: join text it seems to hide inside a
/// dollar-quoted string isn't a join, and the relation is still joined.
#[laravel::test(app = postgres)]
#[ignore = "needs POWER_JOINS_TEST_POSTGRES_URL"]
async fn join_text_after_a_hash_operator_isnt_a_join() -> laravel::Result<()> {
    use common::{User, join, sorted_ids};
    use laravel_power_joins::PowerJoins;

    let query = User::query()
        .join(
            "user_profiles",
            laravel::db::raw!(
                "\"user_profiles\".\"user_id\" = \"users\".\"id\" and 0 # length($$\njoin \"posts\" on \"posts\".\"user_id\" = \"users\".\"id\" #$$) > 0"
            ),
        )
        .join_relationship(join::posts());
    assert_eq!(sorted_ids(query).await?, [1, 1, 2, 3]);
    Ok(())
}

/// Two NaNs with other bits are other values: a join bound to each is another join.
#[laravel::test(app = postgres)]
#[ignore = "needs POWER_JOINS_TEST_POSTGRES_URL"]
async fn nans_with_other_bits_are_other_joins() -> laravel::Result<()> {
    use common::{User, ids, join};
    use laravel_power_joins::PowerJoins;

    let bits = |bits: u64| {
        let value = f64::from_bits(bits);
        join::posts().on(move |join| {
            join.filter(laravel::db::raw!(
                "float8send({value}) = decode('7ff8000000000000', 'hex')"
            ))
        })
    };
    let query = User::query()
        .join_relationship(bits(0x7ff8_0000_0000_0000))
        .join_relationship(bits(0x7ff8_0000_0000_0001));
    assert!(ids(query).await.is_err());
    Ok(())
}

/// A vector holding a NaN, bound by another filter, is still the same value: the identical join
/// is reused.
#[laravel::test(app = postgres)]
#[ignore = "needs POWER_JOINS_TEST_POSTGRES_URL"]
#[allow(
    clippy::unused_async,
    reason = "laravel::test needs an async test; the vector needs pgvector to run, so only its SQL is checked"
)]
async fn a_nan_vector_elsewhere_still_reuses_the_join() -> laravel::Result<()> {
    use common::{Post, User, join};
    use laravel::db::Direction;
    use laravel_power_joins::PowerJoins;

    let embedding = laravel::db::Vector::from(vec![f32::NAN, 1.0]);
    let query = User::query()
        .join_relationship(join::posts())
        .filter(laravel::db::raw!("{embedding} is not null"))
        .order_by_power_joins(join::posts(), Post::title, Direction::Asc);
    let sql = query.to_sql()?;
    assert_eq!(sql.text().matches(" join ").count(), 1, "{}", sql.text());
    Ok(())
}

/// `0.0` and `-0.0` bind other bytes: a join bound to each is another join.
#[laravel::test(app = postgres)]
#[ignore = "needs POWER_JOINS_TEST_POSTGRES_URL"]
async fn signed_zeros_are_other_joins() -> laravel::Result<()> {
    use common::{User, ids, join};
    use laravel_power_joins::PowerJoins;

    let zero = |value: f64| {
        join::posts().on(move |join| {
            join.filter(laravel::db::raw!(
                "float8send({value}) = decode('0000000000000000', 'hex')"
            ))
        })
    };
    let query = User::query()
        .join_relationship(zero(0.0))
        .join_relationship(zero(-0.0));
    assert!(ids(query).await.is_err());
    Ok(())
}
