//! Join primitives that don't depend on this crate's API: a joined table with its alias and
//! soft-delete column, the join kinds, unique aliases, and whether a query already holds a join.
//!
//! They work on laravel-rust's public query builder only. The sibling ports
//! (`laravel-belongs-to-through`, `laravel-has-many-deep`, `laravel-compoships`) keep the same
//! primitives in their own `support` or relation modules, so this module stays free of
//! power-joins types and can move into a shared crate if the duplication proves real.

use std::sync::atomic::{AtomicU64, Ordering};

use laravel::db::{Builder, Condition, Source, Value, col};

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

/// Whether `query` already joins `source` on exactly the condition `on`, with the same bound values.
///
/// laravel-rust keeps a query's joins private, so this compiles the query with
/// [`Builder::to_sql`], compiles it again with the join added, and looks for the added join,
/// `join <source> on <on>`, in the first one: in the outer statement, not inside a subquery, as a
/// whole join, not one with more conditions, and with the same bound values. The join kind doesn't
/// count, as in the PHP package, which skips a relation it joined before whatever its join type.
///
/// The text is read with a lexer of this crate, since laravel-rust's own isn't public, and the
/// reading is checked against the bound values the framework returns: every placeholder it counts
/// must be a binding, and the query's bindings must be the joined query's without the join's. A
/// query that can't compile, text this can't read, or a reading that doesn't check out counts as
/// not joined, so the caller joins again: a duplicate join fails loudly, where a wrong skip would
/// return wrong rows.
///
/// So does a join with a text that laravel-rust embeds when the query runs, given to
/// `cosine_distance` or `db::vector`: until then the framework binds an empty string for any text
/// and exposes the text nowhere, so two joins with different texts compile to the same statement.
///
/// Compiling resolves the query's connection, which panics outside the application, so a query
/// built outside it, such as in a static, counts as not joined too.
pub(crate) fn already_joined<M>(query: &Builder<M>, source: &str, on: &Condition) -> bool {
    if laravel::context::Context::current().is_none() {
        return false;
    }
    let Ok(before) = query.to_sql() else {
        return false;
    };
    // holds() needs a literal "join " in the original SQL. Placeholder
    // normalization cannot introduce one. Avoid compiling a second query
    // for the first join, and leave all positive matches to the lexer.
    if !before.text().contains("join ") {
        return false;
    }
    let Some(before_lexed) = Lexed::of(before.text()) else {
        return false;
    };
    if before_lexed.placeholders() != before.bindings().len() {
        return false;
    }
    let Ok(after) = query.clone().join(source, on.clone()).to_sql() else {
        return false;
    };
    let Some(after_lexed) = Lexed::of(after.text()) else {
        return false;
    };
    let Some((added_at, added)) = inserted(&before_lexed.text, &after_lexed.text) else {
        return false;
    };
    let Some(start) = added.find("join ") else {
        return false;
    };
    let join = &added[start..];
    if after_lexed.placeholders() != after.bindings().len() {
        return false;
    }
    let first = after_lexed.states[added_at + start].placeholders;
    let count = after_lexed.states[added_at + start + join.len()].placeholders - first;
    let Some(values) = after.bindings().get(first..first + count) else {
        return false;
    };
    if awaits_embedding(join, values) {
        return false;
    }
    let others = after.bindings()[..first]
        .iter()
        .chain(&after.bindings()[first + count..]);
    before.bindings().len() + count == after.bindings().len()
        && before
            .bindings()
            .iter()
            .zip(others)
            .all(|(left, right)| same_value(left, right))
        && holds(&before_lexed, before.bindings(), join, values, added_at)
}

/// Whether `join`, bound to `values`, holds a text that laravel-rust embeds when the query runs:
/// an empty string bound where a vector goes, as PostgreSQL's `?::vector` or MariaDB's
/// `vec_fromtext(?)`. An embedding given as numbers is bound there as text such as `[0.1,0.2]`.
///
/// `join` is a part of a readable [`Lexed`] text, and an empty string is never a vector, so a join
/// this takes for one by mistake is only joined again.
fn awaits_embedding(join: &str, values: &[Value<'static>]) -> bool {
    let vectors = join.contains("?::vector") || join.contains("vec_fromtext(?)");
    vectors
        && values
            .iter()
            .any(|value| matches!(value, Value::Text(Some(text)) if text.is_empty()))
}

/// Whether the statement `lexed`, bound to `bindings`, holds the join `join` bound to `values`
/// in its outer statement before the byte `end`, where the builder adds a join after those the
/// statement already holds and before its other clauses: at depth 0, outside quotes and
/// comments, as a whole join, with the same values.
fn holds(
    lexed: &Lexed,
    bindings: &[Value<'static>],
    join: &str,
    values: &[Value<'static>],
    end: usize,
) -> bool {
    lexed.text.match_indices(join).any(|(index, _)| {
        let state = lexed.states[index];
        let rest = &lexed.text[index + join.len()..];
        index + join.len() <= end
            && state.depth == 0
            && !state.quoted
            && whole(rest)
            && bindings
                .get(state.placeholders..state.placeholders + values.len())
                .is_some_and(|bound| same(bound, values))
    })
}

/// Whether two lists of bound values are the same, value by value as [`same_value`] compares them.
fn same(left: &[Value<'static>], right: &[Value<'static>]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(left, right)| same_value(left, right))
}

/// Whether two bound values are the same, as the bytes a driver sends: floating-point numbers
/// and vectors by their bits (so a NaN is a NaN with the same payload, and `0.0` isn't `-0.0`,
/// unlike with `==`), other values equal and printing the same, which tells apart what `==`
/// doesn't, such as a decimal's scale or a JSON object's key order.
fn same_value(left: &Value<'static>, right: &Value<'static>) -> bool {
    match (left, right) {
        (Value::Double(Some(left)), Value::Double(Some(right))) => {
            left.to_bits() == right.to_bits()
        }
        (Value::Real(Some(left)), Value::Real(Some(right))) => left.to_bits() == right.to_bits(),
        (Value::Vector(Some(left)), Value::Vector(Some(right))) => {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(right.iter())
                    .all(|(left, right)| left.to_bits() == right.to_bits())
        }
        _ => left == right && format!("{left:?}") == format!("{right:?}"),
    }
}

/// Whether the text after a join ends it: nothing, or a clause that isn't one more condition.
fn whole(rest: &str) -> bool {
    rest.is_empty()
        || rest
            .strip_prefix(' ')
            .is_some_and(|rest| !rest.starts_with("and ") && !rest.starts_with("or "))
}

/// A compiled statement read once, as laravel-rust's own lexer reads statements: its text, with
/// PostgreSQL's numbered placeholders (`$1`) written as `?` so that the same fragment reads the
/// same wherever it stands, and where each byte of that text stands.
#[derive(Debug)]
struct Lexed {
    text: String,
    /// The state before each byte of `text`, and after its last one.
    states: Vec<State>,
}

/// Where a byte of a compiled statement stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct State {
    /// How many parentheses are open around it.
    depth: usize,
    /// Whether it is inside a quoted string or identifier, a dollar-quoted string or a comment.
    quoted: bool,
    /// How many placeholders come before it.
    placeholders: usize,
}

impl Lexed {
    /// `sql` read once, or `None` when it can't be read: an unterminated quote, comment or
    /// dollar-quoted string, a comment inside a comment, or parentheses that don't balance.
    ///
    /// The lexical states mirror laravel-rust's `sanitize`, which isn't public: quotes with
    /// doubled quotes, `--` and `/* */` comments, PostgreSQL's `$n` placeholders and
    /// dollar-quoted strings, the latter two only where `$` doesn't follow a word character. A
    /// backslash is an ordinary character, as in standard SQL. Comments that some drivers read
    /// otherwise (`#`, `--` without a space after it, `/*!`) can't be read. Other forms that only
    /// some drivers read otherwise (MySQL's backslash escapes, SQLite's `[identifiers]`) aren't
    /// lexed: [`already_joined`] checks the reading against the query's bindings, and only looks
    /// for a join where the builder puts joins, instead.
    fn of(sql: &str) -> Option<Self> {
        let bytes = sql.as_bytes();
        let mut lexed = Self {
            text: String::with_capacity(sql.len()),
            states: Vec::with_capacity(sql.len() + 1),
        };
        let mut state = State::default();
        let mut i = 0;
        while i < bytes.len() {
            let rest = &sql[i..];
            let follows_word = i > 0 && is_word(bytes[i - 1]);
            let opaque = match bytes[i] {
                quote @ (b'\'' | b'"' | b'`') => quoted_end(bytes, i, quote)?,
                // Comments that some drivers read otherwise, which laravel-rust's builder never
                // emits: `#` (a comment on MySQL, an operator on PostgreSQL), `--` without a space
                // after it (operators on MySQL), and `/*!` (code on MySQL).
                b'#' => return None,
                b'-' if rest.starts_with("--") => {
                    if !rest[2..].chars().next().is_none_or(char::is_whitespace) {
                        return None;
                    }
                    i + rest.find('\n').unwrap_or(rest.len())
                }
                b'/' if rest.starts_with("/*!") => return None,
                b'/' if rest.starts_with("/*") => {
                    let body = &rest[2..rest[2..].find("*/")? + 2];
                    if body.contains("/*") {
                        return None;
                    }
                    i + 2 + body.len() + 2
                }
                b'$' if !follows_word => {
                    let digits = rest[1..].bytes().take_while(u8::is_ascii_digit).count();
                    let tag = rest[1..].bytes().take_while(|byte| is_word(*byte)).count();
                    if digits > 0 {
                        lexed.push("?", state);
                        state.placeholders += 1;
                        i += 1 + digits;
                        continue;
                    }
                    if bytes.get(i + 1 + tag) != Some(&b'$') {
                        lexed.push("$", state);
                        i += 1;
                        continue;
                    }
                    let tag = &rest[..tag + 2];
                    i + tag.len() + rest[tag.len()..].find(tag)? + tag.len()
                }
                _ => {
                    let length = rest.chars().next().map_or(1, char::len_utf8);
                    let character = &rest[..length];
                    lexed.push(character, state);
                    match character {
                        "(" => state.depth += 1,
                        ")" => state.depth = state.depth.checked_sub(1)?,
                        "?" => state.placeholders += 1,
                        _ => {}
                    }
                    i += length;
                    continue;
                }
            };
            let inside = State {
                quoted: true,
                ..state
            };
            lexed.push(&sql[i..opaque], inside);
            i = opaque;
        }
        lexed.states.push(state);
        (state.depth == 0).then_some(lexed)
    }

    /// How many placeholders the text holds.
    fn placeholders(&self) -> usize {
        self.states.last().map_or(0, |state| state.placeholders)
    }

    /// Appends `text`, each of whose bytes stands at `state`.
    fn push(&mut self, text: &str, state: State) {
        self.text.push_str(text);
        self.states.extend(std::iter::repeat_n(state, text.len()));
    }
}

/// Where the string or identifier quoted by `quote` at `start` ends, after its closing quote, a
/// doubled quote continuing it; `None` when it doesn't end.
fn quoted_end(bytes: &[u8], start: usize, quote: u8) -> Option<usize> {
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            byte if byte == quote && bytes.get(i + 1) == Some(&quote) => i += 2,
            byte if byte == quote => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

/// Whether `byte` belongs to a word, as an identifier's or a keyword's.
fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii()
}

/// Where `after` inserts text into `before` and that text, trimmed of leading and trailing
/// whitespace, with the position of its first byte in `after`, or `None` when `after` isn't
/// `before` with one insertion.
fn inserted<'a>(before: &str, after: &'a str) -> Option<(usize, &'a str)> {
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
    let leading = middle.len() - middle.trim_start().len();
    (before.len() + middle.len() == after.len()).then(|| (prefix + leading, middle.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lexed(sql: &str) -> Lexed {
        Lexed::of(sql).expect("readable")
    }

    #[test]
    fn placeholders_read_the_same_on_every_driver() {
        let sql = lexed("a = $1 and b = $12 and c = '$1' and x$1 = ?");
        assert_eq!(sql.text, "a = ? and b = ? and c = '$1' and x$1 = ?");
        assert_eq!(sql.states[sql.text.len()].placeholders, 3);
    }

    #[test]
    fn quotes_comments_and_dollar_quotes_hide_what_they_hold() {
        for sql in [
            "select 'it''s (?' from a where ",
            "select \"(?\" from a where ",
            "select `(?` from a where ",
            "select $$ (? $$ from a where ",
            "select $tag$ ($$?) $tag$ from a where ",
            "select 1 /* ) ? */ from a where ",
            "select 1 -- ) ?\nfrom a where ",
        ] {
            let lexed = lexed(sql);
            let end = lexed.states[lexed.text.len()];
            assert_eq!(
                (end.depth, end.placeholders, end.quoted),
                (0, 0, false),
                "{sql}"
            );
        }
        let sql = lexed("select * from a where exists (select * from b where y = ?) and ");
        let inner = sql.states[sql.text.find("from b").unwrap()];
        assert_eq!((inner.depth, inner.placeholders), (1, 0));
        assert_eq!(sql.states[sql.text.len()].placeholders, 1);
        assert!(lexed("x 'a' y").states[3].quoted);
    }

    #[test]
    fn unreadable_text_isnt_read() {
        for sql in [
            "a = 'open",
            "a /* /* b */ ) */",
            "a /* open",
            "a = $$ open",
            "a ) and (b",
            "a and (b",
        ] {
            assert!(Lexed::of(sql).is_none(), "{sql}");
        }
    }

    #[test]
    fn driver_dependent_forms_read_as_standard_sql() {
        // A backslash and `[` are ordinary characters; `already_joined` checks the count of
        // placeholders against the bindings, which catches a reading a driver would not share.
        assert_eq!(lexed("a = 'x\\' or b = ?").placeholders(), 1);
        assert_eq!(lexed("a like ? escape '\\'").placeholders(), 1);
        assert_eq!(lexed("select 1 as [-- x]) and b = ?").placeholders(), 0);
        assert!(Lexed::of("select 1 as [--]) and b = ?").is_none());
    }

    #[test]
    fn comments_some_drivers_read_otherwise_arent_read() {
        for sql in ["a # b", "a = 1--1", "a /*! b */"] {
            assert!(Lexed::of(sql).is_none(), "{sql}");
        }
        assert_eq!(lexed("a -- b ?\nand c = ?").placeholders(), 1);
        assert_eq!(lexed("a = ? --").placeholders(), 1);
        assert_eq!(lexed("a /* ? */ = ?").placeholders(), 1);
    }

    #[test]
    fn joins_count_only_where_the_builder_puts_them() {
        let join = "join b on b.a_id = a.id";
        let sql = lexed(
            "select * from a inner join b on b.a_id = a.id where x = 1 or join b on b.a_id = a.id",
        );
        let end = sql.text.find(" where").unwrap();
        assert!(holds(&sql, &[], join, &[], end));
        let sql = lexed("select * from a where x = 1 or join b on b.a_id = a.id");
        let end = sql.text.find(" where").unwrap();
        assert!(!holds(&sql, &[], join, &[], end));
    }

    #[test]
    fn a_nan_is_the_same_value_as_a_nan() {
        assert!(same(
            &[Value::Double(Some(f64::NAN))],
            &[Value::Double(Some(f64::NAN))]
        ));
        assert!(!same(
            &[Value::Double(Some(0.0))],
            &[Value::Double(Some(-0.0))]
        ));
        let vector = |values: &[f32]| Value::Vector(Some(values.to_vec().into()));
        assert!(same(
            &[vector(&[1.0, f32::NAN])],
            &[vector(&[1.0, f32::NAN])]
        ));
        assert!(!same(&[vector(&[1.0, 0.0])], &[vector(&[1.0, -0.0])]));
        assert!(!same(&[vector(&[1.0])], &[vector(&[1.0, 1.0])]));
        let text = |text: &str| Value::Text(Some(text.to_owned().into()));
        assert!(same(&[text("a")], &[text("a")]));
        assert!(!same(&[text("a")], &[text("b")]));
        let quiet = f64::from_bits(0x7ff8_0000_0000_0000);
        let payload = f64::from_bits(0x7ff8_0000_0000_0001);
        assert!(!same(
            &[Value::Double(Some(quiet))],
            &[Value::Double(Some(payload))]
        ));
        assert!(same(
            &[Value::Double(Some(1.0))],
            &[Value::Double(Some(1.0))]
        ));
        assert!(!same(
            &[Value::Double(Some(1.0))],
            &[Value::Double(Some(2.0))]
        ));
        assert!(!same(&[Value::Double(Some(1.0))], &[]));
    }

    #[test]
    fn a_text_without_its_embedding_is_told_from_an_embedding() {
        let text = |text: &str| Value::Text(Some(text.to_owned().into()));
        for join in [
            "join b on b.a_id = a.id and (b.embedding <=> ?::vector) <= ?",
            "join b on b.a_id = a.id and vec_distance_cosine(b.embedding, vec_fromtext(?)) <= ?",
        ] {
            let distance = Value::Double(Some(0.1));
            assert!(awaits_embedding(join, &[text(""), distance.clone()]));
            assert!(!awaits_embedding(join, &[text("[0.1,0.2]"), distance]));
        }
        assert!(!awaits_embedding(
            "join b on b.a_id = a.id and b.title <> ?",
            &[text("")]
        ));
    }

    #[test]
    fn inserted_finds_the_added_join() {
        let before = "select * from users where x = ?";
        let after = "select * from users inner join posts on posts.user_id = users.id where x = ?";
        assert_eq!(
            inserted(before, after),
            Some((20, "inner join posts on posts.user_id = users.id"))
        );
        assert_eq!(inserted("abc", "xyz"), None);
    }

    #[test]
    fn a_join_with_more_conditions_isnt_whole() {
        assert!(whole(""));
        assert!(whole(" where x = ?"));
        assert!(whole(" inner join c on c.id = b.c_id"));
        assert!(!whole(" and b.deleted_at is null"));
        assert!(!whole(" or b.x = ?"));
        assert!(!whole(".x"));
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
