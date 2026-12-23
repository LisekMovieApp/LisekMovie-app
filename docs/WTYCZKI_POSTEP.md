# Faza 50: postęp prac nad wtyczkami

Kolejność: 0, 1, 3, 2, 4, 5. Wznowienie: zacznij od pierwszego punktu bez stanu „gotowe".

| Punkt | Stan | Dowód |
|---|---|---|
| 0. Inwentarz i macierz | gotowe | `docs/WTYCZKI_STAN.md` |
| 1. Okładki i dane sezonów | gotowe | `lisek-server/src/faza50_tests.rs` (3 testy na PostgreSQL), `ArtworkEditor.svelte.test.ts` (3 testy), testy wtyczek TMDB, TheTVDB, AniList, AniDB. Vitest 594 zdane, svelte-check 0 błędów, eslint 0 |
| 3. Audyt bezpieczeństwa | gotowe | `docs/audit/AUDYT_WTYCZEK_2026-12-23.md`: 12 pozycji, 9 naprawionych, 3 opisane |
| 2. Błędy i dokończenie wtyczek | gotowe | BUG-W001 do BUG-W019 w raporcie; `cargo test`, clippy, fmt, audit i deny kod 0 w 10 wtyczkach; test połączenia w panelu |
| 4. Dane na później | gotowe | migracja 0056, `external_metadata.rs`, test `extra_data_is_kept_and_costly_kinds_wait_for_the_switch`, `docs/WTYCZKI_DANE_DO_WYKORZYSTANIA.md` |
| 5. Testy i dokumentacja | gotowe | `tools/live_check.sh` (niewykonany z kluczami), `docs/WTYCZKI_PISANIE.md`, README 10 wtyczek |
