# API dla botów i integracji

*English version below: [Bot API](#bot-api).*

Dla botów Discorda i Telegrama, Home Assistanta, n8n i własnych skryptów. Wszystko jest tylko do odczytu. Jeśli wystarczy Ci, żeby LisekMovie sam pisał na kanał, nie potrzebujesz bota: zobacz [POWIADOMIENIA_ZEWNETRZNE.md](POWIADOMIENIA_ZEWNETRZNE.md).

## Klucz

Administracja → API → „Nowy klucz”. Klucz (`lsk_…`) pokazuje się raz; serwer trzyma tylko jego skrót. Wysyłaj go w nagłówku:

```sh
curl -H "X-Lisek-Api-Key: $LISEK_KEY" http://192.168.1.10:8096/api/bot/libraries
```

Adresy `/api/bot/*` nie przyjmują klucza w adresie (`?key=`), bo adres trafia do logów i historii. Nie przyjmują też tokenów kont, a przeglądarki z obcych stron nie dostają nagłówków CORS: klucz ma leżeć na serwerze bota, nie w kodzie strony.

### Zakresy

| Zakres | Adresy | Co daje | Czego nie daje |
|---|---|---|---|
| `media:recent` | `GET /api/bot/media/recent`, `GET /api/bot/images/{kind}/{id}` | nowości i reuploady: tytuł, rok, opis, gatunki, ocena, plakat | plików, linków do odtwarzania |
| `events:read` | `GET /api/bot/events`, `GET /api/bot/events/stream`, `GET /api/bot/images/{kind}/{id}` | zdarzenia po kolei, od wybranego miejsca | zdarzeń z innych zakresów (tabela niżej) |
| `libraries:read` | `GET /api/bot/libraries` | nazwy, liczba pozycji, rozmiar, ostatni skan, czy foldery odpowiadają | ścieżek (chyba że klucz ma „Pokazuj ścieżki plików”) |
| `warnings:read` | `GET /api/bot/warnings` | brakujące pliki, problemy biblioteki, niedostępne foldery, nowa wersja serwera | treści logów, ścieżek |
| `reports:read` | `GET /api/bot/reports` | zgłoszenia z aplikacji: kategoria, skrót do 280 znaków, stan | zrzutów ekranu, logów, nazw urządzeń, notatek; autora tylko po włączeniu |
| `games:read` | `GET /api/bot/games/leaderboard`, `/records`, `/summary`, `/achievements` | tablice wyników, rekordy, liczby, rzadkie osiągnięcia | graczy, którzy ukryli się w tablicach |
| `stats` | `GET /api/stats/summary?period=daily\|weekly` | czas oglądania, najpopularniejsze tytuły, nazwy kont | niczego ponad to, co wcześniej |
| `iptv` | `/iptv/channels.m3u`, `/iptv/epg.xml` | kanały telewizji | reszty API |

Nie ma zakresu, który cokolwiek zmienia. Klucz z `events:read` potrzebuje jeszcze: `games:read` do zdarzeń `game.*`, `reports:read` do `report.created`, `warnings:read` do `warning.opened` i `server.*`.

Klucze utworzone przed tą wersją działają bez zmian: `stats` i `iptv`, stary nagłówek `X-Lisek-Stats-Key`, odpowiedź `/api/stats/summary`.

### Ograniczenia klucza

| Ograniczenie | Działanie |
|---|---|
| Biblioteki | klucz widzi tylko wybrane; inne nie pojawiają się w listach, liczbach, zdarzeniach ani plakatach |
| Limit wieku, ukryj bez kategorii | tytuły powyżej limitu nie istnieją dla klucza, także w liczbach |
| Dozwolone adresy | lista adresów lub sieci (`192.168.1.0/24`, `fd00::/8`); inne dostają `403 ip_not_allowed` |
| Ważny do | po tej chwili `401 api_key_expired` |
| Limit żądań na minutę | domyślnie 60 dla nowego klucza; krótkie serie do wysokości limitu przechodzą |
| Pokazuj ścieżki plików | domyślnie nie |
| Pokazuj autorów zgłoszeń | domyślnie nie |

Kluczy z zakresem `iptv` nie da się ograniczyć do bibliotek ani wieku, a z zakresem `stats` do wieku: te odpowiedzi nie umieją tego dotrzymać, więc panel odmawia, zamiast udawać.

Za reverse proxy ustaw `LISEK_TRUST_PROXY` na adres proxy (zobacz [WDROZENIE.md](WDROZENIE.md)). Bez tego lista dozwolonych adresów zobaczy adres proxy zamiast adresu bota.

## Zasady wspólne

- Odpowiedzi to JSON w UTF-8 z polem `schema_version` (dziś `1`). Nowe pola mogą się pojawić bez zmiany numeru: pomijaj nieznane. Czas zawsze w UTC (RFC 3339).
- `ETag`: wyślij go z powrotem w `If-None-Match`, a gdy nic się nie zmieniło, dostaniesz `304` bez treści. Takie żądanie też liczy się do limitu.
- Błędy: `{"error_code": "…", "message": "…", "message_pl": "…", "retry_after": 12}`. Opieraj się na `error_code`.

| Kod | `error_code` | Co zrobić |
|---|---|---|
| 400 | `invalid_cursor`, `invalid_type`, `invalid_library`, `invalid_period`, `invalid_status` | poprawić zapytanie |
| 401 | `missing_api_key`, `invalid_api_key`, `api_key_expired` | nowy klucz; nie ponawiać w pętli |
| 403 | `missing_scope`, `ip_not_allowed`, `api_key_limited` | zmienić uprawnienia w panelu |
| 410 | `cursor_expired` | zacząć od nowa: bez kursora albo z `since_time` |
| 429 | `rate_limited`, `too_many_streams` | odczekać `Retry-After` sekund |

## Nowości

```sh
curl -H "X-Lisek-Api-Key: $LISEK_KEY" \
  "http://192.168.1.10:8096/api/bot/media/recent?type=movie,series&limit=2"
```

```json
{
  "schema_version": 1,
  "items": [
    {
      "id": "series:5b0e…:2026-12-24", "event": "added", "type": "series",
      "item_id": "0d7c…", "series_id": "5b0e…",
      "library": {"id": "a1f2…", "name": "Seriale"},
      "title": "Lisia nora", "year": 2024, "overview": "Rodzina lisów…",
      "genres": ["Komedia"], "rating": 7.9, "age_rating": 7,
      "episodes_label": "S02E04-E06", "episodes_total": 3,
      "episodes": [{"item_id": "0d7c…", "season": 2, "episode": 4, "title": "Zima"}],
      "poster": "/api/bot/images/item/0d7c…", "at": "2026-12-24T18:02:11Z"
    }
  ],
  "next_cursor": null
}
```

| Parametr | Znaczenie |
|---|---|
| `type` | `movie`, `series`, `concert`, `album`, `audiobook`, `ebook`, po przecinku |
| `library` | identyfikatory bibliotek, po przecinku |
| `since` | od tej chwili; domyślnie ostatnie 90 dni |
| `flat=true` | każdy odcinek osobno zamiast serialu z całego dnia |
| `limit`, `cursor` | 1–100 (domyślnie 20); `next_cursor` z poprzedniej strony |

Plakat: `GET` adresu z pola `poster` z tym samym kluczem, z `?w=342`, `500`, `780` lub `1280` dla mniejszej kopii. `404` znaczy, że plakatu nie ma. Adres działa tylko z kluczem, więc do Discorda wyślij plik, nie link.

## Pozostałe adresy

| Adres | Parametry |
|---|---|
| `/api/bot/libraries` | brak |
| `/api/bot/warnings` | `examples` 0–50 (domyślnie 5): ile tytułów pokazać przy ostrzeżeniu |
| `/api/bot/reports` | `status` (`new`, `seen`, `resolved`), `since`, `cursor`, `limit` 1–100 |
| `/api/bot/games/leaderboard` | `game` (`flappy-fox`, `dlugi-lis`, `lisie-oko`), `difficulty`, `mode`, `period` (`today`, `week`, `month`, `all`), `limit` 1–50 |
| `/api/bot/games/records`, `/summary` | brak |
| `/api/bot/games/achievements` | `limit` 1–50 |

Pełny opis pól ma dokument OpenAPI serwera, grupa „Bot API”.

## Zdarzenia

Zamiast porównywać listy, pytaj „co nowego od miejsca, w którym skończyłem”.

1. Pierwsze zapytanie bez kursora nie zwraca zdarzeń, tylko `next_cursor`: zapisz go.
2. Pytaj z `since=<next_cursor>`, na przykład co minutę. Zapisuj nowy `next_cursor` dopiero po obsłużeniu zdarzeń.
3. Gdy `has_more` jest prawdą, pytaj od razu dalej.

```sh
curl -H "X-Lisek-Api-Key: $LISEK_KEY" "http://192.168.1.10:8096/api/bot/events"
curl -H "X-Lisek-Api-Key: $LISEK_KEY" "http://192.168.1.10:8096/api/bot/events?since=1840&types=media.added"
```

```json
{
  "schema_version": 1,
  "types": ["media.added"],
  "events": [
    {
      "id": "1841", "type": "media.added", "schema_version": 1, "at": "2026-12-24T18:03:40Z",
      "library_id": "a1f2…", "item_id": "77aa…",
      "payload": {
        "change": "new",
        "item": {
          "type": "movie", "item_id": "77aa…", "library": {"id": "a1f2…", "name": "Filmy"},
          "title": "Lis w mieście", "year": 2026, "overview": "Młody lis trafia…", "genres": ["Przygodowy"],
          "rating": 7.8, "age_rating": 7, "duration_seconds": 5880, "poster": "/api/bot/images/item/77aa…"
        }
      }
    }
  ],
  "next_cursor": "1841",
  "has_more": false
}
```

Każde zdarzenie dostaniesz co najmniej raz. Po przerwie w działaniu bota to samo zdarzenie może przyjść drugi raz, jeśli nie zdążył zapisać kursora: rozpoznasz je po `id`. Zdarzenia są trzymane 30 dni (do zmiany w Administracja → Powiadomienia → Ustawienia); starszy kursor daje `410 cursor_expired`. Zamiast kursora możesz podać `since_time` (chwila w RFC 3339). `limit`: 1–200, domyślnie 50.

### Na żywo

```sh
curl -N -H "X-Lisek-Api-Key: $LISEK_KEY" "http://192.168.1.10:8096/api/bot/events/stream"
```

Server-Sent Events: `id` to kursor, `event` to typ, `data` to jedno zdarzenie jak wyżej. Po zerwaniu połączenia wyślij `Last-Event-ID` z ostatnim `id`, a dostaniesz to, co ominęło. Najwyżej 3 otwarte strumienie na klucz. Co 25 sekund przychodzi pusty komentarz, żeby połączenie nie wygasło.

### Typy

| Typ | Kiedy | Najważniejsze pola `payload` |
|---|---|---|
| `media.added` | nowy tytuł, sezon lub odcinki | `change`: `new`, `new_series`, `new_season`, `new_episodes`, `summary`; `item`; dla seriali `episodes_label`, `seasons`, `episodes_total`, `episodes[]` |
| `media.reuploaded` | plik, o którego podmianę poproszono, został podmieniony | `change: reuploaded`, `item`, `reupload.before` i `.after` (`height`, `size_bytes`, `video_codec`, `bitrate_kbps`, `duration_seconds`) |
| `media.missing` | plik zniknął z dysku | `change: missing`, `item` lub `summary` |
| `media.restored` | plik wrócił | `change: restored`, `item` lub `summary` |
| `library.scan_completed` | skan się skończył | `library`, `status`, `first_scan`, `added`, `changed`, `removed`, `files`, `unreadable_files`, `duration_seconds` |
| `warning.opened` | nowy problem biblioteki albo folder nie odpowiada od 150 s | `category`, `kind`, `level`, `library`, `count`, `examples[]` |
| `report.created` | nowe zgłoszenie z aplikacji | `report_id`, `category`, `excerpt`, `app`, `item`; nigdy autor |
| `game.record_broken` | pobity rekord serwera | `game`, `difficulty`, `mode`, `period`, `score`, `previous_score`, `first`, `player`, `previous_player` |
| `game.achievement_rare` | osiągnięcie legendarne albo takie, które ma najwyżej 1% graczy | `achievement`, `name_pl`, `name_en`, `secret`, `game`, `tier`, `rarity`, `player` |
| `game.daily_leader` | nowy lider zestawu dnia (Lisie Oko) | `game`, `day`, `score`, `player` |
| `game.daily_perfect` | zestaw dnia bez błędu | `game`, `correct`, `total`, `score`, `player` |
| `server.update_available` | jest nowsza wersja | `version`, `current`, `mode`, `behind_by`, `url` |
| `server.health` | mało miejsca, seria błędów, wstrzymany cel powiadomień | `kind`: `disk_low`, `errors`, `target_paused`; `level` i liczby |
| `digest.weekly` | poniedziałek rano | `from`, `to`, `total`, `counts[]`, `newest[]`, `watched[]` (tytuły oglądane przez co najmniej dwa konta, bez nazw), `records[]` |

`player: null` oznacza gracza, który ukrył się w tablicach: napisz „Ktoś”. Tajne osiągnięcie ma `secret: true` i nie ma nazwy.

### Grupowanie

- Zdarzenie powstaje, gdy przez 90 sekund nic nowego nie przybyło w bibliotece (najdłużej po 7,5 minuty), i czeka do 5 minut na opis i plakat.
- Odcinki jednego serialu to jedno zdarzenie z listą odcinków.
- Powyżej 25 tytułów naraz powstaje jedno zdarzenie `change: "summary"` z polami `total`, `counts[]` i `newest[]`.
- Pierwszy skan nowej biblioteki to zawsze jedno podsumowanie z `first_scan: true`; domyślnie nie powstaje wcale.
- Zmiana nazwy lub przeniesienie pliku znanego tytułu nie jest nowością.
- Rekordy jednego gracza z 5 minut są łączone, a ten sam poziom ma 10 minut przerwy między ogłoszeniami.

Wszystkie progi zmienisz w Administracja → Powiadomienia → Ustawienia.

## Bezpieczeństwo

- **Osobny klucz na każdego bota.** Wtedy unieważnisz jeden bez psucia reszty, a w panelu widać, kto ile pyta.
- **Najmniejsze uprawnienia.** Bot od nowości potrzebuje `events:read` i `media:recent`, nic więcej.
- **Bot na kanale z dziećmi:** ustaw kluczowi limit wieku i ukrywanie tytułów bez kategorii.
- **Ogranicz adresy**, jeśli bot stoi na stałym adresie, i ustaw datę ważności, gdy klucz jest na próbę.
- **Rotacja:** utwórz nowy klucz, podmień w bocie, sprawdź w panelu, że stary milczy, i unieważnij stary. Otwarte strumienie kończą się razem z kluczem.
- Trzymaj klucz w zmiennej środowiskowej lub sejfie, nie w repozytorium.
- **Tytuły traktuj jak cudzy tekst.** Pochodzą z nazw plików i z internetu: wyłącz wzmianki (`allowed_mentions` w Discordzie) i zabezpiecz znaki specjalne. Przykłady w `examples/` to robią.
- Przez internet tylko po HTTPS.

## Przykłady

W folderze [`examples/`](../examples/README.md): bot Discorda, bot Telegrama, odbiorca webhooków. Test `tools/bot_example_check.py` uruchamia je przeciw prawdziwemu serwerowi z podstawionym Telegramem.

---

# Bot API

For Discord and Telegram bots, Home Assistant, n8n and your own scripts. Everything is read-only. If you only want LisekMovie to write to a channel, you need no bot: see [POWIADOMIENIA_ZEWNETRZNE.md](POWIADOMIENIA_ZEWNETRZNE.md) (there is an English part).

## The key

Admin → API → "New key". The key (`lsk_…`) is shown once; the server keeps only its hash. Send it in a header:

```sh
curl -H "X-Lisek-Api-Key: $LISEK_KEY" http://192.168.1.10:8096/api/bot/libraries
```

The `/api/bot/*` addresses do not take the key in the address (`?key=`), because addresses end up in logs and histories. They do not take account tokens either, and pages of other sites get no CORS headers: the key belongs on the bot's machine, not in a web page.

### Scopes

| Scope | Addresses | What it gives | What it does not |
|---|---|---|---|
| `media:recent` | `GET /api/bot/media/recent`, `GET /api/bot/images/{kind}/{id}` | new and re-uploaded titles: title, year, description, genres, rating, poster | files, playback links |
| `events:read` | `GET /api/bot/events`, `GET /api/bot/events/stream`, `GET /api/bot/images/{kind}/{id}` | events in order, from a place you choose | events of other scopes (below) |
| `libraries:read` | `GET /api/bot/libraries` | names, number of titles, size, last scan, whether the folders answer | paths (unless the key has "Show file paths") |
| `warnings:read` | `GET /api/bot/warnings` | missing files, library problems, folders that do not answer, a newer server version | log contents, paths |
| `reports:read` | `GET /api/bot/reports` | reports from the apps: category, up to 280 characters, state | screenshots, logs, device names, notes; the author only when switched on |
| `games:read` | `GET /api/bot/games/leaderboard`, `/records`, `/summary`, `/achievements` | leaderboards, records, numbers, rare achievements | players who hide from the leaderboards |
| `stats` | `GET /api/stats/summary?period=daily\|weekly` | watch time, top titles, account names | nothing more than before |
| `iptv` | `/iptv/channels.m3u`, `/iptv/epg.xml` | TV channels | the rest of the API |

No scope changes anything. Next to `events:read` a key needs `games:read` for `game.*`, `reports:read` for `report.created`, and `warnings:read` for `warning.opened` and `server.*`.

Keys made before this version work as they did: `stats` and `iptv`, the old header `X-Lisek-Stats-Key`, the answer of `/api/stats/summary`.

### Limits of a key

| Limit | Effect |
|---|---|
| Libraries | the key sees only the chosen ones; the others are in no list, count, event or poster |
| Age limit, hide unrated | titles above the limit do not exist for the key, in counts either |
| Allowed addresses | addresses or networks (`192.168.1.0/24`, `fd00::/8`); others get `403 ip_not_allowed` |
| Valid until | after that moment `401 api_key_expired` |
| Requests per minute | 60 for a new key; short bursts up to the limit pass |
| Show file paths | off |
| Show who sent reports | off |

A key with `iptv` cannot be limited to libraries or an age, one with `stats` not to an age: those answers cannot keep such a promise, so the panel refuses.

Behind a reverse proxy set `LISEK_TRUST_PROXY` to the proxy's address (see [WDROZENIE.md](WDROZENIE.md)). Without it the list of allowed addresses sees the proxy's address, not the bot's.

## Common rules

- Answers are UTF-8 JSON with `schema_version` (`1` today). New fields may appear without a new number: ignore what you do not know. Times are UTC (RFC 3339).
- `ETag`: send it back in `If-None-Match`; when nothing changed you get `304` without a body. It still counts towards the limit.
- Errors: `{"error_code": "…", "message": "…", "message_pl": "…", "retry_after": 12}`. Rely on `error_code`.

| Status | `error_code` | What to do |
|---|---|---|
| 400 | `invalid_cursor`, `invalid_type`, `invalid_library`, `invalid_period`, `invalid_status` | correct the request |
| 401 | `missing_api_key`, `invalid_api_key`, `api_key_expired` | a new key; do not retry in a loop |
| 403 | `missing_scope`, `ip_not_allowed`, `api_key_limited` | change the key in the panel |
| 410 | `cursor_expired` | start again: without a cursor or with `since_time` |
| 429 | `rate_limited`, `too_many_streams` | wait `Retry-After` seconds |

## New titles

`GET /api/bot/media/recent` (an example answer is in the Polish part).

| Parameter | Meaning |
|---|---|
| `type` | `movie`, `series`, `concert`, `album`, `audiobook`, `ebook`, comma-separated |
| `library` | library ids, comma-separated |
| `since` | from this moment on; the last 90 days by default |
| `flat=true` | every episode on its own instead of a series and a day together |
| `limit`, `cursor` | 1–100 (20 by default); `next_cursor` of the previous page |

Posters: `GET` the address in `poster` with the same key, with `?w=342`, `500`, `780` or `1280` for a smaller copy. `404` means there is no picture. The address works only with the key, so send Discord the file, not the link.

## Other addresses

| Address | Parameters |
|---|---|
| `/api/bot/libraries` | none |
| `/api/bot/warnings` | `examples` 0–50 (5 by default): titles shown per warning |
| `/api/bot/reports` | `status` (`new`, `seen`, `resolved`), `since`, `cursor`, `limit` 1–100 |
| `/api/bot/games/leaderboard` | `game` (`flappy-fox`, `dlugi-lis`, `lisie-oko`), `difficulty`, `mode`, `period` (`today`, `week`, `month`, `all`), `limit` 1–50 |
| `/api/bot/games/records`, `/summary` | none |
| `/api/bot/games/achievements` | `limit` 1–50 |

Every field is described in the server's OpenAPI document, group "Bot API".

## Events

Instead of comparing lists, ask "what is new since the place I stopped at".

1. The first request without a cursor returns no events, only `next_cursor`: store it.
2. Ask with `since=<next_cursor>`, every minute for example. Store the new `next_cursor` only after you dealt with the events.
3. When `has_more` is true, ask again at once.

Every event is delivered at least once. After a crash the same event may come again if the cursor was not stored: you know it by its `id`. Events are kept for 30 days (Admin → Notifications → Settings); an older cursor gets `410 cursor_expired`. Instead of a cursor you may send `since_time` (RFC 3339). `limit`: 1–200, 50 by default.

Live: `GET /api/bot/events/stream` answers with Server-Sent Events: `id` is the cursor, `event` the type, `data` one event as above. After a lost connection send `Last-Event-ID` with the last `id` to get what you missed. At most 3 open streams per key; an empty comment comes every 25 seconds.

### Types

| Type | When | Main fields of `payload` |
|---|---|---|
| `media.added` | a new title, season or episodes | `change`: `new`, `new_series`, `new_season`, `new_episodes`, `summary`; `item`; for series `episodes_label`, `seasons`, `episodes_total`, `episodes[]` |
| `media.reuploaded` | a file that was asked to be replaced has been | `change: reuploaded`, `item`, `reupload.before` and `.after` (`height`, `size_bytes`, `video_codec`, `bitrate_kbps`, `duration_seconds`) |
| `media.missing` | a file is gone from the disk | `change: missing`, `item`, or a `summary` |
| `media.restored` | it is back | `change: restored`, `item`, or a `summary` |
| `library.scan_completed` | a scan ended | `library`, `status`, `first_scan`, `added`, `changed`, `removed`, `files`, `unreadable_files`, `duration_seconds` |
| `warning.opened` | a new problem in a library, or a folder silent for 150 s | `category`, `kind`, `level`, `library`, `count`, `examples[]` |
| `report.created` | a new report from an app | `report_id`, `category`, `excerpt`, `app`, `item`; never the author |
| `game.record_broken` | the server's record is beaten | `game`, `difficulty`, `mode`, `period`, `score`, `previous_score`, `first`, `player`, `previous_player` |
| `game.achievement_rare` | a legendary achievement, or one at most 1% of the players have | `achievement`, `name_pl`, `name_en`, `secret`, `game`, `tier`, `rarity`, `player` |
| `game.daily_leader` | a new leader of the daily set (Lisie Oko) | `game`, `day`, `score`, `player` |
| `game.daily_perfect` | a daily set without a mistake | `game`, `correct`, `total`, `score`, `player` |
| `server.update_available` | there is a newer version | `version`, `current`, `mode`, `behind_by`, `url` |
| `server.health` | little space, a series of errors, a paused notification target | `kind`: `disk_low`, `errors`, `target_paused`; `level` and numbers |
| `digest.weekly` | Monday morning | `from`, `to`, `total`, `counts[]`, `newest[]`, `watched[]` (titles at least two accounts watched, no names), `records[]` |

`player: null` is a player who hides from the leaderboards: write "Somebody". A secret achievement has `secret: true` and no name.

### Grouping

- An event is made when nothing new came to the library for 90 seconds (after 7.5 minutes at the latest), and waits up to 5 minutes for the description and the poster.
- Episodes of one series are one event with a list of episodes.
- More than 25 titles at once make one event with `change: "summary"`, `total`, `counts[]` and `newest[]`.
- The first scan of a new library is always one summary with `first_scan: true`; by default there is none.
- Renaming or moving the file of a known title is not news.
- Records of one player within 5 minutes are put together, and one level has 10 minutes between announcements.

All thresholds are in Admin → Notifications → Settings.

## Security

- **One key per bot.** You can revoke one without breaking the rest, and the panel shows who asks how much.
- **The least rights.** A bot for new titles needs `events:read` and `media:recent`, nothing else.
- **A channel with children:** give the key an age limit and hide unrated titles.
- **Limit the addresses** when the bot has a fixed one, and set an expiry date for a key on trial.
- **Rotation:** make a new key, put it into the bot, see in the panel that the old one is silent, revoke the old one. Open streams end with their key.
- Keep the key in an environment variable or a vault, not in a repository.
- **Treat titles as somebody else's text.** They come from file names and the internet: switch mentions off (`allowed_mentions` on Discord) and escape special characters. The programs in `examples/` do.
- Over the internet only with HTTPS.

## Examples

In [`examples/`](../examples/README.md): a Discord bot, a Telegram bot, a webhook receiver. `tools/bot_example_check.py` runs them against a real server with a stand-in for Telegram.
