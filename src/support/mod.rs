//! Join primitives that don't depend on this crate's API: a joined table with its alias and
//! soft-delete column, the join kinds, unique aliases, and whether a query already holds a join.
//!
//! They work on laravel-rust's public query builder only. The sibling ports
//! (`laravel-belongs-to-through`, `laravel-has-many-deep`, `laravel-compoships`) keep the same
//! primitives in their own `support` or relation modules, so this module stays free of
//! power-joins types and can move into a shared crate if the duplication proves real.

use std::sync::atomic::{AtomicU64, Ordering};

use laravel::db::{Builder, Condition, Source, col};

/// The kind of a SQL join.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinType {
    /// `inner join`: keeps the rows that match on both sides.
    Inner,
    /// `left join`: keeps every row of the query, with NULLs where nothing matches.
    Left,
    /// `right join`: keeps every row of the joined table, with NULLs where nothing matches.
    Right,
}

/// A table that a join reads, with an optional alias and soft-delete column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Table {
    /// The table's name, which may hold a schema, such as `blog.posts`.
    pub(crate) name: &'static str,
    /// The alias the join gives the table, if any.
    pub(crate) alias: Option<String>,
    /// The column that marks soft-deleted rows, unqualified, if the table has one.
    pub(crate) deleted_at: Option<String>,
}

impl Table {
    /// The table `name`, without alias or soft-delete column.
    pub(crate) const fn new(name: &'static str) -> Self {
        Self {
            name,
            alias: None,
            deleted_at: None,
        }
    }

    /// The name that qualifies the table's columns: its alias, or else its name.
    pub(crate) fn qualifier(&self) -> &str {
        self.alias.as_deref().unwrap_or(self.name)
    }

    /// The source a join reads, such as `posts as p`.
    pub(crate) fn source(&self) -> String {
        source(self.name, self.alias.as_deref())
    }
}

/// The source `table`, under `alias` when there is one, such as `posts as p`.
fn source(table: &str, alias: Option<&str>) -> String {
    match alias {
        Some(alias) => format!("{table} as {alias}"),
        None => table.to_owned(),
    }
}

/// `column` qualified with `qualifier`, as an expression, such as `p.title`.
pub(crate) fn qualified(qualifier: &str, column: &str) -> laravel::db::Expr {
    col(format!("{qualifier}.{column}"))
}

/// What a join keeps of a soft-deleting table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Trashed {
    /// Only the rows that aren't soft-deleted, the default.
    #[default]
    Without,
    /// Every row.
    With,
    /// Only the soft-deleted rows.
    Only,
}

/// The condition that keeps `trashed` rows of a table whose soft-delete column is
/// `deleted_at`, qualified with `qualifier`, or `None` when it keeps every row.
pub(crate) fn soft_delete_condition(
    qualifier: &str,
    deleted_at: &str,
    trashed: Trashed,
) -> Option<Condition> {
    let column = qualified(qualifier, deleted_at);
    match trashed {
        Trashed::Without => Some(column.is_null()),
        Trashed::With => None,
        Trashed::Only => Some(column.is_not_null()),
    }
}

/// `query` with a join of `kind` on `source`.
pub(crate) fn push_join<M>(
    query: Builder<M>,
    kind: JoinType,
    source: impl Into<Source>,
    on: Condition,
) -> Builder<M> {
    match kind {
        JoinType::Inner => query.join(source, on),
        JoinType::Left => query.left_join(source, on),
        JoinType::Right => query.right_join(source, on),
    }
}

/// A new alias for a joined table, unique in the process, such as `power_join_3`.
///
/// The PHP package names generated aliases after an MD5 hash of the relation and a unique id;
/// a counter is just as unique and reads better in the SQL.
pub(crate) fn unique_alias() -> String {
    static ALIASES: AtomicU64 = AtomicU64::new(0);
    format!("power_join_{}", ALIASES.fetch_add(1, Ordering::Relaxed))
}

/// Whether `query` already joins `source` on a condition that starts with `on`.
///
/// laravel-rust keeps a query's joins private, so this compiles the query with
/// [`Builder::to_sql`], compiles it again with the join added, and looks for the added join's
/// text, `join <source> on <on>`, in the first one. The join kind doesn't count, nor any
/// condition after `on`, as in the PHP package, which skips a relation it joined before whatever
/// its join type or callback. A query that can't compile, or text this can't read, counts as not
/// joined, so the caller joins again.
///
/// Compiling resolves the query's connection, which panics outside the application, so a query
/// built outside it, such as in a static, counts as not joined too.
pub(crate) fn already_joined<M>(query: &Builder<M>, source: &str, on: &Condition) -> bool {
    if laravel::context::Context::current().is_none() {
        return false;
    }
    let (Ok(before), Ok(after)) = (
        query.to_sql(),
        query.clone().join(source, on.clone()).to_sql(),
    ) else {
        return false;
    };
    let before = placeholders(before.text());
    let after = placeholders(after.text());
    let Some(added) = inserted(&before, &after) else {
        return false;
    };
    let Some(start) = added.find("join ") else {
        return false;
    };
    let join = &added[start..];
    before.match_indices(join).any(|(index, _)| {
        let rest = &before[index + join.len()..];
        rest.is_empty() || rest.starts_with([' ', ')'])
    })
}

/// `sql` with PostgreSQL's numbered placeholders (`$1`) written as `?`, so that the same
/// fragment reads the same wherever it stands.
fn placeholders(sql: &str) -> String {
    let mut text = String::with_capacity(sql.len());
    let mut characters = sql.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '$' && characters.peek().is_some_and(char::is_ascii_digit) {
            while characters.next_if(char::is_ascii_digit).is_some() {}
            text.push('?');
        } else {
            text.push(character);
        }
    }
    text
}

/// The text that `after` inserts into `before`, trimmed, or `None` when `after` isn't `before`
/// with one insertion.
fn inserted<'a>(before: &str, after: &'a str) -> Option<&'a str> {
    let prefix = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(left, right)| left == right)
        .count();
    let room = before.len().min(after.len()) - prefix;
    let suffix = before
        .bytes()
        .rev()
        .zip(after.bytes().rev())
        .take(room)
        .take_while(|(left, right)| left == right)
        .count();
    let middle = after.get(prefix..after.len() - suffix)?;
    (before.len() + middle.len() == after.len()).then(|| middle.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_read_the_same_on_every_driver() {
        assert_eq!(
            placeholders("a = $1 and b = $12 and c = '$'"),
            "a = ? and b = ? and c = '$'"
        );
    }

    #[test]
    fn inserted_finds_the_added_join() {
        let before = "select * from users where x = ?";
        let after = "select * from users inner join posts on posts.user_id = users.id where x = ?";
        assert_eq!(
            inserted(before, after),
            Some("inner join posts on posts.user_id = users.id")
        );
        assert_eq!(inserted("abc", "xyz"), None);
    }

    #[test]
    fn soft_deletes_keep_the_asked_rows() {
        assert!(soft_delete_condition("p", "deleted_at", Trashed::With).is_none());
        assert!(soft_delete_condition("p", "deleted_at", Trashed::Without).is_some());
        assert!(soft_delete_condition("p", "deleted_at", Trashed::Only).is_some());
    }

    #[test]
    fn tables_qualify_with_their_alias() {
        let mut table = Table::new("posts");
        assert_eq!(table.qualifier(), "posts");
        assert_eq!(table.source(), "posts");
        table.alias = Some("p".into());
        assert_eq!(table.qualifier(), "p");
        assert_eq!(table.source(), "posts as p");
    }

    #[test]
    fn aliases_are_unique() {
        assert_ne!(unique_alias(), unique_alias());
    }
}
