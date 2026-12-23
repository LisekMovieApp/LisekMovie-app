# Jak napisać wtyczkę metadanych

Wtyczka to crate Rust `LisekMovie-plugin-<nazwa>` leżący **obok** `LisekMovie-app`, wkompilowany w serwer. Wzór do
skopiowania: `LisekMovie-plugin-omdb` (prosty), `LisekMovie-plugin-tmdb` (pełny).

## Kroki

1. Sprawdź regulamin dostawcy: czy wolno, jakie limity, jaki podpis, czy wolno przechowywać dane. Bez oficjalnego API
   nie zaczynaj; stron nie czytamy automatycznie.
2. Załóż crate z zależnością `lisek-plugin-api` (ścieżka `../LisekMovie-app/LisekMovie-Backend/lisek-plugin-api`) i
   skopiuj `deny.toml`, `.github/workflows/ci.yml` oraz układ README.
3. Na początku `lib.rs` wpisz `#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used, clippy::panic))]`.
4. Zaimplementuj `MetadataProvider`.
5. Dopisz wtyczkę w serwerze: `Cargo.toml` (workspace i `lisek-server`), `provider_registry.rs` (`new_provider`),
   `lisek-metadata/src/lib.rs` (`PROVIDERS`: klucz, nazwa, czy potrzebny klucz API, co obejmuje, `stage`),
   `provider_limits.rs` (`budget`), migracja dodająca wiersz `provider_config` (wyłączony), teksty `provider_hint` w
   `pl.json` i `en.json`, logo i podpis na stronie „O aplikacji".

## Trait `MetadataProvider`

| Metoda | Obowiązkowa | Co robi |
|---|---|---|
| `provider_key` | tak | klucz z `provider_config` |
| `find_movie`, `find_series` | tak | automatyczne dopasowanie po tytule i roku |
| `search`, `lookup` | tak | lista do „Popraw dopasowanie" i szczegóły po ID |
| `season_details` | nie | sezon (nazwa, opis, rok, **plakat**) razem z odcinkami |
| `season_posters` | nie | wszystkie plakaty sezonu do wyboru w edytorze |
| `person` | nie | dane osoby |
| `capabilities`, `extended` | nie | dane na później (niżej) |
| `check` | nie | jedno tanie zapytanie dla przycisku „Testuj połączenie" |

`Ok(None)` znaczy „dostawca tego nie ma". Awaria to zawsze `Err`: wtedy serwer zostawia to, co już zapisał.

## Zasady, których pilnuje `lisek-plugin-api`

- **HTTP:** `net::client()` raz na życie wtyczki, `net::check` dla statusów, `net::json`/`net::body` dla treści (limit
  16 MB), `net::request_error` dla błędów. Dzięki temu adres z kluczem nie trafi do logu.
- **Klucz API** wysyłaj w nagłówku, jeśli dostawca na to pozwala.
- **Limity:** odstępy, liczbę zapytań naraz i ponowienia robi serwer (`provider_limits.rs`). Wtyczka zwraca
  `ProviderError::RateLimited` z czasem z `Retry-After`. Nie ponawia sama.
- **Parsowanie:** `lenient::*` przy każdym polu. Jedno dziwne pole nie może odrzucić całej odpowiedzi.
- **Dopasowanie:** `matching::best` zamiast „pierwszy wynik".
- **Pamięć podręczna:** `cache::Cache` z limitem wpisów i czasem życia.
- **XML:** `quick-xml` bez encji zewnętrznych, limit głębokości i rozmiaru także po rozpakowaniu gzip (wzór: aniDB).
- Tekst od dostawcy czyści serwer (`clean`): bez HTML i znaków sterujących.

## Dane na później

Pola, których Lisek nie pokazuje, dołącz do dopasowania przez `extended::attach(&mut fields, "videos", …)` i zgłoś w
`capabilities`:

- `extended::free("videos")`: przyszło w tym samym zapytaniu, zapisywane zawsze;
- `extended::request("images")`: wymaga osobnego zapytania, wtedy zaimplementuj `extended()`. Serwer zapyta dopiero, gdy
  administrator włączy ten rodzaj.

Nazwa rodzaju: małe litery i podkreślenia. Nowy rodzaj dopisz do `KNOWN_KINDS` i tłumaczeń (`admin.external.kinds`).

## Testy

- Odpowiedzi wzorcowe z oficjalnej dokumentacji, z linkiem w komentarzu. Jeśli kształtu nie dało się sprawdzić, napisz
  to („not verified with the documentation"). Bez kluczy i danych osobowych.
- Serwer zastępczy `wiremock`; CI nigdy nie łączy się z prawdziwą usługą.
- Minimum: wyszukiwanie, szczegóły, brak wyniku, zły klucz, 429, pole o złym typie, sezony, brak zapytań dla obcego ID.
- Prawdziwe API sprawdza się ręcznie: `tools/live_check.sh` (dopisz tam nową wtyczkę).

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo audit
cargo deny check licenses sources bans
```
