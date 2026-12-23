//! laravel-rust 0.5 repeats a query once when its connection drops. This drops it at the worst
//! moment, when the server has run the statement and its reply is lost, in queries with this
//! crate's joins. SQLite has no connection to lose.
//!
//! The application doesn't use `refresh_database`: it runs each test in a transaction, where the
//! framework repeats nothing.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use laravel::Application;
use laravel::config::database::ConnectionConfig;
use laravel::db::{self, Builder, Direction, Values};
use laravel::model::model;
use laravel_power_joins::{PowerJoins, PowerRelation, belongs_to, has_many};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::ids;

#[model(connection = "proxied")]
pub struct Depot {
    pub id: i64,
}

#[model(connection = "proxied")]
pub struct Pallet {
    pub id: i64,
    pub depot_id: i64,
}

#[model(connection = "proxied")]
pub struct Parcel {
    pub id: i64,
    pub pallet_id: i64,
    pub weight: i64,
}

/// The parcels of a depot that weigh at least `weight`, through its pallets.
fn parcels(weight: i64) -> PowerRelation<Depot, Parcel> {
    has_many::<Depot, Pallet, _>(Pallet::depot_id).then(
        has_many::<Pallet, Parcel, _>(Parcel::pallet_id).on(move |join| {
            let column = join.qualify(Parcel::weight);
            join.filter(column.ge(weight))
        }),
    )
}

pub fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DB_CONNECTION", "sqlite")
        .with_env("DATABASE_URL", "sqlite::memory:")
        .create()
}

/// A proxy in front of the database server that can lose a reply.
#[derive(Clone, Default)]
struct Proxy(Arc<Mutex<Fault>>);

#[derive(Default)]
struct Fault {
    /// A part of the statement whose reply is lost, until it's prepared.
    statement: Option<&'static str>,
    lost: usize,
}

impl Proxy {
    fn fault(&self) -> MutexGuard<'_, Fault> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lose the reply to the next execution of a statement that contains `statement`.
    fn lose_reply_to(&self, statement: &'static str) -> laravel::Result<()> {
        // A new connection has no prepared statements, so the statement's text goes by again.
        db::connection("proxied")?.disconnect();
        *self.fault() = Fault {
            statement: Some(statement),
            lost: 0,
        };
        Ok(())
    }

    /// Whether `sent` prepares the statement to fail. That disarms the fault, so the statement's
    /// second run, on a new connection, goes through.
    fn prepares(&self, sent: &[u8]) -> bool {
        let mut fault = self.fault();
        let found = fault.statement.is_some_and(|statement| {
            sent.windows(statement.len())
                .any(|window| window == statement.as_bytes())
        });
        if found {
            fault.statement = None;
        }
        found
    }

    async fn serve(self, mut client: TcpStream, server: String) -> std::io::Result<()> {
        let mut server = TcpStream::connect(server).await?;
        let (mut from_client, mut from_server) = (vec![0; 65536], vec![0; 65536]);
        // Both drivers prepare a statement in one round trip and execute it in the next.
        let mut prepared = false;
        loop {
            tokio::select! {
                read = client.read(&mut from_client) => {
                    let sent = &from_client[..read?];
                    if sent.is_empty() {
                        return Ok(());
                    }
                    server.write_all(sent).await?;
                    if prepared {
                        // The server replies once it has run the statement.
                        if server.read(&mut from_server).await? > 0 {
                            self.fault().lost += 1;
                        }
                        return Ok(());
                    }
                    prepared = self.prepares(sent);
                }
                read = server.read(&mut from_server) => {
                    let replied = &from_server[..read?];
                    if replied.is_empty() {
                        return Ok(());
                    }
                    client.write_all(replied).await?;
                }
            }
        }
    }
}

/// `url` pointed at `port` on this machine without TLS, which would hide the statements from the
/// proxy, and the server it named.
fn through(url: &str, port: u16) -> (String, String) {
    let (default_port, plain) = if url.starts_with("mysql") {
        (":3306", "ssl-mode=disabled")
    } else {
        (":5432", "sslmode=disable")
    };
    let start = url.find("://").expect("a URL") + 3;
    let end = url[start..].find('/').map_or(url.len(), |at| start + at);
    let host = url[start..end]
        .rfind('@')
        .map_or(start, |at| start + at + 1);
    let mut server = url[host..end].to_owned();
    if !server.contains(':') {
        server.push_str(default_port);
    }
    let path = url[end..].split('?').next().unwrap_or_default();
    (
        format!("{}127.0.0.1:{port}{path}?{plain}", &url[..host]),
        server,
    )
}

/// The `proxied` connection to the server at `url`, with depot 1 holding parcels of 5 and 7, depot
/// 2 one of 20 and depot 3 none.
async fn proxied(url: &str) -> laravel::Result<Proxy> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let (url, server) = through(url, listener.local_addr()?.port());
    let proxy = Proxy::default();
    let serving = proxy.clone();
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            tokio::spawn(serving.clone().serve(client, server.clone()));
        }
    });

    db::manager().add_connection("proxied", ConnectionConfig::new(url));
    let connection = db::connection("proxied")?;
    for sql in [
        "drop table if exists depots, pallets, parcels",
        "create table depots (id bigint primary key)",
        "create table pallets (id bigint primary key, depot_id bigint not null)",
        "create table parcels (id bigint primary key, pallet_id bigint not null, \
         weight bigint not null)",
    ] {
        connection.query(sql).unprepared().await?;
    }
    let row = |id: i64| Values::new().set("id", id);
    connection
        .table("depots")
        .insert([row(1), row(2), row(3)])
        .await?;
    connection
        .table("pallets")
        .insert([row(11).set("depot_id", 1), row(12).set("depot_id", 2)])
        .await?;
    let parcel =
        |id: i64, pallet: i64, weight: i64| row(id).set("pallet_id", pallet).set("weight", weight);
    connection
        .table("parcels")
        .insert([parcel(21, 11, 5), parcel(22, 11, 7), parcel(23, 12, 20)])
        .await?;
    Ok(proxy)
}

/// The weights of the parcels, by key.
async fn weights() -> laravel::Result<Vec<i64>> {
    let parcels = Parcel::query().order_by(Parcel::id).get().await?;
    Ok(parcels.iter().map(|parcel| parcel.weight).collect())
}

/// A query's name, the query, and the keys it returns in order.
type Case = (&'static str, fn() -> Builder<Depot>, &'static [i64]);

/// A joined query whose connection drops returns each row once, in its order and with its
/// bindings. In a transaction it fails instead, so an increment through a join isn't added twice.
pub async fn joined_queries(url: &str) -> laravel::Result<()> {
    let proxy = proxied(url).await?;
    let cases: [Case; 5] = [
        (
            "join_relationship",
            || {
                Depot::query()
                    .join_relationship(parcels(5))
                    .order_by(Depot::id)
            },
            &[1, 1, 2],
        ),
        (
            "power_join_has",
            || {
                Depot::query()
                    .power_join_has(parcels(6))
                    .order_by(Depot::id)
            },
            &[1, 2],
        ),
        (
            "power_join_doesnt_have",
            || Depot::query().power_join_doesnt_have(parcels(6)),
            &[3],
        ),
        (
            "order_by_power_joins",
            || Depot::query().order_by_power_joins(parcels(7), Parcel::weight, Direction::Desc),
            &[2, 1],
        ),
        (
            "order_by_power_joins_count",
            || Depot::query().order_by_power_joins_count(parcels(5), Parcel::id, Direction::Desc),
            &[1, 2],
        ),
    ];
    for (name, query, expected) in cases {
        proxy.lose_reply_to(" join ")?;
        assert_eq!(ids(query()).await?, expected, "{name}");
        assert_eq!(proxy.fault().lost, 1, "{name} ran twice");
    }

    proxy.lose_reply_to(" join ")?;
    let in_transaction = db::connection("proxied")?
        .transaction(async |_| ids(Depot::query().join_relationship(parcels(5))).await)
        .await;
    assert_eq!(proxy.fault().lost, 1);
    assert!(in_transaction.is_err(), "repeated in a transaction");

    proxy.lose_reply_to(" join ")?;
    let in_transaction = db::connection("proxied")?
        .transaction(async |_| {
            Parcel::query()
                .join_relationship(belongs_to::<Parcel, Pallet, _>(Parcel::pallet_id))
                .increment(Parcel::weight, 100)
                .await
        })
        .await;
    assert_eq!(proxy.fault().lost, 1);
    assert!(in_transaction.is_err(), "repeated in a transaction");
    assert_eq!(weights().await?, [5, 7, 20]);

    db::connection("proxied")?
        .query("drop table depots, pallets, parcels")
        .unprepared()
        .await?;
    Ok(())
}
