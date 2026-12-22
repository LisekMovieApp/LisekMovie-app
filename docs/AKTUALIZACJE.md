# Aktualizacje LisekMovie

„Panel główny” w panelu administratora (karta „Serwer”) pokazuje:
- wersję serwera, commit i datę builda;
- jak LisekMovie jest zainstalowany;
- czy jest nowsza wersja.

**Serwer nigdy nie aktualizuje się sam.** Panel pokazuje polecenia do
skopiowania, dopasowane do sposobu instalacji, a każde sprawdzenie trafia do
dziennika audytu.

## Sprawdzanie aktualizacji

Faza 45: wynik ma trzy rozłączne stany. **Brak danych nigdy nie oznacza
„aktualne”.**

| Stan | Kiedy |
|---|---|
| Masz najnowszą wersję | GitHub potwierdził: ten sam commit co śledzona gałąź albo najnowsze wydanie |
| Dostępna aktualizacja | Liczba brakujących commitów (z tytułami i linkiem do porównania) albo nowsze wydanie |
| Nie udało się sprawdzić | Powód i podpowiedź: nieznany commit, limit zapytań (z godziną odnowienia), 404, sieć, timeout, brak wydań, wersja spoza gałęzi |

**Co jest porównywane** (ustawienie „Źródło sprawdzania”, domyślnie automatycznie):

- **Commity** (kompilacja ze źródeł, Docker budowany lokalnie, nieznany typ):
  1. commit zaszyty w buildzie porównany z najnowszym commitem śledzonej
     gałęzi: `GET /repos/{repo}/commits/{gałąź}`;
  2. przy różnicy `GET /repos/{repo}/compare/{lokalny}...{zdalny}` podaje, o
     ile commitów serwer jest do tyłu.
  - Gałąź: z ustawień, inaczej gałąź z builda, inaczej `main`.
  - Commit, którego GitHub nie zna (lokalne zmiany, niewypchnięta gałąź) albo
    który ma własne commity spoza gałęzi: „Wersja lokalna nie pochodzi z …”.
- **Wydania** (binarka z GitHuba, pakiet DEB): wersja serwera porównana z
  GitHub Releases, semantycznie, bez metadanych builda (`1.0.0+abc` = `1.0.0`).
  - Kanał „Stabilne”: tylko wydania bez sufiksu.
  - Kanał „Beta”: także wydania wstępne.
  - Brak wydań dla kanału: „nie udało się sprawdzić”.

**Kiedy:**
- Przycisk „Sprawdź aktualizacje” zawsze pyta GitHuba. Zabezpieczenie przed
  spamem: drugie kliknięcie w ciągu 10 s zwraca ten sam wynik z dopiskiem.
- Raz na dobę, jeśli włączone (domyślnie tak); może użyć wyniku sprzed
  10 minut. Po wyłączeniu serwer nie łączy się z GitHubem wcale.
- Zapytania są warunkowe (ETag): odpowiedź 304 nie zużywa limitu.

**Token GitHub** (ustawienia sprawdzania albo zmienna `LISEK_GITHUB_TOKEN`):
- do prywatnego repozytorium i wyższego limitu (5000 zamiast 60 zapytań na
  godzinę); wystarczy token tylko do odczytu zawartości;
- zapisany zaszyfrowany kluczem `LISEK_SECRET_KEY`;
- nigdy nie wraca do panelu, nie trafia do logów ani do dziennika audytu
  (tam tylko „ustawiony” / „usunięty”).

**Szczegóły sprawdzania** (rozwijane, z „Kopiuj szczegóły”):
- lokalny i zdalny commit, gałąź;
- adresy API (bez tokenu), kod HTTP, pozostały limit i jego odnowienie;
- wynik porównania, typ instalacji i skąd wiadomo.

## Co serwer wie o swoim buildzie

`lisek-server/build.rs` zaszywa w binarce poniższe wartości. Najpierw bierze
zmienną środowiskową, potem `git` w katalogu źródeł, a gdy nie ma żadnej z
nich: zostaje pusto i panel ostrzega „Serwer nie zna swojego commita”.

| Wartość | Zmienna | Z gita |
|---|---|---|
| commit (pełny; panel pokazuje 7 znaków) | `LISEK_GIT_COMMIT` (też starsze `LISEK_BUILD_COMMIT`) | `git rev-parse HEAD` |
| gałąź | `LISEK_GIT_BRANCH` | `git rev-parse --abbrev-ref HEAD` |
| data commita | `LISEK_GIT_COMMIT_DATE` | `git show -s --format=%cI HEAD` |
| zmodyfikowana lokalnie | `LISEK_GIT_DIRTY=1` | `git status --porcelain --untracked-files=no` |
| repozytorium `owner/repo` | `LISEK_REPO` | `remote.origin.url` (inaczej `LisekMovieApp/LisekMovie-app`) |
| typ dystrybucji | `LISEK_DISTRIBUTION` | — |
| data builda | `LISEK_BUILD_DATE` albo `SOURCE_DATE_EPOCH` | czas budowania |

Po `git pull` przyrostowy `cargo build` wstawia nowy commit bez
`cargo clean`. Skrypt budowania uruchamia się ponownie po zmianie:
- `.git/HEAD`;
- refa bieżącej gałęzi i `packed-refs`;
- źródeł Rusta;
- tych zmiennych.

### Budowanie bez katalogu .git

- **Docker:** kontekst nie zawiera `.git`. `install-linux.sh` i `update-linux.sh`
  przekazują commit same. Ręcznie:
  ```bash
  LISEK_GIT_COMMIT=$(git rev-parse HEAD) LISEK_GIT_BRANCH=$(git rev-parse --abbrev-ref HEAD) \
    docker compose up -d --build
  ```
  Te zmienne trafiają do `docker-compose.yml` jako argumenty builda.
- **Archiwum źródeł (bez .git):**
  ```bash
  LISEK_GIT_COMMIT=<pełny commit> LISEK_GIT_BRANCH=main \
    cargo build --release --locked -p lisek-server
  ```
- **CI:** `release.yml` ustawia `LISEK_GIT_COMMIT: ${{ github.sha }}` i
  `LISEK_REPO: ${{ github.repository }}`.
- **Budowanie jako inny użytkownik niż właściciel katalogu** (np. root w
  `update-linux.sh`): git odmawia wtedy odczytu („dubious ownership”). Skrypty
  przekazują więc commit zmiennymi.

Sprawdzenie: `bash tools/phase45_build_info_check.sh` buduje mały program z
tym samym `build.rs` i sprawdza:
- commit z gita;
- nowy commit bez czyszczenia;
- flagę „zmodyfikowana lokalnie”;
- pierwszeństwo zmiennych;
- „nieznany” bez `.git`.

## Jak serwer rozpoznaje sposób instalacji

| Kolejność | Źródło | Pewność |
|---|---|---|
| 1 | Znacznik w buildzie (`LISEK_DISTRIBUTION` w `build.rs`): `docker` z `Dockerfile`, `release` z workflow `release.yml`, `source` z `install-linux.sh` i `update-linux.sh`, `deb` z pakietu | wysoka |
| 2 | Pakiet Debiana (`/var/lib/dpkg/info/lisekmovie.list`) | wysoka |
| 3 | `install.conf` instalatora (`/opt/lisekmovie/install.conf`, `METHOD=`) | wysoka |
| 4 | Kontener (`/.dockerenv`, cgroup) | średnia |
| 5 | Binarka w `target/release` (cargo) albo w `/opt/lisekmovie/app` | średnia |
| 6 | Build zna swój commit z gita (np. ręczny `cargo build` skopiowany gdzie indziej): kompilacja ze źródeł | niska |
| 7 | Nic z powyższych: „nieznany” | niska |

Panel pokazuje też dowody, na których oparł wynik. W kontenerze sprawdza
jeszcze, czy widzi `/dev/dri` i urządzenia NVIDIA.

## Co zrobić przy każdym typie

Przed każdą aktualizacją zrób kopię bazy (`pg_dump`). Migracje działają tylko
w przód: po aktualizacji nie da się wrócić do starszej wersji na tej samej
bazie. Minimalne wersje aplikacji (Faza 37) ustawiasz w Admin → Klienci.

### Docker Compose (zalecane)

Obraz budowany jest lokalnie z `Dockerfile` (`lisekmovie/server:local`), nie
pobierany z rejestru. W folderze z `docker-compose.yml`:

```bash
git pull
docker compose up -d --build
```

Albo `sudo bash update-linux.sh`, który robi to samo i czeka na zdrowie
kontenerów.

Serwer w kontenerze nie dostaje gniazda Dockera i nie aktualizuje sam siebie.
Integracji z Watchtowerem nie ma, bo obraz nie pochodzi z rejestru.

### Binarka z GitHuba (install-linux.sh, metoda „Release”)

```bash
sudo bash /opt/lisekmovie/update-linux.sh
```

Skrypt:
- pobiera nowszą paczkę i sprawdza jej sumę SHA-256;
- podmienia program;
- uruchamia ponownie usługi systemd;
- czeka na `/api/health`.

### Kompilacja ze źródeł (install-linux.sh, metoda „Source”)

Ten sam `update-linux.sh`. Przy samodzielnej kompilacji:

```bash
git fetch --tags && git checkout vX.Y.Z
(cd LisekMovie-Backend && cargo build --release --locked -p lisek-server)
(cd LisekMovie-Frontend && npm ci && npm run build)
# i ponowne uruchomienie serwera
```

### Pakiet DEB

Projekt nie publikuje dziś pakietu. Gdyby powstał (z `LISEK_DISTRIBUTION=deb`):

```bash
sudo apt update && sudo apt install --only-upgrade lisekmovie
```

## Otwarte karty przeglądarki po aktualizacji (Faza 47)

Każdy build aplikacji webowej ma nowe nazwy plików (`/_app/immutable/…` z
hashem). Karta otwarta przed aktualizacją prosi potem o pliki, których nowy
build nie ma. Co się wtedy dzieje:

- **Wersja**: każdy build ma nazwę `<commit>-<czas budowania>` (commit z
  `LISEK_GIT_COMMIT`, jak w Fazie 45). Karta pyta o `/_app/version.json` co
  90 s, po powrocie do karty i po ponownym połączeniu z serwerem. Gdy wersja
  jest nowsza, pokazuje baner „Dostępna nowa wersja aplikacji. Odśwież”.
  Sama nie odświeża.
- **Następne przejście** na inną stronę po wykryciu nowej wersji to pełne
  wczytanie strony (SvelteKit).
- **Kliknięcie w trakcie restartu** (aktualizacja właśnie restartuje
  aplikację): karta czeka na serwer z banerem „Serwer jest aktualizowany” i
  sama otwiera wybraną stronę, gdy serwer wróci. Najwyżej raz na minutę dla
  tego samego pliku. Gdy ktoś ogląda film, gra albo ma niezapisane zmiany,
  czeka na kliknięcie „Odśwież”.
- **Poprzednia wersja plików zostaje**:
  - `update-linux.sh` (Release i kompilacja ze źródeł) zostawia poprzednią
    wersję w `app.prev`; serwer webowy podaje z niej pliki z hashem, których
    nowy build nie ma, aż do następnej aktualizacji;
  - Docker Compose: wolumin `lisekmovie-web-archive` (`LISEK_WEB_ARCHIVE`)
    trzyma pliki bieżącej i poprzedniej wersji;
  - inne foldery: `LISEK_WEB_PREVIOUS` (lista folderów `build/client`).
- **Odpowiedzi serwera webowego**:
  - brakujący plik (`/_app/…`, `.js`, `.css`, obrazy, fonty): krótkie 404 z
    `Cache-Control: no-store`, nigdy strona HTML aplikacji;
  - strony i `version.json`: `Cache-Control: no-cache`;
  - pliki z hashem: `public, max-age=31536000, immutable`;
  - każda odpowiedź ma nagłówek `X-Lisek-Web-Version`.
- **Panel główny**: takie zdarzenia są w „Informacjach” kafelka „Ostatnie
  błędy i ostrzeżenia” jako „Nieaktualna karta przeglądarki po aktualizacji
  serwera”, z liczbą razy i kont. To nie są błędy i nie liczą się do
  odznaki.

Ręczna weryfikacja:

1. Otwórz `/admin/dashboard`.
2. Zaktualizuj serwer.
3. Wróć do karty: widać baner „Dostępna nowa wersja aplikacji”.
4. Kliknij inną zakładkę: strona wczytuje się w całości.
5. W Panelu głównym, w „Informacjach”, jest wpis o nieaktualnej karcie,
   jeśli karta potrzebowała usuniętego pliku.

## Ponowne uruchomienie z panelu

„Restartuj serwer” (pasek szybkich akcji, z potwierdzeniem):
- działa tylko wtedy, gdy serwer ma opiekuna, który go podniesie: systemd
  (`Restart=on-failure`) albo Docker Compose (`restart: unless-stopped`);
- serwer kończy proces kodem 75, a opiekun uruchamia go ponownie;
- bez opiekuna przycisk jest wyłączony z objaśnieniem.

## Ręczna weryfikacja

- **Docker:**
  1. Karta „Serwer” powinna pokazać „Docker”, pewność „pewne”, dowód
     `build_mark`.
  2. Przy starszym tagu „Sprawdź aktualizacje” pokaże nowszą wersję i
     polecenia `docker compose`.
- **Release:**
  1. Ma być „Binarka z GitHuba” i dowód `build_mark`, albo `install_conf`
     dla starszych buildów.
  2. Polecenie to `update-linux.sh`.
  3. „Restartuj serwer” powinien wrócić w kilka sekund.
- **Źródła:**
  - `cargo run` daje „Kompilacja ze źródeł”, pewność „prawdopodobne”,
    dowód `cargo_target`;
  - „Restartuj serwer” jest wyłączony (brak opiekuna).
- **Bez sieci:** „Sprawdź aktualizacje” pokazuje „Nie udało się sprawdzić:
  Brak połączenia z GitHubem” bez błędu 500 (nigdy „Masz najnowszą wersję”).
- **Kompilacja ze źródeł kilka commitów za main:**
  1. Karta pokazuje commit builda z linkiem i gałąź.
  2. „Sprawdź aktualizacje” pokazuje „Jesteś N commitów za main” z listą zmian.
  3. Po `git pull`, `cargo build --release` i restarcie: „Masz najnowszą wersję”.
- **Test w przeglądarce z atrapą GitHuba:** `tools/phase45_ui_check.py`
  (zmienna `LISEK_GITHUB_API` służy tylko do testów).

## Numery wersji i wydania

Serwer i aplikacja webowa mają jeden numer, zgodny z SemVer
(`GŁÓWNA.PODRZĘDNA.POPRAWKA`, z dopiskiem `-beta` do pierwszego stabilnego
wydania):

- **poprawka** (`1.1.1`): same naprawy;
- **podrzędna** (`1.2.0`): nowe funkcje, nowe pola i endpointy, migracje;
- **główna** (`2.0.0`): coś przestaje działać tak jak wcześniej, np.
  `min_api_version` rośnie.

Wersja API (`api_version`) to osobna liczba. Zasady są w `API_KLIENTOW.md`,
rozdział 1. Wtyczki mają własne numery.

Wydanie krok po kroku:

1. Zmień numer w `LisekMovie-Backend/Cargo.toml` (`[workspace.package]`), w
   zależnościach `lisek-db/Cargo.toml`, w `LisekMovie-Frontend/package.json` i w
   README. Potem `cargo update --workspace` i `npm install --package-lock-only`.
2. `npm run gen:api` (numer jest w dokumencie OpenAPI).
3. `tools/gates.sh SERWER BAZA audit migration browser smoke`: wszystkie kody 0.
4. Commit na gałęzi głównej. CI musi być zielone.
5. `git tag vX.Y.Z` i `git push origin vX.Y.Z`. `release.yml` uruchamia testy CI
   dla tego taga i publikuje tylko, gdy przejdą.
6. Sprawdź wydanie: pliki `.tar.gz` i `.sha256` dla obu architektur, a potem
   aktualizację na maszynie testowej (`update-linux.sh`).

Taga nie przesuwa się na inny commit. Błąd w wydaniu to nowa poprawka.
