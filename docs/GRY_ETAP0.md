# Faza 38, Etap 0: „Gry” dziś i architektura mini-gier

Badanie z 2026-12-14, przed zmianami.

## Co jest dziś

- **„Gry” to wyłącznie mini-gry w przeglądarce.** Nie ma biblioteki ROM-ów,
  launchera ani emulatora. Crate `lisek-games` ma tylko funkcję
  `valid_score`.
- **Baza** (migracja `0008_games.sql`):
  - `games (game_key, name, enabled)`, z jednym wierszem `flappy-bird`
    nazwanym „Flappy Fox” (domyślnie wyłączony);
  - `game_scores (id, game_key, user_id, score, achieved_at)`.
- **API:**
  - `GET /api/games` zwraca włączone gry; menu pokazuje „Gry”, gdy lista nie
    jest pusta (zdarzenie `lisek-games-changed`);
  - `POST /api/games/{key}/scores` przyjmuje dowolny wynik 0–100000, bez
    żadnej kontroli;
  - `GET /api/games/{key}/leaderboard` zwraca top 50 (najlepszy wynik
    konta);
  - admin: `GET /api/admin/games` oraz `PUT /api/admin/games/{key}`
    `{enabled}`.
- **Flappy Fox (koncept)** w `routes/games/+page.svelte`:
  - pomarańczowe kółko i złote prostokąty na kanwie 360×480;
  - fizyka zależna od klatki (`dt`), `Math.random()`;
  - wynik wysyłany bez biletu.

  Zachowujemy tylko nazwę, klucz w bazie (migracja) i ranking. Resztę
  piszemy od nowa: deterministyczna symulacja, własna grafika.

## Na czym budujemy

- **Trickplay** (Faza 5):
  - FFmpeg co `interval_seconds` (2–10 s, cel około 200 klatek na film)
    tworzy kafel szerokości 320 px (wysokość według proporcji, np. 320×180);
  - kafle są pakowane po 100 w arkusze JPEG 10×10
    (`config/trickplay/<item>/sheet-NNN.jpg`);
  - tabela `media_trickplay` (`status`, `interval_seconds`, `tile_*`,
    `grid_*`, `thumbnail_count`, `sheet_count`);
  - dotyczy tylko pozycji `movie` i `episode` (koncerty nie mają trickplay);
  - kafel `n`: arkusz `n / 100`, kolumna `n % 10`, wiersz `(n % 100) / 10`.

  Ograniczenie dla zoomu: kadr ma tylko 320 px szerokości. Wycinek 25%
  powierzchni to około 160×90 px, powiększany do 640 px, więc obraz będzie
  miękki i „pikselowy”. To element trudności. Skalowanie po stronie serwera
  (filtr Catmull-Rom) daje gładki obraz bez schodków.
- **Uprawnienia:**
  - `Restrictions` (dozwolone biblioteki, maksymalny wiek, blokada pozycji
    bez oceny) i funkcja SQL `lisek_visible(...)` obowiązują w każdym
    zapytaniu katalogu;
  - seriale sprawdzamy po ocenie `representative_item_id`.
- **Wyszukiwanie z polskimi znakami:** `lisek_fold()` (0036) zamienia ą→a,
  ł→l itd.; tytuł oryginalny jest w `metadata.provider_data.original_title`.
- **Globalny odtwarzacz muzyki** (Faza 28): `player` z
  `lib/player/player.svelte.ts`, flaga `player.playing`.
- **Statystyki** (Faza 35):
  - `AnalyticsQuery` i `parse()` dają filtr z zakresem, użytkownikami i
    strefą czasową;
  - sekcje to osobne endpointy `/api/admin/analytics/*`;
  - frontend: `StatsCard`, `BarList`, `TimeChart`, wspólny `FilterBar`;
  - anonimizacja: `server_settings.stats_anonymize`;
  - strefa czasowa: `analytics::timezone()`, dzień: `settings::today()`.
- **Sprzątanie:** `createCleanupStack`/`safeDispose` (Faza 32).

## Architektura silnika gier

**Rejestr gier.** Klucze `flappy-fox`, `dlugi-lis`, `lisie-oko` w tabeli
`games`. Crate `lisek-games` definiuje dla każdej gry poziomy, tryby,
parametry, granice wiarygodności, zasady punktacji i osiągnięcia.

**Deterministyczne symulacje.** Flappy Fox i Długi Lis to czyste moduły w
liczbach całkowitych (bez `Math.random`, bez liczb zmiennoprzecinkowych w
logice):

- krok 60 Hz;
- generator `mulberry32` z ziarnem;
- ta sama logika w TypeScript (gra) i w Rust (serwer odtwarza zapis wejść);
- zgodność pilnują wspólne przypadki testowe (JSON w `lisek-games/fixtures`).

**Bilet rozgrywki** (`game_runs`):

1. `POST /api/games/{key}/runs` zwraca jednorazowy token, ziarno i parametry
   poziomu (jedno źródło prawdy: serwer).
2. `POST /api/games/runs/finish` przyjmuje wynik z zapisem wejść.
3. Serwer odtwarza grę, porównuje wynik, sprawdza minimalny czas i czas
   rzeczywisty, a potem zapisuje wynik i przyznaje osiągnięcia.

**Lisie Oko jest w całości po stronie serwera.** Serwer losuje kadr,
przycina go, punktuje i odsłania odpowiedź po zakończeniu rundy. Przeglądarka
dostaje tylko obrazek pod jednorazowym tokenem.

**Frontend `lib/games/engine`:**

- pętla ze stałym krokiem i interpolacją, auto-pauza przy ukryciu karty;
- syntezator Web Audio: efekty i pętle muzyczne pisane w kodzie;
- wejście: klawiatura z możliwością zmiany klawiszy, wskaźnik, dotyk, gest
  przesunięcia, gamepad;
- kanwa z obsługą DPR;
- ustawienia (serwer z zapasem w `localStorage`) oraz API.

Każda gra to moduł `sim.ts` (logika), `render.ts` (rysowanie) i strona.
Nowa gra wymaga wpisu w rejestrze i tych trzech plików.

**Osiągnięcia.** Jedna lista deklaratywna w `lisek-games::achievements`.
Serwer ocenia je po każdej grze na podstawie faktów z bazy. Skórki i motywy
są nagrodami za osiągnięcia.

## Zgodność wsteczna

- `GET /api/games` ma te same pola plus nowe.
- Ranking `flappy-bird` przechodzi na `flappy-fox`; stare wyniki zostają
  jako „niezweryfikowane”, poziom `normal`.
- `POST /api/games/{key}/scores` bez biletu odpowiada `410
  run_token_required`. Używała go tylko stara strona, która znika w tej
  fazie.
