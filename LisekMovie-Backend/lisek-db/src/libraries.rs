//! Library CRUD and the shared navigation order.

use chrono::{DateTime, Utc};
use uuid::Uuid;

use lisek_core::Library;
use lisek_library::LibraryType;

use crate::{DbError, PgPool};

/// The row shape a `libraries` SELECT comes back as.
type LibraryRow = (Uuid, String, String, i32, Vec<String>, bool, DateTime<Utc>, Option<String>, bool, String);

fn library_from_row(row: LibraryRow) -> Library {
    Library {
        id: row.0,
        name: row.1,
        library_type: row.2,
        sort_order: row.3,
        root_paths: row.4,
        save_metadata_in_media_folder: row.5,
        created_at: row.6,
        subtitle: row.7,
        subtitle_in_nav: row.8,
        added_date: row.9,
    }
}

/// Creates a new library, appended after every existing one in sort order.
/// `library_type` must be one of [`lisek_library::LibraryType`]'s canonical
/// DB strings (`"movies"` / `"tv_shows"`) — anything else comes back as
/// [`DbError::InvalidLibraryType`] before any query runs, so a typo from a
/// future caller can't silently create a library nothing can ever scan.
pub async fn create_library(
    pool: &PgPool,
    name: &str,
    library_type: &str,
    root_paths: &[String],
    save_metadata_in_media_folder: bool,
) -> Result<Library, DbError> {
    // Faza 20: `live_tv` libraries have no folders to scan (see `livetv`).
    if LibraryType::from_db_str(library_type).is_none() && library_type != crate::livetv::LIVE_TV {
        return Err(DbError::InvalidLibraryType(library_type.to_string()));
    }

    let next_sort_order: i32 =
        sqlx::query_scalar("SELECT COALESCE(MAX(sort_order) + 1, 0) FROM libraries")
            .fetch_one(pool)
            .await?;

    let row = sqlx::query_as::<_, LibraryRow>(
        r#"
        INSERT INTO libraries (name, library_type, sort_order, root_paths, save_metadata_in_media_folder)
        VALUES ($1, $2, $3, $4, $5)
        RETURNING id, name, library_type, sort_order, root_paths, save_metadata_in_media_folder, created_at, subtitle, subtitle_in_nav, added_date
        "#,
    )
    .bind(name)
    .bind(library_type)
    .bind(next_sort_order)
    .bind(root_paths)
    .bind(save_metadata_in_media_folder)
    .fetch_one(pool)
    .await?;

    Ok(library_from_row(row))
}

/// Every configured library, in the admin's chosen display order.
pub async fn list_libraries(pool: &PgPool) -> Result<Vec<Library>, DbError> {
    let rows = sqlx::query_as::<_, LibraryRow>(
        r#"
        SELECT id, name, library_type, sort_order, root_paths, save_metadata_in_media_folder, created_at, subtitle, subtitle_in_nav, added_date
        FROM libraries
        ORDER BY sort_order ASC, name ASC
        "#,
    )
    .fetch_all(pool)
    .await?;

    Ok(rows.into_iter().map(library_from_row).collect())
}

/// Looks up one library by id — used by the scan-trigger endpoint to read
/// its `root_paths` and `library_type` before walking the filesystem, and
/// its `save_metadata_in_media_folder` before enriching any item it finds.
pub async fn get_library(pool: &PgPool, library_id: Uuid) -> Result<Option<Library>, DbError> {
    let row = sqlx::query_as::<_, LibraryRow>(
        r#"
        SELECT id, name, library_type, sort_order, root_paths, save_metadata_in_media_folder, created_at, subtitle, subtitle_in_nav, added_date
        FROM libraries
        WHERE id = $1
        "#,
    )
    .bind(library_id)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(library_from_row))
}

/// Faza 28: a library's subtitle (already trimmed; `None` clears it) and
/// whether the navigation shows it. `false`: no such library.
pub async fn set_library_subtitle(pool: &PgPool, library_id: Uuid, subtitle: Option<&str>, in_nav: bool) -> Result<bool, DbError> {
    Ok(sqlx::query("UPDATE libraries SET subtitle = $2, subtitle_in_nav = $3 WHERE id = $1")
        .bind(library_id)
        .bind(subtitle)
        .bind(in_nav)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}

/// Deletes a library and, via `ON DELETE CASCADE`, every media item and
/// per-library provider override that belonged to it.
pub async fn delete_library(pool: &PgPool, library_id: Uuid) -> Result<(), DbError> {
    let result = sqlx::query("DELETE FROM libraries WHERE id = $1")
        .bind(library_id)
        .execute(pool)
        .await?;

    if result.rows_affected() == 0 {
        return Err(DbError::LibraryNotFound);
    }
    Ok(())
}

/// Faza 25: a library folder as stored: trimmed, without a trailing
/// separator (except a bare root such as `/` or `D:\`). `None` for an
/// empty or relative path, or one with a NUL byte.
pub fn normalize_root(path: &str) -> Option<String> {
    let path = path.trim();
    if path.is_empty() || path.contains('\0') || path.len() > 4096 {
        return None;
    }
    let bytes = path.as_bytes();
    let windows_drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/');
    let absolute = path.starts_with('/') || path.starts_with("\\\\") || windows_drive;
    if !absolute {
        return None;
    }
    // Faza 51: one folder, one spelling: `/mnt//tv/./x/../` is `/mnt/tv`.
    // What starts a path stays: `/`, `D:\`, `\\nas\share`.
    let backslash = !path.starts_with('/') && path.contains('\\');
    let separator = if backslash { '\\' } else { '/' };
    let is_separator = |c: char| c == '/' || (backslash && c == '\\');
    let (start, rest) = if windows_drive {
        (format!("{}{separator}", &path[..2]), &path[3..])
    } else if let Some(share) = path.strip_prefix("\\\\") {
        ("\\\\".to_owned(), share)
    } else {
        ("/".to_owned(), &path[1..])
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split(is_separator) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    Some(format!("{start}{}", parts.join(&separator.to_string())))
}

/// Sets how new items of a library are dated.
pub async fn set_added_date(pool: &PgPool, library_id: Uuid, source: &str) -> Result<(), DbError> {
    sqlx::query("UPDATE libraries SET added_date = $2 WHERE id = $1").bind(library_id).bind(source).execute(pool).await?;
    Ok(())
}

/// Dates every item of a library again: by its file, or by when a scan first
/// found it. Asked for by an administrator only. Returns how many changed.
pub async fn recalculate_dates(pool: &PgPool, library_id: Uuid, by_file: bool) -> Result<u64, DbError> {
    let mut tx = pool.begin().await?;
    let changed = sqlx::query(
        "UPDATE media_items m SET created_at = d.at, discovered_at = coalesce(m.discovered_at, m.created_at) FROM ( \
            SELECT id, CASE WHEN $2 THEN least(coalesce(file_modified_at, discovered_at, created_at), now()) ELSE coalesce(discovered_at, created_at) END AS at \
            FROM media_items WHERE library_id = $1) d \
         WHERE d.id = m.id AND m.created_at IS DISTINCT FROM d.at",
    )
    .bind(library_id)
    .bind(by_file)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    sqlx::query("UPDATE episodes e SET created_at = m.created_at FROM media_items m WHERE m.id = e.media_item_id AND m.library_id = $1 AND e.created_at IS DISTINCT FROM m.created_at")
        .bind(library_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("SELECT lisek_refresh_series(ARRAY(SELECT id FROM series WHERE library_id = $1))").bind(library_id).execute(&mut *tx).await?;
    sqlx::query("UPDATE series s SET created_at = x.first FROM (SELECT series_id, min(created_at) AS first FROM episodes GROUP BY series_id) x WHERE x.series_id = s.id AND s.library_id = $1")
        .bind(library_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(changed)
}

/// Whether `file` lies inside the folder `root` (both as stored).
pub fn path_under(file: &str, root: &str) -> bool {
    if root.ends_with('/') || root.ends_with('\\') {
        return file.starts_with(root);
    }
    file.strip_prefix(root)
        .is_some_and(|rest| rest.starts_with('/') || rest.starts_with('\\'))
}

/// What an edit of a library did.
#[derive(Debug, Clone)]
pub struct LibraryUpdate {
    pub library: Library,
    /// Items removed because their folder is no longer one of the
    /// library's (the files themselves are untouched).
    pub removed_items: u64,
}

/// Faza 25: renames a library and replaces its folders and its
/// "save artwork next to the media" choice. Items inside a folder that was
/// removed (and inside no folder the library keeps) leave the library —
/// only their database rows; the files stay on disk. `None`: no such
/// library.
pub async fn update_library(
    pool: &PgPool,
    library_id: Uuid,
    name: &str,
    root_paths: &[String],
    save_metadata_in_media_folder: bool,
) -> Result<Option<LibraryUpdate>, DbError> {
    let mut tx = pool.begin().await?;
    let before: Option<(Vec<String>,)> =
        sqlx::query_as("SELECT root_paths FROM libraries WHERE id = $1 FOR UPDATE")
            .bind(library_id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((old_roots,)) = before else {
        return Ok(None);
    };
    let row = sqlx::query_as::<_, LibraryRow>(
        r#"
        UPDATE libraries SET name = $2, root_paths = $3, save_metadata_in_media_folder = $4
        WHERE id = $1
        RETURNING id, name, library_type, sort_order, root_paths, save_metadata_in_media_folder, created_at, subtitle, subtitle_in_nav, added_date
        "#,
    )
    .bind(library_id)
    .bind(name)
    .bind(root_paths)
    .bind(save_metadata_in_media_folder)
    .fetch_one(&mut *tx)
    .await?;

    let removed_roots: Vec<&String> = old_roots.iter().filter(|r| !root_paths.contains(r)).collect();
    let mut removed_items = 0;
    if !removed_roots.is_empty() {
        let items: Vec<(Uuid, String)> =
            sqlx::query_as("SELECT id, file_path FROM media_items WHERE library_id = $1")
                .bind(library_id)
                .fetch_all(&mut *tx)
                .await?;
        let gone: Vec<Uuid> = items
            .into_iter()
            .filter(|(_, file)| {
                removed_roots.iter().any(|root| path_under(file, root))
                    && !root_paths.iter().any(|root| path_under(file, root))
            })
            .map(|(id, _)| id)
            .collect();
        if !gone.is_empty() {
            removed_items = sqlx::query("DELETE FROM media_items WHERE id = ANY($1)")
                .bind(&gone)
                .execute(&mut *tx)
                .await?
                .rows_affected();
        }
        // Faza 28: music, audiobook and e-book rows under the folder.
        let gone = |file: &str| {
            removed_roots.iter().any(|root| path_under(file, root)) && !root_paths.iter().any(|root| path_under(file, root))
        };
        removed_items += crate::music::remove_paths(&mut tx, library_id, &gone).await?;
        removed_items += crate::audiobooks::remove_paths(&mut tx, library_id, &gone).await?;
        removed_items += crate::ebooks::remove_paths(&mut tx, library_id, &gone).await?;
    }
    tx.commit().await?;
    Ok(Some(LibraryUpdate {
        library: library_from_row(row),
        removed_items,
    }))
}

#[cfg(test)]
mod root_tests {
    use super::*;

    #[test]
    fn folders_are_absolute_and_lose_their_trailing_separator() {
        assert_eq!(normalize_root(" /mnt/dysk2/Filmy/ ").as_deref(), Some("/mnt/dysk2/Filmy"));
        assert_eq!(normalize_root("/").as_deref(), Some("/"));
        assert_eq!(normalize_root("D:\\Filmy\\").as_deref(), Some("D:\\Filmy"));
        assert_eq!(normalize_root("D:\\").as_deref(), Some("D:\\"));
        assert_eq!(normalize_root("\\\\nas\\filmy").as_deref(), Some("\\\\nas\\filmy"));
        // Faza 51: one spelling a folder.
        for spelled in ["/mnt/tv", "/mnt/tv/", "/mnt//tv", "/mnt/./tv", "/mnt/x/../tv/", "//mnt/tv"] {
            assert_eq!(normalize_root(spelled).as_deref(), Some("/mnt/tv"), "{spelled}");
        }
        assert_eq!(normalize_root("D:/Filmy//4K").as_deref(), Some("D:/Filmy/4K"));
        assert_eq!(normalize_root("D:\\Filmy\\\\4K\\").as_deref(), Some("D:\\Filmy\\4K"));
        assert_eq!(normalize_root("\\\\nas\\filmy\\\\4K").as_deref(), Some("\\\\nas\\filmy\\4K"));
        assert_eq!(normalize_root("/mnt/Dysk z filmami ").as_deref(), Some("/mnt/Dysk z filmami"));
        assert_eq!(normalize_root("Filmy"), None);
        assert_eq!(normalize_root("  "), None);
    }

    #[test]
    fn a_file_is_inside_a_folder_only_at_a_separator() {
        assert!(path_under("/mnt/a/Film.mkv", "/mnt/a"));
        assert!(path_under("/mnt/a/x/y.mkv", "/mnt/a"));
        assert!(!path_under("/mnt/ab/Film.mkv", "/mnt/a"));
        assert!(path_under("/Film.mkv", "/"));
        assert!(path_under("D:\\Filmy\\a.mkv", "D:\\Filmy"));
    }
}

/// Which way to nudge a library in the admin's shared display order — see
/// [`move_library`]. A plain swap with the immediate neighbor (not a full
/// reorder-to-index) is all the Admin Panel's "W górę"/"W dół" button pair
/// (Runda 9) actually needs — no drag target to compute, no partial-list
/// ordering to reconcile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryMoveDirection {
    Up,
    Down,
}

/// Swaps `library_id`'s `sort_order` with its immediate neighbor in that
/// direction — the Admin Panel's "W górę"/"W dół" buttons (Runda 9). This
/// `sort_order` column has actually been in the schema since migration
/// 0001 (see its own comment: "sort_order is set and reordered globally by
/// the admin, not per-user") and [`list_libraries`] already reads it — this
/// function is the first thing that ever *writes* to it after creation, and
/// [`lisek_server::media::list_libraries`]'s Navbar-facing endpoint is what
/// makes every signed-in account see the result identically, matching the
/// single shared ordering the schema comment always intended (not a
/// per-user preference).
///
/// A no-op (not an error) when `library_id` is already at that end of the
/// list — a real up/down button pair needs the boundary to be simply inert,
/// not a failure the frontend has to catch; disabling the button
/// client-side is a nicety on top, not something this function should have
/// to trust it happened. The two `UPDATE`s run inside one transaction so a
/// crash between them can never leave two libraries sharing a `sort_order`
/// — harmless for display (`list_libraries`'s `ORDER BY sort_order, name`
/// still resolves the tie) but not a state either query intends to produce.
pub async fn move_library(
    pool: &PgPool,
    library_id: Uuid,
    direction: LibraryMoveDirection,
) -> Result<(), DbError> {
    let rows: Vec<(Uuid, i32)> =
        sqlx::query_as("SELECT id, sort_order FROM libraries ORDER BY sort_order ASC, name ASC")
            .fetch_all(pool)
            .await?;

    let Some(pos) = rows.iter().position(|(id, _)| *id == library_id) else {
        return Err(DbError::LibraryNotFound);
    };

    let neighbor_pos = match direction {
        LibraryMoveDirection::Up => pos.checked_sub(1),
        LibraryMoveDirection::Down if pos + 1 < rows.len() => Some(pos + 1),
        LibraryMoveDirection::Down => None,
    };

    let Some(neighbor_pos) = neighbor_pos else {
        return Ok(());
    };

    let (this_id, this_order) = rows[pos];
    let (neighbor_id, neighbor_order) = rows[neighbor_pos];

    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE libraries SET sort_order = $1 WHERE id = $2")
        .bind(neighbor_order)
        .bind(this_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE libraries SET sort_order = $1 WHERE id = $2")
        .bind(this_order)
        .bind(neighbor_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    Ok(())
}

/// Faza 29: how many items each library holds, counted in the table of
/// its type: films and episodes (video types), tracks, audiobooks,
/// e-books, IPTV channels.
pub async fn library_item_counts(pool: &PgPool) -> Result<std::collections::HashMap<Uuid, i64>, DbError> {
    let rows: Vec<(Uuid, i64)> = sqlx::query_as(
        "SELECT l.id, CASE l.library_type \
             WHEN 'music' THEN (SELECT count(*) FROM music_tracks t WHERE t.library_id = l.id) \
             WHEN 'audiobooks' THEN (SELECT count(*) FROM audiobooks b WHERE b.library_id = l.id) \
             WHEN 'ebooks' THEN (SELECT count(*) FROM ebooks b WHERE b.library_id = l.id) \
             WHEN 'live_tv' THEN (SELECT count(*) FROM live_channels c WHERE c.library_id = l.id) \
             ELSE (SELECT count(*) FROM media_items m WHERE m.library_id = l.id AND m.item_type IN ('movie', 'episode')) END \
         FROM libraries l",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().collect())
}
