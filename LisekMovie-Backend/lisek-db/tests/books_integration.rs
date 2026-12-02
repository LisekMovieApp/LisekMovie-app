//! Faza 33: audiobooks and e-books edited by hand. An edited field, a
//! cover chosen by hand, chapters set by hand and files placed by hand in
//! a book all survive the next scan; "Przywróć z pliku" brings the file's
//! value back. Opt-in: see `common/mod.rs`.

use lisek_db::audiobooks::{self as ab, AudiobookEdit};
use lisek_db::book_edit::{self, BookTable};
use lisek_db::ebooks::{self as eb, EbookEdit};
use sqlx::PgPool;
use uuid::Uuid;

mod common;
use common::TestDb;

async fn library(pool: &PgPool, name: &str, kind: &str) -> Uuid {
    lisek_db::create_library(pool, name, kind, &["/books".to_string()], false).await.unwrap().id
}

fn audiobook() -> ab::BookInput {
    ab::BookInput {
        source_path: "/books/Prus - Lalka".into(),
        title: "Lalka".into(),
        author: Some("Bolesław Prus".into()),
        narrator: Some("Jan Lektor".into()),
        year: Some(1890),
        language: Some("pl".into()),
        duration_seconds: 300.0,
        files: vec![ab::FileInput { file_path: "/books/Prus - Lalka/01.mp3".into(), duration_seconds: 300.0, tags: serde_json::json!({}), ..Default::default() }],
        chapters: vec![("Rozdział 1".into(), 0.0), ("Rozdział 2".into(), 150.0)],
        ..Default::default()
    }
}

#[tokio::test]
async fn audiobook_edits_survive_a_scan_and_come_back_from_the_file() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let lib = library(pool, "Audiobooki", "audiobooks").await;
    ab::persist(pool, lib, &[audiobook()]).await.unwrap();
    let id = ab::books(pool, Uuid::nil(), lib, None, "", "title").await.unwrap()[0].id;

    // Only the changed fields are locked.
    let mut form = AudiobookEdit { title: "Lalka (wyd. krytyczne)".into(), author: Some("Bolesław Prus".into()), narrator: Some("Anna Lektorka".into()), year: Some(1890), language: Some("pl".into()), ..Default::default() };
    let (_, locked) = ab::edit(pool, id, &form, &[]).await.unwrap().unwrap();
    assert_eq!(locked, ["title", "narrator"]);

    // A cover and chapters set by hand.
    assert!(book_edit::set_custom_cover(pool, BookTable::Audiobooks, id, b"\xff\xd8jpeg", "image/jpeg").await.unwrap());
    assert!(ab::save_chapters(pool, id, &[("Wstęp".into(), 0.0), ("Część I".into(), 100.0), ("Część II".into(), 200.0)]).await.unwrap());

    // The next scan changes the file's tags: locked fields stay, the rest follows.
    let mut rescanned = audiobook();
    rescanned.title = "Lalka (tag)".into();
    rescanned.narrator = Some("Inny Lektor".into());
    rescanned.year = Some(1891);
    rescanned.chapters = vec![("Tag 1".into(), 0.0)];
    ab::persist(pool, lib, &[rescanned]).await.unwrap();
    let book = ab::book(pool, Uuid::nil(), id).await.unwrap().unwrap();
    assert_eq!((book.title.as_str(), book.narrator.as_deref(), book.year), ("Lalka (wyd. krytyczne)", Some("Anna Lektorka"), Some(1891)));
    assert!(book.custom_cover && book.has_cover && book.chapters_locked);
    assert_eq!(book_edit::custom_cover(pool, BookTable::Audiobooks, id).await.unwrap().unwrap().0, b"\xff\xd8jpeg");
    assert_eq!(ab::chapters(pool, id).await.unwrap().len(), 3, "chapters set by hand stay");

    // "Przywróć z pliku": the title from the last scan, unlocked.
    form.title = book.title.clone();
    form.year = book.year;
    let (stored, locked) = ab::edit(pool, id, &form, &["title".into()]).await.unwrap().unwrap();
    assert_eq!(stored.title, "Lalka (tag)");
    assert_eq!(locked, ["narrator"]);
    // The chapters from the file again; the automatic cover again.
    assert!(ab::restore_chapters(pool, id).await.unwrap());
    let chapters = ab::chapters(pool, id).await.unwrap();
    assert_eq!(chapters.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["Tag 1"]);
    assert!(book_edit::clear_custom_cover(pool, BookTable::Audiobooks, id).await.unwrap());
    let book = ab::book(pool, Uuid::nil(), id).await.unwrap().unwrap();
    assert!(!book.custom_cover && !book.chapters_locked);
    assert!(ab::edit(pool, Uuid::new_v4(), &form, &[]).await.unwrap().is_none());
    db.drop().await;
}

fn ebook(key: &str, title: &str, files: &[(&str, &str)]) -> eb::BookInput {
    eb::BookInput {
        book_key: key.into(),
        title: title.into(),
        author: Some("Bolesław Prus".into()),
        publisher: Some("PIW".into()),
        files: files.iter().map(|(p, f)| eb::FileInput { file_path: (*p).into(), format: (*f).into(), ..Default::default() }).collect(),
        ..Default::default()
    }
}

#[tokio::test]
async fn ebook_edits_formats_and_covers_survive_a_scan() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let lib = library(pool, "E-booki", "ebooks").await;
    let scan = || vec![ebook("prus|lalka", "Lalka", &[("/books/Lalka.epub", "epub"), ("/books/Lalka.pdf", "pdf")]), ebook("prus|lalka skan", "Lalka skan", &[("/books/skan/Lalka.djvu", "djvu")])];
    eb::persist(pool, lib, &scan()).await.unwrap();
    let books = eb::books(pool, Uuid::nil(), lib, None, "", "title").await.unwrap();
    let lalka = books.iter().find(|b| b.title == "Lalka").unwrap().id;
    let skan = books.iter().find(|b| b.title == "Lalka skan").unwrap().id;

    let form = EbookEdit { title: "Lalka".into(), author: Some("Bolesław Prus".into()), publisher: Some("Czytelnik".into()), genre: Some("Powieść".into()), ..Default::default() };
    let (_, locked) = eb::edit(pool, lalka, &form, &[]).await.unwrap().unwrap();
    assert_eq!(locked, ["publisher", "genre"]);

    // Merge the scan into Lalka, choose the PDF first, split the EPUB off.
    assert_eq!(eb::merge(pool, lalka, &[skan]).await.unwrap(), Some(1));
    assert!(eb::merge(pool, lalka, &[Uuid::new_v4()]).await.unwrap().is_none(), "unknown books are refused");
    let files = eb::files(pool, lalka).await.unwrap();
    assert_eq!(files.len(), 3);
    let pdf = files.iter().find(|f| f.format == "pdf").unwrap().id;
    let epub = files.iter().find(|f| f.format == "epub").unwrap().id;
    assert!(eb::set_default_file(pool, lalka, Some(pdf)).await.unwrap());
    assert!(!eb::set_default_file(pool, lalka, Some(Uuid::new_v4())).await.unwrap(), "a file of another book is refused");
    let alone = eb::split(pool, epub).await.unwrap().unwrap();
    assert!(book_edit::set_custom_cover(pool, BookTable::Ebooks, lalka, b"png", "image/png").await.unwrap());

    // The same files scanned again: everything placed by hand stays.
    eb::persist(pool, lib, &scan()).await.unwrap();
    let books = eb::books(pool, Uuid::nil(), lib, None, "", "title").await.unwrap();
    assert_eq!(books.len(), 2, "{books:?}");
    let kept = books.iter().find(|b| b.id == lalka).unwrap();
    assert_eq!((kept.publisher.as_deref(), kept.genre.as_deref(), kept.default_file_id), (Some("Czytelnik"), Some("Powieść"), Some(pdf)));
    assert!(kept.custom_cover);
    let mut formats = eb::files(pool, lalka).await.unwrap().into_iter().map(|f| f.format).collect::<Vec<_>>();
    formats.sort();
    assert_eq!(formats, ["djvu", "pdf"]);
    assert_eq!(eb::files(pool, alone).await.unwrap()[0].format, "epub");
    // The last file of a book cannot be split off.
    assert!(eb::split(pool, epub).await.unwrap().is_none());
    // Restore the publisher from the file.
    let (stored, locked) = eb::edit(pool, lalka, &form, &["publisher".into()]).await.unwrap().unwrap();
    assert_eq!((stored.publisher.as_deref(), locked), (Some("PIW"), vec!["genre".to_string()]));
    db.drop().await;
}
