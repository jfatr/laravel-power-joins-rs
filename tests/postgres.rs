//! Every scenario on a real PostgreSQL server. Ignored by default:
//!
//! ```sh
//! POWER_JOINS_TEST_POSTGRES_URL=postgres://postgres:postgres@127.0.0.1/power_joins \
//!   cargo test --features database-postgres --test postgres -- --ignored --test-threads=1
//! ```
//!
//! Each test wipes the URL's database and seeds the scenarios' rows.

#![cfg(feature = "database-postgres")]
#![allow(missing_docs)]

mod common;

use laravel::Application;

fn postgres() -> Application {
    let url = std::env::var("POWER_JOINS_TEST_POSTGRES_URL")
        .expect("set POWER_JOINS_TEST_POSTGRES_URL to run the PostgreSQL tests");
    common::app("postgres", &url)
}

scenario_tests!(
    #[ignore = "needs POWER_JOINS_TEST_POSTGRES_URL"]
    app = postgres
);
