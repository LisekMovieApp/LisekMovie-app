# Faza 46, Etap 0: usuwanie, re-upload i brakujące pliki (stan i architektura)

Przegląd kodu przed pracą i plan. Stan na `main` a086dd3 (po Fazie 45).

## Co już było

**Model danych**

| Tabela | Co trzyma | Co się dzieje przy usunięciu `media_items` |
|---|---|---|
| `media_items` | Jeden wiersz to jeden plik: film, koncert (film w bibliotece `concerts`) albo odcinek (`item_type`) | — |
| `series`, `seasons`, `episodes` | Serial i sezony; strona serialu to `/media/{representative_item_id}` | Wyzwalacze wołają `lisek_refresh_series` (pusty serial znika) |
| `user_media_state` | Postęp, obejrzane, „Moja lista” (`favorite`) | Kaskada (dane widza przepadały) |
| `playback_sessions`, `media_streams`, `chapters`, `media_trickplay` | Sesje, ścieżki, rozdziały, miniatury | Kaskada |
| `collection_items`, `game_daily`, `game_frames` | Kolekcje, dzienne zestawy gier | Kaskada |
| `tv_playout_items`, `game_guesses` | Ramówka TV, historia gier | `SET NULL` |
| `stats_daily_items` | Agregaty statystyk | Zostają (identyfikator bez tytułu) |

Tytuły w statystykach brały się z `analytics::title_sql`: po usunięciu
pozycji historia pokazywała pusty tytuł.

**Skaner** (`scan_jobs::execute`, `persist_scan_results_with_progress`)
tylko dodaje i aktualizuje. Nigdy nie usuwa. Zmiana rozmiaru lub daty pliku
zeruje `probed_at` (ponowne badanie), ale miniatury, obrazy i rozdziały
zostawały stare. Plik dopisywany w trakcie kopiowania trafiał do bazy z
niepełnym czasem trwania.

**Odtwarzanie** już odpowiadało `404 media_file_unavailable`, gdy pliku
nie było (`checked_file`). Nikt jednak tego nie zapamiętywał: pozycja bez
pliku dalej trafiała do TV, „Losuj”, gier i „Oglądaj dalej”.

**Przycisk „⋮”** (`MoreMenu.svelte`, Faza 9):

- Strona filmu i serialu (`/media/[id]`): „Oglądaj z innymi”, „Pobierz”
  (filmy), dla administratora „Edytuj metadane” i „Napraw dopasowanie”.
- Strona sezonu: edytor sezonu (administrator).
- Wiersz odcinka (`EpisodeList`): informacje, pobieranie, dodatki.
- Karta sezonu (`SeasonGrid`, wersja `compact`).
- Stoi w rzędzie akcji obok „Odtwórz” (na komputerze po prawej).
- Własny zakres nawigacji pilotem (`navScope`), Esc i kliknięcie obok
  zamykają, fokus wraca na przycisk.

Brakowało: klawiszy menu (strzałki, Home, End), ról ARIA `menu` /
`menuitem`, wersji na telefon, ikon i wyróżnienia pozycji
niebezpiecznych.

## Plan

**Jedno menu, jeden rejestr** (`src/lib/files/menu.ts`): każda pozycja ma
id, ikonę, klucz i18n, kolejność i warunek widoczności (rola, rodzaj
pozycji, flaga funkcji). `ItemMoreMenu.svelte` łączy pozycje strony z
rejestrem i otwiera okno usuwania. „Dodaj do playlisty” czeka za flagą
`playlists` (wyłączona: nie ma martwej pozycji).

**Usuwanie w dwóch krokach**: `POST /api/admin/files/plan` (tylko odczyt:
co zniknie, pliki z rozmiarami, pliki towarzyszące, puste foldery, wpływ,
problemy) i `POST /api/admin/files/remove` z `plan_id`. Serwer liczy plan
jeszcze raz; inny wynik to `409 plan_stale`. Na czas usuwania biblioteka
ma blokadę (skan czeka, drugie usuwanie dostaje `409 operation_running`).

**Dane widzów nie giną przy re-uploadzie**: przed usunięciem trafiają do
`reupload_expectations.user_data`. Skan, który znajdzie nową wersję
(ścieżka, potem identyfikatory, potem tytuł i rok, dla odcinków też S/E),
oddaje je nowej pozycji. Stary plik, który wrócił bez zmian, nie jest
nową wersją (odcisk: rozmiar + skrót początku i końca pliku).

**Historia zachowuje tytuł**: tabela `media_removed` (tytuł, serial, S/E),
`title_sql` sięga do niej, gdy pozycji już nie ma.

**Brakujące pliki**: kolumny `file_state` (`suspect` / `missing`),
`missing_since`, `missing_reason`. Dwa sprawdzenia w odstępie co najmniej
10 minut, zanim pozycja stanie się „brakująca”; plik, który wrócił,
czyści stan sam. Niedostępny folder biblioteki albo nagły brak wielu
plików naraz nie oznacza niczego, tylko podnosi alarm „magazyn
niedostępny”.

**Pliki w trakcie wgrywania**: nazwy tymczasowe (`.part`, `.tmp`, …) nie
trafiają do skanu; plik zmieniony przed chwilą skaner ogląda dwa razy.
Gdy rośnie, czeka, a skan wraca po niego sam.

**Bezpieczeństwo ścieżek** (`files/paths.rs`): usuwany jest tylko zwykły
plik ściśle wewnątrz folderu biblioteki (po rozwinięciu dowiązań), nigdy
sam folder biblioteki; puste foldery tylko przez `remove_dir`.

**Widoczne miejsca**: „Brakujące pliki” i „Oczekujące re-uploady” w
Ostrzeżeniach, kafelek na Panelu głównym, licznik na karcie Ostrzeżeń,
„Zarządzanie plikami” w Bibliotekach, znaczniki na kartach i stronach.
