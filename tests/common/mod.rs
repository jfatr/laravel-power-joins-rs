//! Models, rows and scenarios shared by the SQLite, PostgreSQL and MySQL tests.
//!
//! The schema follows the PHP package's test models: users with profiles and posts, posts with
//! comments, categories and tags, polymorphic images and tags, and countries that reach posts
//! through users.

#![allow(dead_code)]

use laravel::Application;
use laravel::ai;
use laravel::db::{self, Builder, Condition, Direction, Expr, Values, Vector};
use laravel::model::{Model, model};
use laravel::str::Ulid;
use laravel::time::Timestamp;
use laravel_power_joins::{
    Filterable, Intermediate, JoinClause, PowerJoins, PowerRelation, belongs_to, belongs_to_many,
    has_many, has_many_through, has_one, morph_many, morph_to, morph_to_many, morphed_by_many,
};

pub mod lost_connection;

laravel::db::migrations!(fn migrations = "tests/migrations");

#[model]
pub struct Country {
    pub id: i64,
    pub name: String,
}

#[model]
pub struct User {
    pub id: i64,
    pub country_id: i64,
    pub name: String,
    pub deleted_at: Option<Timestamp>,
}

#[model(table = "user_profiles")]
pub struct UserProfile {
    pub id: i64,
    pub user_id: i64,
    pub city: String,
}

#[model]
pub struct Category {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub title: String,
}

#[model]
pub struct Post {
    pub id: i64,
    pub user_id: i64,
    pub category_id: i64,
    pub title: String,
    pub published: bool,
    pub deleted_at: Option<Timestamp>,
}

#[model]
pub struct Comment {
    pub id: i64,
    pub post_id: i64,
    pub body: String,
    pub votes: i64,
    pub approved: bool,
    pub deleted_at: Option<Timestamp>,
}

#[model]
pub struct Tag {
    pub id: i64,
    pub name: String,
}

#[model]
pub struct Image {
    pub id: i64,
    pub imageable_type: String,
    pub imageable_id: i64,
    pub url: String,
}

/// A team keyed by a ULID, which laravel-rust binds and stores in lowercase.
#[model]
pub struct Team {
    pub id: Ulid,
    pub name: String,
}

#[model]
pub struct Member {
    pub id: Ulid,
    pub team_id: Ulid,
    pub name: String,
}

/// A chapter of a post, with the embedding of its text. Only [`embedded_chapters`] creates its
/// table, on PostgreSQL.
#[model]
pub struct Chapter {
    pub id: i64,
    pub post_id: i64,
    pub embedding: Vector,
}

/// The joins of the models' relations, as the PHP test models declare them.
pub mod join {
    use super::*;

    pub fn user() -> PowerRelation<Post, User> {
        belongs_to(Post::user_id)
    }

    pub fn category() -> PowerRelation<Post, Category> {
        belongs_to(Post::category_id)
    }

    pub fn parent() -> PowerRelation<Category, Category> {
        belongs_to(Category::parent_id)
    }

    pub fn profile() -> PowerRelation<User, UserProfile> {
        has_one(UserProfile::user_id)
    }

    pub fn posts() -> PowerRelation<User, Post> {
        has_many(Post::user_id)
    }

    pub fn comments() -> PowerRelation<Post, Comment> {
        has_many(Comment::post_id)
    }

    /// `hasMany(Comment::class)->where('approved', true)`.
    pub fn approved_comments() -> PowerRelation<Post, Comment> {
        has_many(Comment::post_id).constrain(|join| {
            let approved = join.qualify(Comment::approved);
            join.filter(approved.eq(true))
        })
    }

    pub fn comment_post() -> PowerRelation<Comment, Post> {
        belongs_to(Comment::post_id)
    }

    pub fn tags() -> PowerRelation<Post, Tag, Intermediate> {
        belongs_to_many("post_tag", "post_id", "tag_id")
    }

    pub fn country_posts() -> PowerRelation<Country, Post, Intermediate> {
        has_many_through::<Country, User, Post, _, _>(User::country_id, Post::user_id)
    }

    pub fn post_images() -> PowerRelation<Post, Image> {
        morph_many(Image::imageable_type, Image::imageable_id)
    }

    pub fn user_images() -> PowerRelation<User, Image> {
        morph_many(Image::imageable_type, Image::imageable_id)
    }

    pub fn imageable_post() -> PowerRelation<Image, Post> {
        morph_to(Image::imageable_type, Image::imageable_id)
    }

    pub fn user_tags() -> PowerRelation<User, Tag, Intermediate> {
        morph_to_many("taggables", "taggable", "tag_id")
    }

    pub fn tagged_users() -> PowerRelation<Tag, User, Intermediate> {
        morphed_by_many("taggables", "taggable", "tag_id")
    }

    pub fn tagged_posts() -> PowerRelation<Tag, Post, Intermediate> {
        morphed_by_many("taggables", "taggable", "tag_id")
    }

    pub fn chapters() -> PowerRelation<Post, Chapter> {
        has_many(Chapter::post_id)
    }

    pub fn chapter_post() -> PowerRelation<Chapter, Post> {
        belongs_to(Chapter::post_id)
    }

    pub fn members() -> PowerRelation<Team, Member> {
        has_many(Member::team_id)
    }

    pub fn team() -> PowerRelation<Member, Team> {
        belongs_to(Member::team_id)
    }
}

/// The PHP test model's `scopePublished`, for queries and joins alike.
pub fn published<Q: Filterable<Post>>(query: Q) -> Q {
    let column = query.qualify(Post::published);
    query.filter(column.eq(true))
}

/// An application on the database `url` of `connection`, with the rows of [`seed`].
pub fn app(connection: &str, url: &str) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DB_CONNECTION", connection)
        .with_env("DATABASE_URL", url)
        .with_migrations(migrations())
        .refresh_database()
        .seed(seed)
        .create()
}

async fn insert(table: &str, rows: Vec<Values>) -> laravel::Result<()> {
    db::table(table).insert(rows).await?;
    Ok(())
}

/// The rows every scenario reads.
///
/// - users 1 Ann and 2 Bob live in country 1, 3 Cid and 4 Dee (soft-deleted) in country 2;
/// - users 1, 2 and 3 have profiles in Lisbon, Recife and Porto;
/// - posts 1 and 2 are Ann's, 3 Bob's, 4 Cid's (soft-deleted) and 5 Dee's; only post 2 is a
///   draft;
/// - comments: 1 (3 votes) and 2 (5 votes, not approved) on post 1, 3 (10 votes) on post 2,
///   4 (1 vote, soft-deleted) on post 3, 5 (7 votes) on post 4; post 5 has none;
/// - post 1 has tag 1 (featured), post 2 tag 1, post 3 tag 2 (featured);
/// - images 1 and 2 belong to posts 1 and 3, image 3 to user 2;
/// - user 1 has the polymorphic tag 1, user 3 tag 2, and post 2 tag 1;
/// - teams and members keyed by ULIDs, as [`seed_ulids`] describes.
pub async fn seed() -> laravel::Result<()> {
    let deleted = Timestamp::now();
    seed_users(deleted).await?;
    seed_posts(deleted).await?;
    seed_polymorphic().await?;
    seed_ulids().await
}

/// The ULID of team Red, bound by laravel-rust in lowercase.
pub const RED: &str = "01JFA000000000000000000RED";
/// The ULID of team Old, stored in uppercase as laravel-rust 0.3 stored ULIDs.
pub const OLD: &str = "01JFA0000000000000000000FF";

/// The ULID `text`, in either case.
pub fn ulid(text: &str) -> Ulid {
    text.parse().expect("a valid ULID")
}

/// Teams and members keyed by ULIDs:
///
/// - team Red and its members Ana, Bea and Eve, written through `Ulid` values, so in lowercase;
/// - team Old and its member Cal, written as uppercase text, as laravel-rust 0.3 stored a `Ulid`;
/// - member Dan, written through `Ulid` values, so with Old's key in lowercase.
async fn seed_ulids() -> laravel::Result<()> {
    insert(
        "teams",
        vec![Values::new().set("id", ulid(RED)).set("name", "Red")],
    )
    .await?;
    insert(
        "teams",
        vec![Values::new().set("id", OLD).set("name", "Old")],
    )
    .await?;
    let members = [
        ("01JFA00000000000000000000A", RED, "Ana"),
        ("01JFA00000000000000000000B", RED, "Bea"),
        ("01JFA00000000000000000000E", RED, "Eve"),
        ("01JFA00000000000000000000D", OLD, "Dan"),
    ];
    insert(
        "members",
        members
            .into_iter()
            .map(|(id, team, name)| {
                Values::new()
                    .set("id", ulid(id))
                    .set("team_id", ulid(team))
                    .set("name", name)
            })
            .collect(),
    )
    .await?;
    insert(
        "members",
        vec![
            Values::new()
                .set("id", "01JFA00000000000000000000C")
                .set("team_id", OLD)
                .set("name", "Cal"),
        ],
    )
    .await
}

async fn seed_users(deleted: Timestamp) -> laravel::Result<()> {
    insert(
        "countries",
        vec![
            Values::new().set("id", 1).set("name", "Brazil"),
            Values::new().set("id", 2).set("name", "Portugal"),
        ],
    )
    .await?;
    let users = [
        (1, 1, "Ann", None),
        (2, 1, "Bob", None),
        (3, 2, "Cid", None),
        (4, 2, "Dee", Some(deleted)),
    ];
    insert(
        "users",
        users
            .into_iter()
            .map(|(id, country, name, deleted_at)| {
                Values::new()
                    .set("id", id)
                    .set("country_id", country)
                    .set("name", name)
                    .set("deleted_at", deleted_at)
            })
            .collect(),
    )
    .await?;
    insert(
        "user_profiles",
        [(1, 1, "Lisbon"), (2, 2, "Recife"), (3, 3, "Porto")]
            .into_iter()
            .map(|(id, user, city)| {
                Values::new()
                    .set("id", id)
                    .set("user_id", user)
                    .set("city", city)
            })
            .collect(),
    )
    .await
}

async fn seed_posts(deleted: Timestamp) -> laravel::Result<()> {
    insert(
        "categories",
        vec![
            Values::new()
                .set("id", 1)
                .set("parent_id", None::<i64>)
                .set("title", "News"),
            Values::new()
                .set("id", 2)
                .set("parent_id", Some(1))
                .set("title", "Tech"),
        ],
    )
    .await?;
    let posts = [
        (1, 1, 1, "Hello", true, None),
        (2, 1, 2, "Rust", false, None),
        (3, 2, 2, "Joins", true, None),
        (4, 3, 1, "Deleted", true, Some(deleted)),
        (5, 4, 1, "Ghost", true, None),
    ];
    insert(
        "posts",
        posts
            .into_iter()
            .map(|(id, user, category, title, published, deleted_at)| {
                Values::new()
                    .set("id", id)
                    .set("user_id", user)
                    .set("category_id", category)
                    .set("title", title)
                    .set("published", published)
                    .set("deleted_at", deleted_at)
            })
            .collect(),
    )
    .await?;
    let comments = [
        (1, 1, 3, true, None),
        (2, 1, 5, false, None),
        (3, 2, 10, true, None),
        (4, 3, 1, true, Some(deleted)),
        (5, 4, 7, true, None),
    ];
    insert(
        "comments",
        comments
            .into_iter()
            .map(|(id, post, votes, approved, deleted_at)| {
                Values::new()
                    .set("id", id)
                    .set("post_id", post)
                    .set("body", format!("Comment {id}"))
                    .set("votes", votes)
                    .set("approved", approved)
                    .set("deleted_at", deleted_at)
            })
            .collect(),
    )
    .await?;
    insert(
        "tags",
        vec![
            Values::new().set("id", 1).set("name", "rust"),
            Values::new().set("id", 2).set("name", "php"),
        ],
    )
    .await?;
    insert(
        "post_tag",
        [(1, 1, true), (2, 1, false), (3, 2, true)]
            .into_iter()
            .map(|(post, tag, featured)| {
                Values::new()
                    .set("post_id", post)
                    .set("tag_id", tag)
                    .set("featured", featured)
            })
            .collect(),
    )
    .await
}

async fn seed_polymorphic() -> laravel::Result<()> {
    insert(
        "images",
        [(1, "post", 1), (2, "post", 3), (3, "user", 2)]
            .into_iter()
            .map(|(id, kind, owner)| {
                Values::new()
                    .set("id", id)
                    .set("imageable_type", kind)
                    .set("imageable_id", owner)
                    .set("url", format!("image-{id}.png"))
            })
            .collect(),
    )
    .await?;
    insert(
        "taggables",
        [(1, "user", 1), (2, "user", 3), (1, "post", 2)]
            .into_iter()
            .map(|(tag, kind, owner)| {
                Values::new()
                    .set("tag_id", tag)
                    .set("taggable_type", kind)
                    .set("taggable_id", owner)
            })
            .collect(),
    )
    .await
}

/// The keys of the models `query` returns, in order.
pub async fn ids<M: Model<Key = i64>>(query: Builder<M>) -> laravel::Result<Vec<i64>> {
    let models = query.get().await?;
    Ok(models.iter().map(|model| *M::META.key.get(model)).collect())
}

/// The keys of the models `query` returns, sorted, for queries without an ordering.
pub async fn sorted_ids<M: Model<Key = i64>>(query: Builder<M>) -> laravel::Result<Vec<i64>> {
    let mut ids = ids(query).await?;
    ids.sort_unstable();
    Ok(ids)
}

/// The names of the members `query` returns, sorted.
pub async fn member_names(query: Builder<Member>) -> laravel::Result<Vec<String>> {
    let mut names: Vec<String> = query.get().await?.into_iter().map(|m| m.name).collect();
    names.sort_unstable();
    Ok(names)
}

/// The names of the teams `query` returns, sorted.
pub async fn team_names(query: Builder<Team>) -> laravel::Result<Vec<String>> {
    let mut names: Vec<String> = query.get().await?.into_iter().map(|t| t.name).collect();
    names.sort_unstable();
    Ok(names)
}

// --- joinRelationship --------------------------------------------------------------------------

pub async fn belongs_to_joins_the_owner() -> laravel::Result<()> {
    let query = Post::query()
        .join_relationship(join::user())
        .filter(db::col("users.name").eq("Ann"));
    assert_eq!(sorted_ids(query).await?, [1, 2]);
    Ok(())
}

pub async fn has_many_joins_every_child() -> laravel::Result<()> {
    let query = User::query().join_relationship(join::posts());
    assert_eq!(sorted_ids(query).await?, [1, 1, 2, 3, 4]);

    let query = User::query()
        .join_relationship(join::posts())
        .filter(db::col("posts.title").eq("Rust"));
    assert_eq!(sorted_ids(query).await?, [1]);
    Ok(())
}

pub async fn has_one_joins_the_child() -> laravel::Result<()> {
    let query = User::query()
        .join_relationship(join::profile())
        .filter(db::col("user_profiles.city").eq("Porto"));
    assert_eq!(sorted_ids(query).await?, [3]);
    Ok(())
}

pub async fn nested_relations_join_in_order() -> laravel::Result<()> {
    let query = User::query()
        .join_relationship(join::posts().then(join::comments()))
        .filter(db::col("comments.votes").ge(5));
    assert_eq!(sorted_ids(query).await?, [1, 1, 3]);

    let query = Country::query()
        .join_relationship(join::country_posts().then(join::comments()))
        .filter(db::col("comments.votes").ge(5));
    assert_eq!(sorted_ids(query).await?, [1, 1, 2]);
    Ok(())
}

pub async fn belongs_to_many_joins_the_join_table() -> laravel::Result<()> {
    let query = Post::query()
        .join_relationship(join::tags())
        .filter(db::col("tags.name").eq("rust"));
    assert_eq!(sorted_ids(query).await?, [1, 2]);

    let featured = join::tags().on_intermediate(|join| {
        let featured = join.column("featured");
        join.filter(featured.eq(true))
    });
    let query = Post::query().join_relationship(featured);
    assert_eq!(sorted_ids(query).await?, [1, 3]);
    Ok(())
}

pub async fn has_many_through_joins_the_intermediate_table() -> laravel::Result<()> {
    let query = Country::query().join_relationship(join::country_posts());
    assert_eq!(sorted_ids(query).await?, [1, 1, 1, 2, 2]);

    let query =
        Country::query().join_relationship(join::country_posts().intermediate_soft_deletes());
    assert_eq!(sorted_ids(query).await?, [1, 1, 1, 2]);

    let query = Country::query().join_relationship(
        join::country_posts()
            .intermediate_soft_deletes()
            .soft_deletes(),
    );
    assert_eq!(sorted_ids(query).await?, [1, 1, 1]);
    Ok(())
}

pub async fn morph_many_joins_the_parents_type() -> laravel::Result<()> {
    let query = Post::query().join_relationship(join::post_images());
    assert_eq!(sorted_ids(query).await?, [1, 3]);

    let query = User::query().join_relationship(join::user_images());
    assert_eq!(sorted_ids(query).await?, [2]);
    Ok(())
}

pub async fn morph_to_joins_one_morphable_model() -> laravel::Result<()> {
    let query = Image::query().join_relationship(join::imageable_post());
    assert_eq!(sorted_ids(query).await?, [1, 2]);

    let query = Image::query()
        .join_relationship(join::imageable_post())
        .filter(db::col("posts.title").eq("Joins"));
    assert_eq!(sorted_ids(query).await?, [2]);
    Ok(())
}

pub async fn morph_to_many_joins_the_polymorphic_join_table() -> laravel::Result<()> {
    let query = User::query().join_relationship(join::user_tags());
    assert_eq!(sorted_ids(query).await?, [1, 3]);

    let query = User::query()
        .join_relationship(join::user_tags())
        .filter(db::col("tags.name").eq("php"));
    assert_eq!(sorted_ids(query).await?, [3]);

    let query = Tag::query().join_relationship(join::tagged_users());
    assert_eq!(sorted_ids(query).await?, [1, 2]);

    let query = Tag::query().join_relationship(join::tagged_posts());
    assert_eq!(sorted_ids(query).await?, [1]);
    Ok(())
}

pub async fn callbacks_add_join_conditions() -> laravel::Result<()> {
    let drafts = join::posts().on(|join| {
        let published = join.qualify(Post::published);
        join.filter(published.eq(false))
    });
    assert_eq!(
        sorted_ids(User::query().join_relationship(drafts)).await?,
        [1]
    );

    let nested = join::posts().then(join::comments().on(|join| {
        let votes = join.qualify(Comment::votes);
        join.filter(votes.gt(4))
    }));
    assert_eq!(
        sorted_ids(User::query().join_relationship(nested)).await?,
        [1, 1, 3]
    );
    Ok(())
}

pub async fn relation_conditions_apply_unless_disabled() -> laravel::Result<()> {
    let query = Post::query().join_relationship(join::approved_comments());
    assert_eq!(sorted_ids(query).await?, [1, 2, 3, 4]);

    let query = Post::query()
        .join_relationship(join::approved_comments())
        .filter(db::col("comments.id").eq(2));
    assert_eq!(sorted_ids(query).await?, [0_i64; 0]);

    let query = Post::query()
        .join_relationship(join::approved_comments().without_extra_conditions())
        .filter(db::col("comments.id").eq(2));
    assert_eq!(sorted_ids(query).await?, [1]);
    Ok(())
}

pub async fn scopes_apply_inside_joins() -> laravel::Result<()> {
    assert_eq!(
        sorted_ids(Post::query().scope(published)).await?,
        [1, 3, 4, 5]
    );

    let query = User::query().join_relationship(join::posts().on(|join| join.scope(published)));
    assert_eq!(sorted_ids(query).await?, [1, 2, 3, 4]);

    let aliased = join::posts().alias("p").on(|join| join.scope(published));
    let query = User::query()
        .join_relationship(aliased)
        .filter(db::col("p.title").eq("Hello"));
    assert_eq!(sorted_ids(query).await?, [1]);
    Ok(())
}

pub async fn soft_deleted_rows_are_skipped() -> laravel::Result<()> {
    let query = User::query().join_relationship(join::posts().soft_deletes());
    assert_eq!(sorted_ids(query).await?, [1, 1, 2, 4]);

    let query =
        User::query().join_relationship(join::posts().soft_deletes().on(JoinClause::with_trashed));
    assert_eq!(sorted_ids(query).await?, [1, 1, 2, 3, 4]);

    let query =
        User::query().join_relationship(join::posts().soft_deletes().on(JoinClause::only_trashed));
    assert_eq!(sorted_ids(query).await?, [3]);

    let query = Post::query().join_relationship(join::user().soft_deletes_column("deleted_at"));
    assert_eq!(sorted_ids(query).await?, [1, 2, 3, 4]);

    let query =
        User::query().join_relationship(join::posts().soft_deletes().without_extra_conditions());
    assert_eq!(sorted_ids(query).await?, [1, 1, 2, 3, 4]);
    Ok(())
}

pub async fn aliases_name_the_joined_tables() -> laravel::Result<()> {
    let author = join::user().alias("author").on(|join| {
        let name = join.qualify(User::name);
        join.filter(name.eq("Bob"))
    });
    assert_eq!(
        sorted_ids(Post::query().join_relationship(author)).await?,
        [3]
    );

    // A category joined to its parent category reads the same table twice.
    let query = Category::query().join_relationship(join::parent().alias("parents").on(|join| {
        let title = join.qualify(Category::title);
        join.filter(title.eq("News"))
    }));
    assert_eq!(sorted_ids(query).await?, [2]);

    let query =
        Post::query().join_relationship(join::tags().intermediate_alias("pivot").alias("t").on(
            |join| {
                let name = join.qualify(Tag::name);
                join.filter(name.eq("php"))
            },
        ));
    assert_eq!(sorted_ids(query).await?, [3]);
    Ok(())
}

pub async fn using_alias_generates_aliases() -> laravel::Result<()> {
    let query = Category::query().join_relationship_using_alias(join::parent());
    assert_eq!(sorted_ids(query).await?, [2]);

    // The same relation twice, each under its own alias.
    let query = User::query()
        .join_relationship_using_alias(join::posts())
        .join_relationship_using_alias(join::posts());
    assert_eq!(sorted_ids(query).await?, [1, 1, 1, 1, 2, 3, 4]);

    let query = Post::query().left_join_relationship_using_alias(join::tags());
    assert_eq!(sorted_ids(query).await?, [1, 2, 3, 4, 5]);

    let query = Post::query().right_join_relationship_using_alias(join::user());
    assert_eq!(sorted_ids(query).await?, [1, 2, 3, 4, 5]);
    Ok(())
}

pub async fn join_types_keep_their_rows() -> laravel::Result<()> {
    let query = User::query()
        .left_join_relationship(join::profile())
        .filter(db::col("user_profiles.id").is_null());
    assert_eq!(sorted_ids(query).await?, [4]);

    let query = User::query()
        .join_relationship(join::profile().on(JoinClause::left))
        .filter(db::col("user_profiles.id").is_null());
    assert_eq!(sorted_ids(query).await?, [4]);

    let query = User::query().right_join_relationship(join::profile());
    assert_eq!(sorted_ids(query).await?, [1, 2, 3]);

    let query = User::query().left_join_relationship(join::profile().on(JoinClause::inner));
    assert_eq!(sorted_ids(query).await?, [1, 2, 3]);
    Ok(())
}

pub async fn a_relation_joined_before_is_not_joined_again() -> laravel::Result<()> {
    let query = User::query()
        .join_relationship(join::posts())
        .join_relationship(join::posts().then(join::comments()));
    assert_eq!(sorted_ids(query).await?, [1, 1, 1, 2, 3]);

    let query = User::query()
        .join_relationship(join::posts())
        .order_by_power_joins(join::posts(), Post::title, Direction::Asc);
    assert_eq!(ids(query).await?, [3, 4, 1, 2, 1]);
    Ok(())
}

pub async fn other_relations_over_one_table_are_joined_again() -> laravel::Result<()> {
    // Same table and keys, other conditions: a second join, which fails without an alias
    // instead of reading the approved comments as all of them.
    let query = Post::query()
        .join_relationship(join::approved_comments())
        .join_relationship(join::comments());
    assert!(ids(query).await.is_err());

    let query = Post::query()
        .join_relationship(join::approved_comments())
        .order_by_power_joins_count(
            join::comments().alias("all_comments"),
            Comment::id,
            Direction::Desc,
        );
    // Post 1 has one approved comment of two; the others have one comment each.
    let mut posts = ids(query).await?;
    assert_eq!(posts.first(), Some(&1));
    posts.sort_unstable();
    assert_eq!(posts, [1, 2, 3, 4]);

    // The same condition with the same bound value is the same join, joined once.
    let query = Post::query()
        .join_relationship(join::approved_comments())
        .order_by_power_joins_count(join::approved_comments(), Comment::id, Direction::Desc);
    assert_eq!(sorted_ids(query).await?, [1, 2, 3, 4]);

    // The same condition with another bound value is another join.
    let published = |value: bool| {
        join::posts().on(move |join| {
            let published = join.qualify(Post::published);
            join.filter(published.eq(value))
        })
    };
    let query = User::query()
        .join_relationship(published(true))
        .join_relationship(published(false));
    assert!(ids(query).await.is_err());

    // Ann has a published post and a draft.
    let query = User::query()
        .join_relationship(published(true))
        .join_relationship(published(false).alias("drafts"));
    assert_eq!(sorted_ids(query).await?, [1]);

    // Existence queries add their own join, as `powerJoinHas` does.
    let query = Post::query()
        .join_relationship(join::comments())
        .power_join_doesnt_have(join::comments());
    assert!(ids(query).await.is_err());

    let query = Post::query()
        .left_join_relationship(join::comments())
        .power_join_doesnt_have(join::comments().alias("all_comments"));
    assert_eq!(sorted_ids(query).await?, [5]);
    Ok(())
}

// --- powerJoinHas ------------------------------------------------------------------------------

pub async fn power_join_has_keeps_models_with_related_rows() -> laravel::Result<()> {
    assert_eq!(
        sorted_ids(User::query().power_join_has(join::posts())).await?,
        [1, 2, 3, 4]
    );
    assert_eq!(
        sorted_ids(User::query().power_join_has(join::profile())).await?,
        [1, 2, 3]
    );

    let comments = join::posts().then(join::comments());
    assert_eq!(
        sorted_ids(User::query().power_join_has(comments)).await?,
        [1, 2, 3]
    );

    let comments = join::posts().then(join::comments().soft_deletes());
    assert_eq!(
        sorted_ids(User::query().power_join_has(comments)).await?,
        [1, 3]
    );

    assert_eq!(
        sorted_ids(Post::query().power_join_has(join::tags())).await?,
        [1, 2, 3]
    );
    assert_eq!(
        sorted_ids(Post::query().power_join_has(join::post_images())).await?,
        [1, 3]
    );
    Ok(())
}

pub async fn power_join_has_counts_related_rows() -> laravel::Result<()> {
    let query = User::query().power_join_has_count(join::posts(), |count| count.ge(2));
    assert_eq!(sorted_ids(query).await?, [1]);

    let query = Post::query().power_join_has_count(join::comments(), |count| count.eq(1));
    assert_eq!(sorted_ids(query).await?, [2, 3, 4]);
    Ok(())
}

pub async fn power_join_where_has_filters_related_rows() -> laravel::Result<()> {
    let query = User::query().power_join_where_has(join::posts(), |join| {
        let published = join.qualify(Post::published);
        join.filter(published.eq(false))
    });
    assert_eq!(sorted_ids(query).await?, [1]);

    let query = User::query().power_join_where_has(join::posts(), |join| join.scope(published));
    assert_eq!(sorted_ids(query).await?, [1, 2, 3, 4]);
    Ok(())
}

pub async fn power_join_doesnt_have_keeps_models_without_related_rows() -> laravel::Result<()> {
    let query = User::query().power_join_doesnt_have(join::profile());
    assert_eq!(sorted_ids(query).await?, [4]);

    let query = User::query().power_join_doesnt_have(join::posts().then(join::comments()));
    assert_eq!(sorted_ids(query).await?, [4]);

    let comments = join::posts().then(join::comments().soft_deletes());
    let query = User::query().power_join_doesnt_have(comments);
    assert_eq!(sorted_ids(query).await?, [2, 4]);

    let query = Post::query().power_join_doesnt_have(join::comments());
    assert_eq!(sorted_ids(query).await?, [5]);
    Ok(())
}

// --- orderByPowerJoins -------------------------------------------------------------------------

pub async fn order_by_power_joins_orders_by_a_related_column() -> laravel::Result<()> {
    let query = Post::query()
        .order_by_power_joins(join::user(), User::name, Direction::Desc)
        .order_by(Post::id);
    assert_eq!(ids(query).await?, [5, 4, 3, 1, 2]);

    let query =
        User::query().order_by_power_joins(join::profile(), UserProfile::city, Direction::Asc);
    assert_eq!(ids(query).await?, [1, 3, 2]);

    let query = User::query().order_by_power_joins(
        join::posts().then(join::comments()),
        Comment::votes,
        Direction::Desc,
    );
    assert_eq!(ids(query).await?, [1, 3, 1, 1, 2]);

    let query =
        User::query().order_by_power_joins(join::posts().alias("p"), Post::title, Direction::Asc);
    assert_eq!(ids(query).await?, [3, 4, 1, 2, 1]);
    Ok(())
}

pub async fn order_by_left_power_joins_keeps_models_without_related_rows() -> laravel::Result<()> {
    let query =
        User::query().order_by_left_power_joins(join::profile(), UserProfile::city, Direction::Asc);
    assert_eq!(sorted_ids(query).await?, [1, 2, 3, 4]);
    Ok(())
}

pub async fn order_by_power_joins_aggregates() -> laravel::Result<()> {
    let count = Post::query()
        .order_by_power_joins_count(join::comments(), Comment::id, Direction::Desc)
        .order_by(Post::id);
    assert_eq!(ids(count).await?, [1, 2, 3, 4]);

    let left_count = Post::query()
        .order_by_left_power_joins_count(join::comments(), Comment::id, Direction::Desc)
        .order_by(Post::id);
    assert_eq!(ids(left_count).await?, [1, 2, 3, 4, 5]);

    let sum =
        Post::query().order_by_power_joins_sum(join::comments(), Comment::votes, Direction::Desc);
    assert_eq!(ids(sum).await?, [2, 1, 4, 3]);

    let avg =
        Post::query().order_by_power_joins_avg(join::comments(), Comment::votes, Direction::Desc);
    assert_eq!(ids(avg).await?, [2, 4, 1, 3]);

    let min =
        Post::query().order_by_power_joins_min(join::comments(), Comment::votes, Direction::Asc);
    assert_eq!(ids(min).await?, [3, 1, 4, 2]);

    let max =
        Post::query().order_by_power_joins_max(join::comments(), Comment::votes, Direction::Desc);
    assert_eq!(ids(max).await?, [2, 4, 1, 3]);

    let users = User::query().order_by_power_joins_sum(
        join::posts().then(join::comments()),
        Comment::votes,
        Direction::Desc,
    );
    assert_eq!(ids(users).await?, [1, 3, 2]);

    // Left joins keep post 5, whose aggregate is NULL. Databases sort NULL differently, so
    // only the rows are compared.
    for query in [
        Post::query().order_by_left_power_joins_sum(
            join::comments(),
            Comment::votes,
            Direction::Desc,
        ),
        Post::query().order_by_left_power_joins_avg(
            join::comments(),
            Comment::votes,
            Direction::Desc,
        ),
        Post::query().order_by_left_power_joins_min(
            join::comments(),
            Comment::votes,
            Direction::Desc,
        ),
        Post::query().order_by_left_power_joins_max(
            join::comments(),
            Comment::votes,
            Direction::Desc,
        ),
    ] {
        assert_eq!(sorted_ids(query).await?, [1, 2, 3, 4, 5]);
    }
    Ok(())
}

// --- ULID keys --------------------------------------------------------------------------------

/// laravel-rust binds a `Ulid` in lowercase since 0.4. Joins compare key columns, so keys written in
/// one case join, uppercase keys stored by 0.3 included, and a `Ulid` in a join condition matches
/// lowercase keys. A lowercase foreign key written since 0.4 to an uppercase key stored by 0.3, or a
/// `Ulid` compared with that key, only matches where text comparisons ignore case (MySQL's default
/// collations): the README's upgrade notes say to lowercase stored keys.
///
/// Whether the database ignores case depends on the column's collation, not on the driver, so the
/// scenario asks the database: a lowercase `Ulid` finds the uppercase key only where it does. The
/// join compares columns with the same collation, so it follows the same comparison.
pub async fn ulid_keys_join() -> laravel::Result<()> {
    let old = Team::query().filter(Team::id.eq(ulid(OLD)));
    let ignores_case = match team_names(old).await?.as_slice() {
        [] => false,
        [name] if name == "Old" => true,
        other => panic!("unexpected teams for Old's key: {other:?}"),
    };
    if db::default_connection()?.driver() == db::Driver::Sqlite {
        assert!(!ignores_case, "SQLite compares text by case");
    }

    let query = Member::query().join_relationship(join::team());
    let expected: &[&str] = if ignores_case {
        &["Ana", "Bea", "Cal", "Dan", "Eve"]
    } else {
        &["Ana", "Bea", "Cal", "Eve"]
    };
    assert_eq!(member_names(query).await?, expected);

    let red = ulid(RED);
    let query = Member::query().join_relationship(join::team().on(move |join| {
        let id = join.qualify(Team::id);
        join.filter(id.eq(red))
    }));
    assert_eq!(member_names(query).await?, ["Ana", "Bea", "Eve"]);

    let query = Team::query().power_join_has_count(join::members(), |count| count.ge(2));
    let expected: &[&str] = if ignores_case {
        &["Old", "Red"]
    } else {
        &["Red"]
    };
    assert_eq!(team_names(query).await?, expected);

    let query =
        Team::query().order_by_power_joins_count(join::members(), Member::id, Direction::Desc);
    let teams: Vec<String> = query.get().await?.into_iter().map(|t| t.name).collect();
    // Red has three members and Old at most two, so the order holds on every database.
    assert_eq!(teams, ["Red", "Old"]);
    Ok(())
}

// --- laravel-rust 0.5 --------------------------------------------------------------------------

/// laravel-rust updates and deletes through a joined model query by the keys it selects, so a
/// model that a join repeats is written once.
pub async fn writes_through_joins_change_the_matching_rows() -> laravel::Result<()> {
    let of = |name: &'static str| {
        join::comment_post().then(join::user().on(move |join| {
            let column = join.qualify(User::name);
            join.filter(column.eq(name))
        }))
    };

    // Ann has two posts, so the join repeats her.
    let query = User::query()
        .join_relationship(join::posts())
        .filter(User::name.eq("Ann"));
    assert_eq!(
        query
            .update_values(Values::new().set("name", "Zoe"))
            .await?,
        1
    );
    let renamed = User::query().filter(User::name.eq("Zoe"));
    assert_eq!(sorted_ids(renamed).await?, [1]);

    let query = Comment::query().join_relationship(of("Zoe"));
    assert_eq!(query.increment(Comment::votes, 10).await?, 3);
    let query = Comment::query().order_by(Comment::id).get().await?;
    let votes: Vec<i64> = query.iter().map(|comment| comment.votes).collect();
    assert_eq!(votes, [13, 15, 20, 1, 7]);

    let query = Comment::query().join_relationship(of("Bob"));
    assert_eq!(query.delete().await?, 1);
    assert_eq!(sorted_ids(Comment::query()).await?, [1, 2, 3, 5]);
    Ok(())
}

const WINE: &str = "Napa Valley wineries";
const RUST: &str = "Rust web framework";
const DIMENSIONS: usize = 8;

/// The embedding of `text`, as the fake of [`embedded_chapters`] gives it.
fn embedding(text: &str) -> Vector {
    Vector::from(ai::fake_embedding_for(text, DIMENSIONS).to_vec())
}

/// The `chapters` table with pgvector, and the fake that embeds the texts of the searches:
/// chapters 1 and 3, of posts 1 and 3, are about wine; 2, 4 and 5, of posts 2, 4 and 1, about
/// Rust.
async fn embedded_chapters() -> laravel::Result<ai::EmbeddingsFake> {
    let connection = db::default_connection()?;
    for sql in [
        "create extension if not exists vector",
        "create table chapters (id bigint primary key, post_id bigint not null, \
         embedding vector(8) not null)",
    ] {
        connection.query(sql).unprepared().await?;
    }
    let chapters = [
        (1, 1, WINE),
        (2, 2, RUST),
        (3, 3, WINE),
        (4, 4, RUST),
        (5, 1, RUST),
    ];
    insert(
        "chapters",
        chapters
            .into_iter()
            .map(|(id, post, text)| {
                Values::new()
                    .set("id", id)
                    .set("post_id", post)
                    .set("embedding", db::vector(embedding(text)))
            })
            .collect(),
    )
    .await?;
    Ok(ai::fake_embeddings().reply_with(|request| {
        request
            .texts()
            .into_iter()
            .map(|text| ai::fake_embedding_for(text, DIMENSIONS))
            .collect::<Vec<_>>()
    }))
}

/// Whether the chapter's embedding `column` is about `text`.
fn about(column: Expr, text: &str) -> Condition {
    column.cosine_distance(text).le(0.1)
}

/// The chapters of a post about `text`, a condition of the join.
fn chapters_about(text: &'static str) -> PowerRelation<Post, Chapter> {
    join::chapters().on(move |join| {
        let embedding = join.qualify(Chapter::embedding);
        join.filter(about(embedding, text))
    })
}

fn has_vectors() -> laravel::Result<bool> {
    Ok(db::default_connection()?.driver() == db::Driver::Postgres)
}

/// laravel-rust 0.5 keeps a text given to `similar_to` or `cosine_distance` out of the SQL and
/// its bindings until the query runs. It must reach the database from a join's condition and
/// next to one, in its place among the other bindings. Only PostgreSQL has vectors here.
pub async fn searches_by_text() -> laravel::Result<()> {
    if !has_vectors()? {
        return Ok(());
    }
    let fake = embedded_chapters().await?;
    let none: [i64; 0] = [];

    for (text, joined, published_authors, without) in [
        (WINE, vec![1, 2], vec![1, 2], vec![3, 4]),
        (RUST, vec![1, 1, 3], vec![1, 3], vec![2, 4]),
    ] {
        let path = || join::posts().then(chapters_about(text));
        // In the last join of a path, with bindings before and after it.
        let nested = join::posts()
            .on(|join| {
                let title = join.qualify(Post::title);
                join.filter(title.ne("Ghost"))
            })
            .then(chapters_about(text));
        let query = User::query()
            .filter(User::id.lt(100))
            .join_relationship(nested)
            .filter(User::name.ne("Nobody"));
        assert_eq!(sorted_ids(query).await?, joined, "nested: {text}");

        // In a scope, under an alias, before another bound condition of the same join.
        let scoped = join::posts().on(|join| join.scope(published)).then(
            chapters_about(text).alias("c").on(|join| {
                let id = join.qualify(Chapter::id);
                join.filter(id.gt(0))
            }),
        );
        let query = User::query().join_relationship(scoped);
        assert_eq!(sorted_ids(query).await?, published_authors, "alias: {text}");

        // In a relation's own condition.
        let constrained = join::chapters().constrain(move |join| {
            let embedding = join.qualify(Chapter::embedding);
            join.filter(about(embedding, text))
        });
        let query = User::query().join_relationship(join::posts().then(constrained));
        assert_eq!(sorted_ids(query).await?, joined, "constrain: {text}");

        // In existence queries, before the `having` binding.
        let query = User::query().power_join_has(path());
        let mut having = joined.clone();
        having.dedup();
        assert_eq!(sorted_ids(query).await?, having, "has: {text}");
        let query =
            User::query().power_join_where_has(join::posts().then(join::chapters()), move |join| {
                let embedding = join.qualify(Chapter::embedding);
                join.filter(about(embedding, text))
            });
        assert_eq!(sorted_ids(query).await?, having, "where_has: {text}");
        let query = User::query().power_join_doesnt_have(path());
        assert_eq!(sorted_ids(query).await?, without, "doesnt_have: {text}");
        let query = User::query().power_join_has_count(path(), |count| count.ge(2));
        let twice: &[i64] = if text == RUST { &[1] } else { &none };
        assert_eq!(sorted_ids(query).await?, twice, "has_count: {text}");

        // In the joins of an ordering by an aggregate.
        let query = User::query()
            .order_by_power_joins_count(path(), Chapter::id, Direction::Desc)
            .order_by(User::id);
        assert_eq!(ids(query).await?, having, "count: {text}");

        // In the query's own filter and ordering, after a join with bindings.
        let titled = join::chapter_post().on(|join| {
            let title = join.qualify(Post::title);
            join.filter(title.ne("Deleted"))
        });
        let query = Chapter::query()
            .join_relationship(titled)
            .similar_to(Chapter::embedding, text, 0.9)
            .order_by(Chapter::id);
        let chapters: &[i64] = if text == RUST { &[2, 5] } else { &[1, 3] };
        assert_eq!(ids(query).await?, chapters, "similar_to: {text}");
    }

    // Two texts in one query, each in its place: one in the join, the other in the ordering.
    let query = Post::query()
        .join_relationship(join::chapters().on(|join| {
            let embedding = join.qualify(Chapter::embedding);
            join.filter(about(embedding.clone(), WINE) | about(embedding, RUST))
        }))
        .filter(Post::user_id.eq(1))
        .order_by(db::col("chapters.embedding").cosine_distance(WINE))
        .order_by(Post::id);
    assert_eq!(ids(query).await?, [1, 1, 2]);

    // In the subquery of an update, after the values it sets.
    let query = Post::query().join_relationship(chapters_about(RUST));
    let values = Values::new().set("title", "About Rust");
    assert_eq!(query.update_values(values).await?, 3);
    let updated = Post::query().filter(Post::title.eq("About Rust"));
    assert_eq!(sorted_ids(updated).await?, [1, 2, 4]);

    // Building joins, and comparing them, embeds nothing.
    let unused = "Never searched";
    let _ = Post::query()
        .join_relationship(chapters_about(unused))
        .join_relationship(chapters_about(unused).alias("other"));
    fake.assert_generated(|request| request.contains(WINE));
    fake.assert_not_generated(|request| request.contains(unused));
    Ok(())
}

/// A text leaves the same SQL and the same empty binding as any other text until the query runs,
/// so joins with texts can't be told apart: they are joined again, which fails without an alias,
/// instead of reading the rows of the first text as those of the second.
pub async fn joins_with_texts_are_joined_again() -> laravel::Result<()> {
    if !has_vectors()? {
        return Ok(());
    }
    let _fake = embedded_chapters().await?;
    let joins = |query: &Builder<Post>| -> laravel::Result<usize> {
        Ok(query.to_sql()?.text().matches(" join ").count())
    };

    for (first, second) in [(WINE, RUST), (RUST, WINE), (WINE, WINE)] {
        let query = Post::query()
            .join_relationship(chapters_about(first))
            .join_relationship(chapters_about(second));
        assert_eq!(joins(&query)?, 2, "{first}, {second}");
        assert!(ids(query).await.is_err(), "{first}, {second}");
    }

    // Under its own alias each join reads its own text: post 1 has a chapter about each.
    let query = Post::query()
        .join_relationship(chapters_about(WINE))
        .join_relationship(chapters_about(RUST).alias("rust"));
    assert_eq!(sorted_ids(query).await?, [1]);

    // Joins without texts are still joined once, next to a join and a filter with them.
    let query = Post::query()
        .join_relationship(join::user())
        .join_relationship(chapters_about(RUST))
        .filter(about(db::col("chapters.embedding"), RUST))
        .order_by_power_joins(join::user(), User::name, Direction::Desc)
        .order_by(Post::id);
    assert_eq!(joins(&query)?, 2);
    assert_eq!(ids(query).await?, [4, 1, 2]);

    // So is a join with an embedding, whose numbers are bound.
    let embedded = |text: &'static str| {
        join::chapters().on(move |join| {
            let column = join.qualify(Chapter::embedding);
            join.filter(column.cosine_distance(embedding(text)).le(0.1))
        })
    };
    let query = Post::query()
        .join_relationship(embedded(RUST))
        .order_by_power_joins(embedded(RUST), Chapter::id, Direction::Desc);
    assert_eq!(joins(&query)?, 1);
    assert_eq!(ids(query).await?, [1, 4, 2]);
    let query = Post::query()
        .join_relationship(embedded(RUST))
        .join_relationship(embedded(WINE));
    assert_eq!(joins(&query)?, 2);
    Ok(())
}

/// Declares one test per scenario, on the application that `app` builds.
#[macro_export]
macro_rules! scenario_tests {
    ($(#[$attribute:meta])* app = $app:path) => {
        $crate::scenario_tests!(
            [$(#[$attribute])*] app = $app;
            belongs_to_joins_the_owner,
            has_many_joins_every_child,
            has_one_joins_the_child,
            nested_relations_join_in_order,
            belongs_to_many_joins_the_join_table,
            has_many_through_joins_the_intermediate_table,
            morph_many_joins_the_parents_type,
            morph_to_joins_one_morphable_model,
            morph_to_many_joins_the_polymorphic_join_table,
            callbacks_add_join_conditions,
            relation_conditions_apply_unless_disabled,
            scopes_apply_inside_joins,
            soft_deleted_rows_are_skipped,
            aliases_name_the_joined_tables,
            using_alias_generates_aliases,
            join_types_keep_their_rows,
            a_relation_joined_before_is_not_joined_again,
            other_relations_over_one_table_are_joined_again,
            power_join_has_keeps_models_with_related_rows,
            power_join_has_counts_related_rows,
            power_join_where_has_filters_related_rows,
            power_join_doesnt_have_keeps_models_without_related_rows,
            order_by_power_joins_orders_by_a_related_column,
            order_by_left_power_joins_keeps_models_without_related_rows,
            order_by_power_joins_aggregates,
            ulid_keys_join,
            writes_through_joins_change_the_matching_rows,
            searches_by_text,
            joins_with_texts_are_joined_again,
        );
    };
    ($attributes:tt app = $app:path; $($scenario:ident),+ $(,)?) => {
        $($crate::scenario_tests!(@one $attributes $app, $scenario);)+
    };
    (@one [$($attribute:tt)*] $app:path, $scenario:ident) => {
        #[laravel::test(app = $app)]
        $($attribute)*
        async fn $scenario() -> laravel::Result<()> {
            common::$scenario().await
        }
    };
}
