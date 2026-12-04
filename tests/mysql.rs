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

fn mysql() -> Application {
    let url = std::env::var("POWER_JOINS_TEST_MYSQL_URL")
        .expect("set POWER_JOINS_TEST_MYSQL_URL to run the MySQL tests");
    common::app("mysql", &url)
}

scenario_tests!(
    #[ignore = "needs POWER_JOINS_TEST_MYSQL_URL"]
    app = mysql
);
