# Postęp napraw audytu (Faza 49)

Plik do wznawiania pracy: przeczytaj go na starcie i kontynuuj od pierwszego
niedokończonego zadania. Punkt wyjścia: commit 7c70575.

## Etap 0: wyniki „przed” (instancja testowa, 2026-12-22)

| ID | Skrypt | Wynik przed poprawką |
|---|---|---|
| SEC-019 | `web_crash_check.py` | 2 z 13 przypadków: proces `server.js` ginie (`read ECONNRESET`) |
| SEC-020 | `extra_checks.py` | 200 równoległych prób: 200 × 401, 0 × 429, pamięć 74 MB → 3 906 MB |
| SEC-001 | `lockout_check.py` | 10 błędów: poprawne hasło → 429; konto `bob`, którego nikt nie atakował → 429 |
| SEC-021 | `extra_checks.py` | 500 × 429 → 500 nowych wierszy `login_events` w 0,9 s |
| SEC-022 | `extra_checks.py` | 512 anonimowych gniazd przyjętych, następne → 503; obcy `Origin` przyjęty |
| SEC-017 | `authz_matrix.py` | konto bez dostępu: `play` 200, segment 200 (361 900 bajtów ukrytego filmu) |
| SEC-004 | `authz_matrix.py` | `DELETE /api/users/me/avatar` tokenem mediów → 200 |
| BUG-002 | `npx vitest run` | 577 zaliczonych, 1 pominięty, 1 nieobsłużony błąd, **kod wyjścia 1** |
| BUG-003 | `GET /iptv/channels.m3u` przez `server.js` | 404 `text/html` |

## Zadania

| Zadanie | ID z audytu | Status | Dowód | Data |
|---|---|---|---|---|
| F1-1 | SEC-019 | naprawione | `server.js` (`proxy`, `proxyUpgrade`, `clientError`); `tools/audit/web_crash_check.py`: 22 z 22 przypadków, proces żyje | 2026-12-22 |
| F1-2 | SEC-020, SEC-001, SEC-021, SEC-022, SEC-008 (adres) | naprawione | `password.rs`, `rate_limit.rs`, `client_addr.rs`, `login_log.rs`, `ws_gate.rs`, migracja 0051; `lockout_check.py` 8/8, `extra_checks.py` 7/7 (kod 0): pamięć 79 → 146 MB, 10 z 200 prób sprawdzonych, 500 × 429 = 1 wiersz | 2026-12-22 |
| F2-0 (część) | BUG-003 | naprawione | `server.js` (`isApi`), `iptv.rs` (`base_url`); test na końcu tabeli | 2026-12-22 |
| F1-4 | SEC-017, GAP-008 (część) | naprawione | `tv::visible_channels`, `tvwatch.rs` (lista, przewodnik, logo, start, ponowne sprawdzanie co minutę), migracja 0052, Studio → Dostęp; test `channels_follow_the_accounts_restrictions`; `authz_matrix.py`: `play` 404 | 2026-12-22 |
| F1-5 | SEC-004, SEC-010 | naprawione | `auth.rs` (token z URL i ciasteczka tylko GET/HEAD), osobna grupa tras `session()`; `authz_matrix.py`: 0 odstępstw, brak listy wyjątków | 2026-12-22 |
| F1-3 (część) | BUG-002 | naprawione | `FileStatusBar.svelte`, `FileStatusBar.svelte.test.ts` (2 testy, czerwone przed poprawką); `npx vitest run` kod wyjścia 0 | 2026-12-22 |
| F2-7 | RES-001 | naprawione | `supervise.rs`: panika w logu i kanale błędów, 17 pętli startuje ponownie | 2026-12-22 |
| F2-9 (część) | BUG-001 | naprawione | `media.rs`: 404 dla ukrytych pozycji w `/seasons` i `/next` | 2026-12-22 |
| F2-0 (część) | BUG-004 | naprawione | `#[schema(as = …)]`, test `schema_names_are_unique` | 2026-12-22 |
| F1-6 | SEC-002 | naprawione | `server.js` (`SECURITY_HEADERS`, `applyCsp`, `LISEK_CSP`), nonce w `vite.config.ts`; 13 skryptów Chromium z wymuszonym CSP: kod 0, 0 naruszeń; `tools/phase49_ui_check.py` | 2026-12-22 |
| F1-3 | OPS-001, BUG-002, TST-001 | naprawione | `ci.yml`, `release.yml`, `dependabot.yml` (do ręcznego skopiowania), `actionlint` kod 0; pokrycie `npx vitest run --coverage` | 2026-12-22 |
| F2-0 | DEP-001, DEP-004 | naprawione | `package-lock.json` od nowa, 70 zgłoszeń `npm audit` → 5, każde z uzasadnieniem i datą w `audit-exceptions.json`; `npm_audit_check.mjs` kod 0 | 2026-12-22 |
| F2-1 | DEP-002, DEP-003 | naprawione | `cargo update`, `zip` 9, `quick-xml` 0.41, `deny.toml`, `.cargo/audit.toml`; 26 zgłoszeń → 0 poza dwoma opisanymi (wtyczka AniDB); `cargo audit` i `cargo deny` kod 0 | 2026-12-22 |
| F2-2 | SEC-005, SEC-006, SEC-007 | naprawione | `outbound.rs`, `-protocol_whitelist`, sprawdzanie `ffmpeg_path`; `extra_checks.py`: obraz i lista kanałów z 127.0.0.1 oraz prywatny plik odrzucone, 0 wejść na wewnętrzny serwer | 2026-12-22 |
| F2-8 | RES-003, GAP-009, TST-003, TST-004 | naprawione | `upgrade_seed_0049.sql` (wiersz w każdej z 90 tabel) i test `every_endpoint_and_write_survives_data_of_schema_0049`: GET i zapisy z czterema rodzajami treści; znalazł 6 odpowiedzi 500 (znak NUL, także w logowaniu bez konta), po poprawce 0; `phase49_migration_check.sh`: 100 000 filmów, najdłuższa migracja 142 ms, najdłuższe czekanie czytelnika 149 ms; `phase27_smoke.py` w strefie, gdzie jest południe | 2026-12-22 |
| F2-9 | DOC-001 | naprawione | `json.rs`: `bad_request` 400, `unsupported_media_type` 415, `payload_too_large` 413; żaden klient nie zależał od 422 (przeszukane trzy repozytoria) | 2026-12-22 |
| F1-7 | SEC-003 | naprawione | `web_session.rs`, `lib/auth/*`, `+layout.server.ts`: token w ciasteczku HttpOnly, nigdzie w stronie; `tools/phase49_ui_check.py` 51/51 (kod 0), w tym żądania z obcej strony i stare ciasteczko | 2026-12-22 |
| F2-3 | SEC-008, SEC-009 | naprawione | `setup_code.rs`: kod z konsoli wymagany przez `/api/setup/*`; kreator pyta o kod; `phase49_ui_check.py` | 2026-12-22 |
| SEC-013 | SEC-013 | naprawione | `openapi.json` tylko dla zalogowanych (`LISEK_PUBLIC_OPENAPI=1` przywraca); `authz_matrix.py` sprawdza 401 bez konta | 2026-12-22 |
| F2-4 | SEC-016 | naprawione | `files/paths.rs` (`Located`): usuwanie względem sprawdzonego folderu, bez przechodzenia przez dowiązania; testy `a_folder_swapped_for_a_symlink_is_not_followed`, `symlinks_inside_the_library_still_work` | 2026-12-22 |
| F2-6 | OPS-003, OPS-005, SEC-014 | naprawione | `docker-compose.yml` (bez uprawnień, limity, web tylko do odczytu; `docker compose config` kod 0), `Dockerfile` (`pipefail`), `update-linux.sh`; `hadolint` 3 ostrzeżenia → 0, `shellcheck` 2 → 0; kontenery nieuruchamiane (brak Dockera w sesji) | 2026-12-22 |
| F3-1 | PERF-001, PERF-002, PERF-005 | naprawione | migracja 0054 (20 indeksów, tabela formatów), `count_formats` po skanie, `stats/dashboard` z pamięci podręcznej 30 s, `images::warm_up`; `scale_check.py` jest bramką | 2026-12-22 |
| F3-2 | QUA-001, RES-002 | naprawione | `unwrap_used` w `lisek-server` i `lisek-db` (0 poza testami); zamiast zakazu indeksowania testy uszkodzonych plików: `hostile_input_tests.rs`, `damaged_boxes_never_panic`, `damaged_matroska_never_panics` | 2026-12-22 |
| F3-4 | DOC-002, DOC-003 | naprawione | `SECURITY.md`, `BACKUP_ODTWARZANIE.md` (odtworzenie sprawdzone na bazie testowej), `PRYWATNOSC.md`, `MODEL_ZAGROZEN.md`, `RUNBOOK.md`, `WDROZENIE.md` | 2026-12-22 |
| P4-1 | GAP-002 | zrobione | migracja 0055, `video_playlists.rs`, strony `/playlists`, wybór w menu „⋮”, kolejka w odtwarzaczu; 4 testy bazy, 5 testów kolejki, `phase49_ui_check.py` 58/58, `authz_matrix.py` | 2026-12-22 |
| P4-7 (część) | GAP-007 | częściowo | `GET /api/me/continue` (filmy i następny odcinek), flagi `video_playlists` i `continue_watching`; bez ścieżki bazowej, typowanych zdarzeń, odcisku TLS i listy wydań klientów | 2026-12-22 |
| P4-8 | GAP-012 | zrobione | `AKTUALIZACJE.md` („Numery wersji i wydania”), wersja 1.1.0-beta, bez taga i publikacji | 2026-12-22 |
| poprawka do F1-7 | SEC-003 | naprawione | przy adresie innym niż `127.0.0.1` strona `/login` odświeżała się bez końca: backend brał zapytanie własnej aplikacji webowej za obcą stronę; `hooks.server.ts`, `+layout.ts`, `hooks.server.spec.ts`; `phase49_ui_check.py` otwiera teraz adres z sieci lokalnej | 2026-12-22 |

## Nie ruszone

F2-5 (repozytoria klientów poza zakresem), F3 PERF-003 (wymaga NAS), P4-2, P4-3,
P4-4, P4-5, P4-6, reszta P4-7, P5 (QUA-002).
