# Audyt bezpieczeństwa wtyczek (Faza 50)

Zakres: 10 repozytoriów `LisekMovie-plugin-*`, `lisek-plugin-api` i kod wzbogacania metadanych w serwerze. Wersja
publiczna: poziom, miejsce i stan. Pełny opis z dowodami i skutkiem dostał właściciel osobno, bo repozytorium jest
publiczne, a poprawki nie są jeszcze w `main`.

Stan bazowy: serwer `f4a95e2`, wtyczki `main` z 2026-12-22. Nie znaleziono luk krytycznych ani wysokich.

| ID | Temat | Poziom | Pewność | Miejsce | Stan |
|---|---|---|---|---|---|
| PSEC-001 | Klucz API w treści błędów i logach | średni | wysoka | wtyczki z kluczem w adresie, `provider_limits.rs` | naprawione |
| PSEC-002 | Brak limitu rozmiaru odpowiedzi | średni | wysoka | wszystkie wtyczki, aniDB (gzip) | naprawione |
| PSEC-003 | Adres obrazu od dostawcy bez sprawdzenia | średni | wysoka | `scan_jobs`, `background_refresh`, `identify`, `refetch`, `people` | naprawione |
| PSEC-004 | Obraz bez kontroli typu i rozmiaru | średni | wysoka | `lisek-metadata/src/image_cache.rs` | naprawione |
| PSEC-005 | Podatny parser XML (RUSTSEC-2026-0194, -0195) | średni | wysoka | aniDB, `quick-xml` 0.38 | naprawione (0.41, wyjątek w `audit.toml` usunięty) |
| PSEC-006 | Nazwa obrazu z XML wklejana do adresu | niski | wysoka | aniDB | naprawione |
| PSEC-007 | HTML i znaki sterujące w tekstach dostawcy | niski | wysoka | wszystkie wtyczki | naprawione |
| PSEC-008 | Przekierowania klienta HTTP bez ograniczeń | niski | wysoka | wszystkie wtyczki | naprawione |
| PSEC-009 | Brak ograniczenia testu połączenia (nowa funkcja) | niski | wysoka | `admin.rs` `test_provider` | zrobione od razu: raz na 5 s na wtyczkę |
| PSEC-010 | aniDB odpowiada tylko przez zwykłe HTTP | niski | wysoka | aniDB, port 9001 | ryzyko przyjęte: dostawca nie ma HTTPS; odpowiedź jest sprawdzana jak każda obca |
| PSEC-011 | Serwer za serwerem proxy (`HTTPS_PROXY`) sam nie rozwiązuje nazw | niski | średnia | `http_client.rs` | opisane: adresy z liczbowym IP nadal są sprawdzane, resztę musi pilnować proxy |
| PSEC-012 | IMDb: nieoficjalny adres | regulamin | wysoka | `LisekMovie-plugin-imdb` | oznaczone „eksperymentalna", domyślnie wyłączona, bez rozszerzania |

## Sprawdzone i w porządku

- **Przechowywanie kluczy:** zaszyfrowane (`lisek-auth::secrets`), z nazwą wtyczki jako kontekstem. API nigdy nie zwraca
  klucza; sprawdza to test `a_plugin_is_tested_from_the_panel`.
- **Uprawnienia:** wszystkie punkty API wtyczek i edytora wymagają administratora (`AdminUser` w trasie i w funkcji);
  nowe punkty mają test z kontem zwykłym (403).
- **Limity zapytań:** odświeżanie całości działa jedno naraz. „Popraw dopasowanie" i pojedyncze odświeżenie są tylko dla
  administratora i przechodzą przez wspólny limiter dostawcy.
- **ID od użytkownika:** każda wtyczka sprawdza kształt ID przed wysłaniem zapytania.
- **Panel:** brak `{@html}` w całym frontendzie. „Dane z wtyczek" są pokazywane jako tekst (test).
- **Wyłączona wtyczka** nie wykonuje zapytań (test). Wyjątek: test połączenia uruchomiony ręcznie przez administratora.
- **TLS:** nigdzie nie wyłączono sprawdzania certyfikatów.
- **Prywatność:** do dostawców idą tytuł, rok, ID i język. Bez ścieżek plików, nazw kont i adresu serwera. `User-Agent`
  podaje tylko nazwę i wersję programu.
- **Zależności:** `cargo audit` i `cargo deny` kod wyjścia 0 w 10 wtyczkach i w serwerze. Zostają 3 ostrzeżenia
  (nieutrzymywane crate'y, w tym `paste` przez `utoipa-axum`), bez znanej luki.
- **Paniki:** `unwrap`, `expect` i `panic!` poza testami są we wtyczkach zgłaszane przez clippy, a CI traktuje
  ostrzeżenia jako błędy.
