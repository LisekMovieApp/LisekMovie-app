-- The episode count of a series was wrong after two transactions added
-- episodes to it at the same time: both counted before either was finished,
-- and the later one wrote its count, taken without the other's episodes, over
-- the right one. The number stayed wrong until the series changed again.

-- The series are locked first, so every count below starts after the other
-- transaction ended (each statement of a volatile function sees what was
-- committed before it). NO KEY UPDATE: the episodes just inserted hold a key
-- share lock on the series, in both transactions; a full lock would be a
-- deadlock. By id, so that two transactions wait in one order.
CREATE OR REPLACE FUNCTION lisek_refresh_series(series_ids UUID[]) RETURNS void
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM 1 FROM series s WHERE s.id = ANY(series_ids) ORDER BY s.id FOR NO KEY UPDATE;

    DELETE FROM seasons se
    WHERE se.series_id = ANY(series_ids)
      AND NOT EXISTS (SELECT 1 FROM episodes e WHERE e.season_id = se.id);

    DELETE FROM series s
    WHERE s.id = ANY(series_ids)
      AND NOT EXISTS (SELECT 1 FROM episodes e WHERE e.series_id = s.id);

    UPDATE series s SET
        episode_count = st.episode_count,
        season_count = st.season_count,
        last_episode_added_at = st.last_added,
        representative_item_id = st.representative,
        updated_at = now()
    FROM (
        SELECT e.series_id,
               count(*)::int AS episode_count,
               count(DISTINCT e.season_number)::int AS season_count,
               max(e.created_at) AS last_added,
               (array_agg(e.media_item_id ORDER BY e.created_at DESC, e.media_item_id DESC))[1]
                   AS representative
        FROM episodes e
        WHERE e.series_id = ANY(series_ids)
        GROUP BY e.series_id
    ) st
    WHERE s.id = st.series_id
      AND (s.episode_count, s.season_count, s.last_episode_added_at, s.representative_item_id)
          IS DISTINCT FROM
          (st.episode_count, st.season_count, st.last_added, st.representative);
END;
$$;

-- Counts that are wrong already.
SELECT lisek_refresh_series(ARRAY(
    SELECT s.id FROM series s
    JOIN (SELECT series_id, count(*) AS n, count(DISTINCT season_number) AS seasons FROM episodes GROUP BY series_id) e ON e.series_id = s.id
    WHERE (s.episode_count, s.season_count) IS DISTINCT FROM (e.n::int, e.seasons::int)));
