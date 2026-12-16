//! Every scenario on in-memory SQLite, and the SQL that the joins compile to.

#![allow(missing_docs)]

mod common;

use common::*;
use laravel::Application;
use laravel::db::Direction;
use laravel_power_joins::{JoinClause, PowerJoins};

fn sqlite() -> Application {
    app("sqlite", "sqlite::memory:")
}

scenario_tests!(app = sqlite);

/// The SQL that `query` compiles to.
fn sql<M>(query: &laravel::db::Builder<M>) -> String {
    query.to_sql().unwrap().text().to_owned()
}

#[laravel::test(app = sqlite)]
async fn joins_compile_to_the_php_packages_sql() -> laravel::Result<()> {
    assert_eq!(
        sql(&User::query().join_relationship(join::posts().then(join::comments()))),
        "select * from `users` \
         inner join `posts` on `posts`.`user_id` = `users`.`id` \
         inner join `comments` on `comments`.`post_id` = `posts`.`id`"
    );
    assert_eq!(
        sql(&Post::query().left_join_relationship(join::tags())),
        "select * from `posts` \
         left join `post_tag` on `post_tag`.`post_id` = `posts`.`id` \
         left join `tags` on `tags`.`id` = `post_tag`.`tag_id`"
    );
    assert_eq!(
        sql(&Country::query().join_relationship(join::country_posts().intermediate_soft_deletes())),
        "select * from `countries` \
         inner join `users` on `users`.`country_id` = `countries`.`id` and `users`.`deleted_at` is null \
         inner join `posts` on `posts`.`user_id` = `users`.`id`"
    );
    // The compiled joins run.
    let query = Country::query().join_relationship(join::country_posts().then(join::comments()));
    assert_eq!(sorted_ids(query).await?, [1, 1, 1, 1, 2]);
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn polymorphic_joins_bind_the_morph_name() -> laravel::Result<()> {
    let query = Post::query().join_relationship(join::post_images());
    let compiled = query.to_sql()?;
    assert_eq!(
        compiled.text(),
        "select * from `posts` inner join `images` on `images`.`imageable_id` = `posts`.`id` \
         and `images`.`imageable_type` = ?"
    );
    assert_eq!(compiled.bindings().len(), 1);

    let query = Image::query().join_relationship(join::imageable_post());
    assert_eq!(
        sql(&query),
        "select * from `images` inner join `posts` on `posts`.`id` = `images`.`imageable_id` \
         and `images`.`imageable_type` = ?"
    );
    assert_eq!(sorted_ids(query).await?, [1, 2]);
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn aliases_qualify_conditions_and_soft_deletes() -> laravel::Result<()> {
    let query =
        User::query().join_relationship(join::posts().alias("p").soft_deletes().on(|join| {
            let title = join.qualify(Post::title);
            join.filter(title.eq("Hello"))
        }));
    assert_eq!(
        sql(&query),
        "select * from `users` inner join `posts` as `p` on `p`.`user_id` = `users`.`id` \
         and `p`.`title` = ? and `p`.`deleted_at` is null"
    );

    let query = Category::query().join_relationship_using_alias(join::parent());
    let text = sql(&query);
    assert!(
        text.starts_with("select * from `categories` inner join `categories` as `power_join_"),
        "{text}"
    );
    assert_eq!(sorted_ids(query).await?, [2]);
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn existence_and_orderings_group_by_the_models_key() -> laravel::Result<()> {
    assert_eq!(
        sql(&User::query().power_join_has(join::posts())),
        "select * from `users` left join `posts` on `posts`.`user_id` = `users`.`id` \
         group by `users`.`id` having count(`posts`.`id`) >= ?"
    );
    assert_eq!(
        sql(&Post::query().order_by_power_joins_sum(
            join::comments(),
            Comment::votes,
            Direction::Desc
        )),
        "select * from `posts` inner join `comments` on `comments`.`post_id` = `posts`.`id` \
         group by `posts`.`id` order by sum(`comments`.`votes`) desc"
    );
    assert_eq!(
        sql(&Post::query().order_by_power_joins(join::user(), User::name, Direction::Asc)),
        "select * from `posts` inner join `users` on `users`.`id` = `posts`.`user_id` \
         order by `users`.`name` asc"
    );
    let query = User::query().power_join_has(join::posts());
    assert_eq!(sorted_ids(query).await?, [1, 2, 3, 4]);
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn joined_relations_join_once() -> laravel::Result<()> {
    let query = User::query()
        .join_relationship(join::posts().on(JoinClause::left))
        .join_relationship(join::posts())
        .order_by_power_joins(join::posts(), Post::title, Direction::Asc);
    assert_eq!(sql(&query).matches(" join ").count(), 1, "{}", sql(&query));

    // Another alias is another join.
    let query = User::query()
        .join_relationship(join::posts())
        .join_relationship(join::posts().alias("other"));
    assert_eq!(sql(&query).matches(" join ").count(), 2);
    assert_eq!(sorted_ids(query).await?, [1, 1, 1, 1, 2, 3, 4]);
    Ok(())
}

/// Outside the application a query can't compile, so a join can't tell whether the query already
/// holds it: it joins again instead of panicking, and the query runs later in the application.
#[test]
fn joins_build_outside_the_application() {
    let query = User::query()
        .join_relationship(join::posts())
        .join_relationship(join::posts().alias("p"))
        .power_join_has(join::profile())
        .order_by_power_joins_count(join::posts(), Post::id, Direction::Desc);
    drop(query);
}

/// A join inside a subquery belongs to the subquery: the outer query still joins its own table.
#[laravel::test(app = sqlite)]
async fn a_join_inside_a_subquery_doesnt_count_as_joined() -> laravel::Result<()> {
    let with_posts = User::query().join_relationship(join::posts());
    let query = User::query()
        .filter(laravel::db::exists(with_posts))
        .order_by_power_joins(join::posts(), Post::title, Direction::Asc);
    assert_eq!(ids(query).await?, [3, 4, 1, 2, 1]);
    Ok(())
}

/// An existence check through a relation the query already joins adds its own join, as
/// `powerJoinHas` does, so it fails loudly instead of dropping its callback's conditions.
#[laravel::test(app = sqlite)]
async fn power_join_where_has_after_a_join_keeps_its_conditions() -> laravel::Result<()> {
    let query = User::query()
        .join_relationship(join::posts())
        .power_join_where_has(join::posts(), |join| {
            let published = join.qualify(Post::published);
            join.filter(published.eq(false))
        });
    assert!(sorted_ids(query).await.is_err());
    Ok(())
}

/// A question mark inside a PostgreSQL dollar-quoted string isn't a placeholder: the same join
/// with the same raw condition is still joined once.
#[laravel::test(app = sqlite)]
async fn a_dollar_quoted_question_mark_still_reuses_the_join() -> laravel::Result<()> {
    let not_marked =
        || join::posts().on(|join| join.filter(laravel::db::raw!("posts.title <> $$?$$")));
    let query = User::query()
        .join_relationship(not_marked())
        .order_by_power_joins(not_marked(), Post::title, Direction::Asc);
    assert_eq!(sql(&query).matches(" join ").count(), 1, "{}", sql(&query));

    // A question mark in a quoted string, which SQLite runs, reads the same way.
    let not_marked =
        || join::posts().on(|join| join.filter(laravel::db::raw!("posts.title <> '?'")));
    let query = User::query()
        .join_relationship(not_marked())
        .order_by_power_joins(not_marked(), Post::title, Direction::Asc);
    assert_eq!(ids(query).await?, [3, 4, 1, 2, 1]);
    Ok(())
}

/// SQLite reads `[--]` as an identifier, not a comment: the lexer's misreading shows in the count
/// of placeholders, so joins with other bound values are joined again, never skipped.
#[laravel::test(app = sqlite)]
async fn a_misread_join_is_joined_again() -> laravel::Result<()> {
    let published = |value: bool| {
        join::posts().on(move |join| {
            let published = join.qualify(Post::published);
            join.filter(laravel::db::raw!("exists (select 1 as [--])"))
                .filter(published.eq(value))
        })
    };
    let query = User::query()
        .join_relationship(published(true))
        .join_relationship(published(false));
    assert_eq!(sql(&query).matches(" join ").count(), 2, "{}", sql(&query));
    assert!(ids(query).await.is_err());
    Ok(())
}

/// A backslash in a literal is an ordinary character, so the same join is still joined once.
#[laravel::test(app = sqlite)]
async fn a_backslash_in_a_literal_still_reuses_the_join() -> laravel::Result<()> {
    let query = User::query()
        .join_relationship(join::posts())
        .filter(laravel::db::raw!(r"users.name <> 'A\B'"))
        .order_by_power_joins(join::posts(), Post::title, Direction::Asc);
    assert_eq!(sql(&query).matches(" join ").count(), 1, "{}", sql(&query));
    assert_eq!(ids(query).await?, [3, 4, 1, 2, 1]);
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn repeating_an_aliased_path_reuses_each_step() -> laravel::Result<()> {
    let path = || join::posts().alias("p").then(join::comments().alias("c"));
    let first = User::query()
        .filter(User::id.gt(0))
        .join_relationship(path());
    let expected = sql(&first);
    assert!(expected.contains("`c`.`post_id` = `p`.`id`"), "{expected}");
    let original_ids = sorted_ids(first.clone()).await?;
    let repeated = first.join_relationship(path());
    assert_eq!(sql(&repeated), expected);
    assert_eq!(repeated.to_sql()?.bindings().len(), 1);
    assert_eq!(sorted_ids(repeated).await?, original_ids);
    Ok(())
}
