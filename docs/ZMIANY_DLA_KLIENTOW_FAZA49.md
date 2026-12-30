# Zmiany dla aplikacji klienckich (Faza 49)

Wersja API zostaje `1`. Stare aplikacje działają bez zmian: nagłówek
`Authorization`, logowanie hasłem i kodem, tokeny odświeżające,
`GET /api/client/hello`, `?w=` i `?token=` przy obrazach mają ten sam kształt.
Poniżej są różnice, które aplikacja może zauważyć, i co warto w niej zmienić.
Repozytoria Desktop, Android i iOS nie były w tej fazie zmieniane.

## Co może zauważyć działająca aplikacja

| Co | Przedtem | Teraz | Co zrobić |
|---|---|---|---|
| Za dużo błędnych haseł | `429` z `too_many_attempts` albo `account_locked` | zawsze `429 too_many_attempts` i `retry_after` | nic; obsługę `account_locked` można usunąć |
| Limit logowania | na adres | na parę adres i konto; osobno na adres i na konto | nic |
| Zła treść żądania | `422`, zwykły tekst | `400 bad_request`, JSON z `message`, `message_pl`, `detail` | nic; w kodzie trzech aplikacji nie ma zależności od 422 |
| Brak `Content-Type` | `415`, tekst | `415 unsupported_media_type`, JSON | nic |
| Znak NUL w tekście lub adresie | `500` | `400 bad_request` | nic |
| Pierwsza ramka gniazda (`/api/notifications/socket`, `/api/syncplay/socket`) | 5 s | 3 s | wysyłać token od razu po otwarciu (tak robią dziś) |
| Gniazda z przeglądarki | każda strona | tylko strona tego serwera (`Origin`) albo `LISEK_CORS_ORIGINS` | nic; aplikacje natywne nie wysyłają `Origin` |
| `?token=` w adresie | także `POST` i `DELETE` | tylko `GET` i `HEAD` | operacje zmieniające wysyłać z nagłówkiem (tak robią dziś) |
| Hasło tymczasowe | część endpointów działała | wszystko poza `/api/auth/me`, `/logout` i `/password` daje `403 password_change_required` | pokazać zmianę hasła po tym kodzie |
| Kanał TV niedozwolony dla konta | widoczny | nie ma go na liście, `play` i logo dają `404` | po `404` z `play` odświeżyć listę |
| Kanał, który przestał być dozwolony | grał dalej | sesja kończy się w ciągu minuty | potraktować jak koniec strumienia |
| `/api/media/{id}/seasons` i `/next` dla ukrytej pozycji | `200` z danymi | `404` | nic |
| `GET /api/openapi.json` | bez konta | z kontem | generatory typów korzystają z pliku w repozytorium |
| Zgłoszenia `POST /api/logs/client` bez konta | poziom z żądania | zawsze `info`, 300 znaków, bez stosu | wysyłać po zalogowaniu |

## Nowe nazwy typów w OpenAPI

Pięć schematów miało tę samą nazwę i nadpisywało się w dokumencie. Kształt JSON
jest ten sam, zmieniły się nazwy typów:

- `EbookProgressRequest`: postęp e-booka;
- `AudiobookProgressRequest`: postęp audiobooka;
- `PlaybackProgressRequest`: postęp odtwarzania filmu;
- `LiveTvGuideChannel`: kanał w przewodniku;
- `AchievementCategory`: kategoria osiągnięć.

Kto generuje typy z `openapi.json`, zobaczy nowe nazwy po odświeżeniu pliku.

## Nowe funkcje do włączenia w aplikacjach

Serwer ogłasza je w `features` (`GET /api/client/hello`). Aplikacja, która ich
nie zna, niczego nie musi robić.

### `video_playlists`: playlisty filmów i odcinków

Prywatne dla konta. Cudza playlista daje `404 playlist_not_found`.

| Operacja | Endpoint |
|---|---|
| lista | `GET /api/playlists`, z `?contains={item_id}` zaznacza te, w których pozycja już jest |
| nowa | `POST /api/playlists` `{"name", "description"?, "add"?}` → `201 {"id", "added"}` |
| szczegóły | `GET /api/playlists/{id}` → playlista i `items` w kolejności |
| zmiana | `PUT /api/playlists/{id}` `{"name"?, "description"?, "item_ids"?}`; `item_ids` to nowa kolejność, pominięta pozycja znika |
| dodanie | `POST /api/playlists/{id}/items` `{"item_id", "scope"?, "season"?}` → `{"id", "added"}` |
| usunięcie pozycji | `DELETE /api/playlists/{id}/items/{item_id}` |
| usunięcie | `DELETE /api/playlists/{id}` |

- `scope`: `item` (domyślnie), `season` (z numerem w `season`) albo `series`. Dla
  dwóch ostatnich `item_id` to dowolny odcinek serialu.
- Pozycja jest w playliście raz. Ponowne dodanie daje `added: 0`.
- Pozycję z `available: false` pokaż jako „Niedostępne” i pomiń przy odtwarzaniu.
- Kolejkę prowadzi aplikacja: po zakończeniu pozycji uruchamia następną z `items`.
- Błędy: `invalid_playlist_name`, `invalid_playlist_description`,
  `too_many_playlists` (500), `media_not_found`.

### `continue_watching`: „Kontynuuj oglądanie”

`GET /api/me/continue` zwraca do 50 pozycji, ostatnio oglądane pierwsze.
`reason: "resume"` to film albo odcinek przerwany w `position_seconds`.
`reason: "next_episode"` to kolejny odcinek serialu, którego poprzedni obejrzano
do końca. Serial występuje raz. Książki mają nadal `/api/audiobooks/continue` i
`/api/ebooks/continue`.

## Nowe pola i endpointy

- `GET /api/status`: `setup_code_required`. Serwer przed pierwszą konfiguracją
  wymaga kodu ze swojej konsoli w nagłówku `X-Lisek-Setup-Code` na
  `/api/setup/*` (`403 setup_code_required` albo `setup_code_invalid`).
- Dziennik logowań: `attempts` i `last_at`. Powtarzające się nieudane próby są
  jednym wierszem z licznikiem.
- `GET` i `PUT /api/admin/livetv/access`: ustawienia IPTV (`hide_from_age_limited`,
  `allow_local_downloads`).
- `PUT /api/admin/tv/channels/{id}/access`: kto widzi kanał (`allowed_users`,
  `min_age`).
- Nagłówek `X-Lisek-Session: cookie` i `Token=cookie` są tylko dla panelu web.
  Aplikacja natywna nie powinna ich używać: bez nich dostaje token w treści
  odpowiedzi jak zawsze.

## Faza 52: klucze API i powiadomienia

Aplikacje natywne nie muszą nic zmieniać.

- Nowe adresy `/api/bot/*` działają tylko z kluczem API (`API_BOTY.md`), nie z tokenem
  konta.
- `GET /api/admin/dashboard/errors`: nowe pole `paused_targets`.
- `GET /api/admin/api-keys`: nowe pola ograniczeń i użycia. `PUT
  /api/admin/api-keys/{key_id}` przyjmuje też zakresy i ograniczenia.
- Zamiast `/api/admin/webhooks*` jest `/api/admin/notify/*`. Żadna aplikacja natywna
  nie używała starych adresów.

## Faza 53: panel administratora z aplikacji

`POST /api/admin/panel-ticket` (flaga `panel_ticket`) daje adres, który otwiera panel
WWW od razu zalogowany. Opis: `API_KLIENTOW.md`, rozdział 14. Desktop, Android i iOS
już go używają; starsze wersje aplikacji działają bez zmian.

## Zalecenia z audytu dla aplikacji

Zostają do zrobienia w ich repozytoriach (rozdział klientów w
`docs/audit/AUDYT_KODU_LISEKMOVIE_2026-12-21.md`, zadanie F2-5). Ta faza niczego
w nich nie wymusza.
