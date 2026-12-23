//! Every scenario on a real MySQL server. Ignored by default:
//!
//! ```sh
//! POWER_JOINS_TEST_MYSQL_URL=mysql://root:root@127.0.0.1/power_joins \
//!   cargo test --features database-mysql --test mysql -- --ignored --test-threads=1
//! ```
//!
//! Each test wipes the URL's database and seeds the scenarios' rows.

#![cfg(feature = "database-mysql")]
#![allow(missing_docs)]

mod common;

use laravel::Application;

fn url() -> String {
    std::env::var("POWER_JOINS_TEST_MYSQL_URL")
        .expect("set POWER_JOINS_TEST_MYSQL_URL to run the MySQL tests")
}

fn mysql() -> Application {
    common::app("mysql", &url())
}

scenario_tests!(
    #[ignore = "needs POWER_JOINS_TEST_MYSQL_URL"]
    app = mysql
);

#[laravel::test(app = common::lost_connection::app)]
#[ignore = "needs POWER_JOINS_TEST_MYSQL_URL"]
async fn joins_survive_a_lost_connection() -> laravel::Result<()> {
    common::lost_connection::joined_queries(&url()).await
}

/// Join text inside a MySQL `#` comment isn't a join: the relation is still joined.
#[laravel::test(app = mysql)]
#[ignore = "needs POWER_JOINS_TEST_MYSQL_URL"]
async fn join_text_in_a_hash_comment_isnt_a_join() -> laravel::Result<()> {
    use common::{User, join, sorted_ids};
    use laravel_power_joins::PowerJoins;

    let query = User::query()
        .filter(laravel::db::raw!(
            "1 = 1 # join `posts` on `posts`.`user_id` = `users`.`id`"
        ))
        .join_relationship(join::posts());
    assert_eq!(sorted_ids(query).await?, [1, 1, 2, 3, 4]);
    Ok(())
}
