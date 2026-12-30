# API dla aplikacji klienckich (wersja API 1)

Kontrakt serwera LisekMovie dla aplikacji: Android i Android TV, Desktop
(Windows, Linux, macOS), iOS, panel web i własne skrypty. Pełny, generowany
opis wszystkich endpointów: `GET /api/openapi.json` (OpenAPI 3.1, ta sama
treść co `LisekMovie-Frontend/src/lib/api/openapi.json`). Od Fazy 49 wymaga
zalogowania, chyba że administrator ustawi `LISEK_PUBLIC_OPENAPI=1`.
Zmiany Fazy 49 ważne dla aplikacji zbiera `ZMIANY_DLA_KLIENTOW_FAZA49.md`.

## 1. Zasady zgodności

- **Wersja API** to liczba całkowita. Obecnie `1`. Serwer podaje ją:
  - w nagłówku `X-Lisek-Api-Version` każdej odpowiedzi `/api/*`;
  - w `GET /api/client/hello` (`api_version`, `min_api_version`).
- **Zmiany dodające nie podnoszą wersji.** Nowe endpointy, nowe pola
  w odpowiedziach i nowe opcjonalne pola w żądaniach nie zmieniają numeru.
  Klient ignoruje nieznane pola i nieznane flagi w `features`.
- **Zmiany łamiące podnoszą wersję.** Usunięcie lub zmiana znaczenia pola
  albo endpointu podnosi `api_version`. Stara ścieżka działa jeszcze przez co
  najmniej jedno wydanie (`min_api_version` mówi, od której wersji serwer
  rozmawia).
- **Stary klient zawsze działa.** Klient bez nowych nagłówków i pól
  logował się, logowanie hasłem zwraca token 30-dniowy, `?token=` przy
  obrazach i plikach działa. Brak informacji o kliencie oznacza wpis
  „Nieznany klient”, nigdy błąd.
- **Twarda blokada starej wersji aplikacji** jest możliwa tylko wtedy, gdy
  administrator ustawi minimalną wersję (Panel → Aplikacje). Aplikacja, która
  nie podaje wersji, nigdy nie jest blokowana.

## 2. Przedstawienie się klienta

Każde żądanie może nieść nagłówki (wszystkie opcjonalne):

| Nagłówek | Przykład | Uwagi |
|---|---|---|
| `X-Lisek-Client` | `LisekMovie Android TV` | nazwa aplikacji |
| `X-Lisek-Client-Version` | `0.5.0` | wersja aplikacji |
| `X-Lisek-Platform` | `androidtv` | `android`, `androidtv`, `windows`, `linux`, `macos`, `ios`, `web` |
| `X-Lisek-OS-Version` | `14` | wersja systemu |
| `X-Lisek-Arch` | `arm64` | `x86`, `x64`, `arm`, `arm64` |
| `X-Lisek-Device-Id` | UUID | losowy, wygenerowany raz przy pierwszym uruchomieniu; nie identyfikator sprzętu |
| `X-Lisek-Device-Name` | `Salon - Shield TV` | tylko ASCII; nazwę z polskimi literami wyślij w ciele logowania (`device`) |

Kolejność źródeł: najpierw nagłówki `X-Lisek-*`, potem pola nagłówka
`Authorization` (`Client`, `Device`, `DeviceId`, `Version`, `Platform`,
`Arch`, `OS`), potem ciało logowania, na końcu `User-Agent` (OkHttp,
ExoPlayer, CFNetwork, Tauri, Electron, przeglądarki).

Wartości są przycinane do 64–128 znaków. Znaki sterujące i znaczniki są
usuwane. Platforma i architektura są normalizowane do znanych wartości.

**To deklaracja, nie dowód.** Nagłówki nie służą do autoryzacji. Decyduje
wyłącznie token. Dzięki nim działają lista urządzeń, statystyki i ocena
wersji aplikacji.

## 3. Powitanie (handshake)

`GET /api/client/hello`: publiczne, bez logowania. Klient wywołuje je przy
dodawaniu serwera i przy starcie. Zwraca:

- `product: "lisek-server"`: znak, że to na pewno serwer Lisek.
- Tożsamość: `server_id` (stały UUID instalacji), `server_name`, `version`,
  `api_version`, `min_api_version`.
- `features`: flagi, które klient może sprawdzić, m.in. `password_login`,
  `device_code`, `refresh_tokens`, `media_tokens`, `devices`, `hls`,
  `direct_play`, `transcode`, `subtitles`, `trickplay`, `music`,
  `audiobooks`, `ebooks`, `concerts`, `livetv`, `tv_channels`,
  `notifications_socket`, `image_variants` i `http_compression` (Faza 41,
  rozdział 7), `bug_reports` (Faza 42, rozdział 8), `video_playlists` i
  `continue_watching` (Faza 49, `ZMIANY_DLA_KLIENTOW_FAZA49.md`),
  `audio_convert` (rozdział 12).
- `image_variants`: szerokości kopii obrazów, np. `[342, 500, 780, 1280]`
  (Faza 41; starsze serwery nie mają tego pola).
- `library_types`, `setup_required`, `https`, `discovery`.
- `auth`: czasy życia (`access_ttl_seconds`, `refresh_ttl_seconds`,
  `device_code_ttl_seconds`, `media_token_ttl_seconds`) oraz `link_path`
  (`/link`).
- `client`: jak serwer widzi pytającego (`app`, `platform`, `version`) oraz
  ocena wersji:
  - `status`: `ok`, `update_recommended`, `update_required` albo `unknown`;
  - `min_version`, `recommended_version`, `update_url`, `message` (po polsku).
- `clients`: polityka wersji dla każdej aplikacji.

`GET /api/system/info` zwraca tę samą tożsamość serwera. To propozycja P1-1
z Desktopa.

## 4. Logowanie i sesje

### Hasłem

`POST /api/auth/login`:

```json
{
  "username": "lemon",
  "password": "…",
  "client": "LisekMovie Android TV",
  "device": "Salon - Shield TV",
  "device_id": "…",
  "client_version": "0.5.0",
  "platform": "androidtv",
  "os_version": "14",
  "arch": "arm64",
  "refresh": true
}
```

- **Bez `refresh`** (stare aplikacje): odpowiedź `{token, user}`, token ważny
  30 dni.
- **Z `refresh: true`** odpowiedź zawiera dodatkowo:
  - `refresh_token`;
  - `expires_in: 3600`;
  - `refresh_expires_in: 5184000` (60 dni);
  - `session_id`, `device_id`.

### Odnawianie tokenu

`POST /api/auth/refresh` z ciałem `{"refresh_token": "…"}` zwraca nowy token
dostępu i **nowy** token odświeżający. Stary jest od tej chwili zużyty.

- Każde odświeżenie przesuwa ważność o kolejne 60 dni, więc używana
  aplikacja nie musi się logować ponownie.
- Ponowne użycie zużytego tokenu odświeżającego daje `401
  refresh_token_reused` i **kończy sesję** (całą rodzinę tokenów).
- Klient odświeża:
  - na 1–2 minuty przed `expires_in`;
  - albo po `401 invalid_token`: jedna próba, a gdy się nie uda, ekran
    logowania.

### Kodem (RFC 8628, dla TV)

1. Urządzenie wywołuje `POST /api/auth/device/start` (ciało jak przy
   logowaniu, bez hasła). Odpowiedź: `device_code` (sekret, nie pokazywać),
   `user_code` (np. `ACDE-FGHJ`), `verification_uri` (`{serwer}/link`),
   `verification_uri_complete` (do kodu QR), `expires_in` (600),
   `interval` (5).
2. Urządzenie pokazuje kod i QR. Użytkownik otwiera `/link` na telefonie
   lub w przeglądarce (zalogowany), widzi „Czy to Ty? Zalogować:
   LisekMovie Android TV (Salon - Shield TV)?” i zatwierdza.
3. Urządzenie co `interval` sekund wywołuje `POST /api/auth/device/token`
   z ciałem `{"device_code": "…", "refresh": true}`. Odpowiedzi:
   - `400 authorization_pending`: czekaj;
   - `400 slow_down`: wydłuż odstęp o 5 s;
   - `400 access_denied`: użytkownik odmówił;
   - `400 expired_token`: kod wygasł lub został już użyty;
   - `200`: tokeny jak przy logowaniu hasłem.
4. Kod jest jednorazowy i żyje 10 minut. Alfabet ma 23 znaki bez znaków
   mylących, kod ma 8 znaków (około 36 bitów). Zgadywanie ograniczają limity:
   20 nieudanych prób na adres i 10 na konto w oknie 15 minut.

Endpointy zatwierdzania (wymagają sesji):
`GET /api/auth/device/lookup?code=` oraz `POST /api/auth/device/approve`
z ciałem `{code, approve}`.

### Urządzenia i wylogowanie

| Wywołanie | Co robi |
|---|---|
| `GET /api/auth/devices` | urządzenia konta z sesjami; `current_device`, `current_session` |
| `PUT /api/auth/devices/{id}` `{name}` | zmiana nazwy (pusta: nazwa z aplikacji) |
| `DELETE /api/auth/devices/{id}` | wylogowanie urządzenia |
| `DELETE /api/auth/sessions/{id}` | wylogowanie jednej sesji |
| `POST /api/auth/sessions/revoke-others` | „Wyloguj wszystkie inne” |
| `POST /api/auth/logout` | wylogowanie bieżącej sesji |

Administrator ma do dyspozycji:

- `GET /api/admin/users/{id}/devices` (urządzenia i ostatnie logowania);
- `PUT /api/admin/devices/{id}/blocked`;
- `DELETE /api/admin/devices/{id}/sessions`;
- `DELETE /api/admin/sessions/{id}`;
- `DELETE /api/admin/users/{id}/sessions`;
- `GET /api/admin/logins` (filtry i `format=csv`);
- `GET` i `PUT /api/admin/clients/settings`.

Zdalne wylogowanie widać od razu:

- token przestaje działać przy następnym żądaniu;
- otwarte gniazdo `/api/notifications/socket` dostaje
  `{"type":"signed_out"}` i się zamyka;
- `{"type":"new_device", app, platform, name}` informuje o nowym urządzeniu
  na koncie.

### Tokeny w adresach

- **Natywne aplikacje** nie wkładają tokenu sesji do adresu:
  - obrazy pobierają z nagłówkiem `Authorization`;
  - strumienie mają w `stream_url` bilet `?ticket=` związany z jedną pozycją.
- **Gdy odtwarzacz nie umie wysłać nagłówka**, klient pobiera
  `POST /api/auth/media-token`. Ten token jest ważny 15 minut, podpisany,
  działa tylko dla obrazów i plików mediów, a nie dla JSON. Klient wkłada go
  jako `?token=m1.…`.
- **Panel web** wysyła ciasteczko sesji, które serwer przyjmuje wyłącznie dla
  obrazów i plików mediów, więc adresy obrazów nie zawierają tokenu.
- `?token=<token sesji>` działa dalej dla starszych klientów.

### Bezpieczeństwo logowania

- Hasła są haszowane Argon2id. Nieistniejące konto kosztuje tyle samo czasu
  i daje ten sam błąd, więc nie da się ustalić, czy konto istnieje.
- Limity są trwałe (w bazie) i wynoszą:
  - 10 nieudanych prób na konto w 15 minut, potem 15 minut blokady;
  - 30 prób na adres w 15 minut, potem 30 minut blokady.
- Odpowiedź limitu to `429` z `Retry-After` i `retry_after`.
- Dziennik logowań `login_events`:
  - zapisuje sukces lub porażkę, powód, aplikację, urządzenie i skrócony
    adres IP;
  - przechowuje wpisy 180 dni (ustawialne);
  - nie zawiera haseł ani tokenów.
- Tokeny w bazie są przechowywane wyłącznie jako skróty SHA-256.

## 5. Format błędów

Każdy błąd `/api/*` ma ciało JSON:

```json
{
  "error_code": "too_many_attempts",
  "message": "Too many failed sign-in attempts. Try again later.",
  "message_pl": "Zbyt wiele nieudanych prób logowania. Spróbuj ponownie później.",
  "retry_after": 877
}
```

Nawet `404` nieznanej ścieżki ma ciało (`not_found`). Klient sprawdza
najpierw status, potem `error_code`.

Najważniejsze kody:

| Status | `error_code` | Znaczenie |
|---|---|---|
| 401 | `invalid_credentials` | złe hasło lub konto |
| 401 | `invalid_token`, `missing_token`, `session_expired` | token wygasł lub został unieważniony: odśwież albo zaloguj |
| 401 | `invalid_refresh_token`, `refresh_token_reused` | odświeżenie niemożliwe: zaloguj |
| 403 | `device_blocked` | administrator zablokował urządzenie |
| 403 | `password_change_required` | najpierw zmiana hasła |
| 426 | `client_update_required` | wersja aplikacji poniżej minimum; w ciele `update_url` i `message` |
| 400 | `bad_request` | treść żądania nie pasuje; `detail` mówi, co (Faza 49, wcześniej 422 bez JSON) |
| 413 | `payload_too_large` | treść żądania za duża |
| 415 | `unsupported_media_type` | brak `Content-Type: application/json` |
| 429 | `too_many_attempts` | limit prób; patrz `retry_after` |
| 503 | `server_not_ready` | serwer nieskonfigurowany albo baza niedostępna |
| 0 / brak odpowiedzi | — | serwer niedostępny (po stronie klienta) |

## 6. Wykrywanie w sieci lokalnej

Serwer ogłasza się przez mDNS / DNS-SD jako `_lisek._tcp.local.`. Rekord TXT
zawiera:

- `id` (`server_id`), `name`, `version`;
- `api` (wersja API);
- `path` (`/api`);
- `scheme` (`http` albo `https`).

Konfiguracja:

- Port to `LISEK_DISCOVERY_PORT`, w drugiej kolejności `LISEK_PUBLIC_PORT`,
  na końcu port serwera. Za proxy ustaw port, który otwierają ludzie.
- Ogłaszanie wyłącza Panel → Aplikacje albo `LISEK_DISCOVERY=0`.

Klient po swojej stronie:

1. przegląda `_lisek._tcp`;
2. dla każdego wyniku buduje `scheme://host:port`;
3. sprawdza adres przez `GET /api/client/hello` (`product`, `server_id`);
4. pokazuje listę po nazwie.

Serwer widziany pod dwoma adresami rozpoznaje się po `server_id`.

## 7. Obrazy i kompresja (Faza 41)

Wszystko w tym rozdziale jest opcjonalne. Klient, który nic nie zmieni,
działa jak dotąd.

### Mniejsze kopie obrazów: `?w=`

Gdy `features` zawiera `image_variants`, adresy obrazów przyjmują `?w=<px>`.
Serwer oddaje wtedy kopię pomniejszoną do szerokości `w`, z zachowaniem
proporcji. Dotyczy to: plakatu, tła, logo i miniatury pozycji
(`/api/media/{id}/poster|backdrop|logo|thumb`), plakatu sezonu, obrazów
kolekcji, zdjęć osób, okładek albumów, audiobooków i e-booków, miniatur
rozdziałów, avatarów, logo kanałów TV i Live TV oraz `/iptv/poster` i
`/iptv/logo`.

- `w` zaokrągla się w górę do najbliższego kroku z `image_variants`
  (dziś 342, 500, 780, 1280). Pytaj o same kroki, wtedy pamięć podręczna
  klienta trzyma jedną kopię na rozmiar.
- `w` większe od największego kroku oznacza oryginał.
- Kopia nigdy nie jest większa od oryginału. Mały oryginał wraca bez zmian.
- `w` niebędące dodatnią liczbą (`abc`, `0`) daje `400` z kodem
  `invalid_width`.
- Format:
  - przeglądarka z `Accept: image/webp` dostaje WebP;
  - inne klienty dostają format źródła: JPEG, albo PNG z zachowaną
    przezroczystością;
  - odpowiedź z `?w=` ma `Vary: Accept`.
- Uszkodzony lub zbyt duży plik wraca jako oryginał, bez błędu.

Kadry gry Lisie Oko (`/api/games/lisie-oko/frame/...`) nie mają kopii ani
długiego cache. `?w=` jest tam ignorowane.

### Cache obrazów

- Każdy obraz ma `ETag`. Ponowne pytanie z `If-None-Match` daje `304` bez
  treści. Dla kopii `?w=` ETag jest osobny dla każdego kroku i formatu.
- `Cache-Control` zależy od adresu:

  | Adres | `Cache-Control` |
  |---|---|
  | Avatary z `?v=` (wersja z serwera, np. `avatar_url`) | `private, max-age=31536000, immutable` |
  | Miniatury rozdziałów | `private, max-age=31536000, immutable` |
  | Okładki książek i albumów | `private, max-age=3600` |
  | Pozostałe obrazy | `private, no-cache` (zawsze rewalidacja, czyli `304`) |

  `?v=` w innych adresach traktujemy jak licznik „odśwież” klienta, nie jak
  wersję treści.
- Obrazy wymagają sesji, więc cache jest zawsze `private`. Nie wolno ich
  trzymać we wspólnym cache pośredniczącym.

### Kompresja odpowiedzi

Gdy `features` zawiera `http_compression`, serwer kompresuje gzipem albo
brotli JSON i inne teksty (XMLTV, lista M3U kanałów IPTV, CSV). Robi to
tylko wtedy, gdy klient wyśle `Accept-Encoding`, i tylko dla treści od
1 KiB w górę.

- Typowa lista biblioteki zmniejsza się kilkukrotnie (liczby w
  `docs/perf/WYNIKI.md`).
- Nigdy nie są kompresowane:
  - wideo, audio, playlisty i segmenty HLS;
  - obrazy i pliki e-booków;
  - odpowiedzi `206` (Range);
  - WebSocket i kadry gry.
- Skompresowana odpowiedź ma słaby ETag (`W/"..."`) i
  `Vary: Accept-Encoding`. `If-None-Match` działa z obiema postaciami.
- Bez `Accept-Encoding` odpowiedzi są takie jak przed Fazą 41.
- Za reverse proxy, które samo kompresuje, kompresję serwera wyłącza
  `LISEK_HTTP_COMPRESSION=0`.

Przykłady w klientach:

- OkHttp (Android) sam wysyła `Accept-Encoding: gzip` i rozpakowuje.
- `URLSession` (iOS) robi to samo dla gzip.
- reqwest (Desktop) potrzebuje cech `gzip` i `brotli`.

Szczegóły i przykłady kodu: `INTEGRACJA_KLIENTA_OBRAZY_KOMPRESJA.md`.

## 8. Zgłaszanie problemów (Faza 42)

Gdy `features` zawiera `bug_reports`, aplikacja może pokazać „Zgłoś problem”.
Limity są w powitaniu w `bug_reports`: `max_description` (5000 znaków),
`max_log_bytes` (256 KB), `max_screenshot_bytes` (5 MB).

`POST /api/reports` (zalogowane konto), `multipart/form-data`:

- część `report` (`application/json`): `description` (wymagany, 1–5000
  znaków), opcjonalnie `category` (`playback`, `ui`, `account`, `downloads`,
  `other`; inne wartości zapisują się jako `other`), `app_version`,
  `platform`, `os_version`, `device`, `language`, `screen` (do 200 znaków),
  `media_id`, `log` (serwer zostawia koniec, 256 KB);
- część `screenshot` (opcjonalna): PNG, JPEG albo WebP, do 5 MB. Typ serwer
  sprawdza po pierwszych bajtach pliku.

Odpowiedzi: `201 {"id", "created_at"}`, `400` (`description_required`,
`description_too_long`, `bad_report`), `413 payload_too_large` (cała treść
ponad 6 MB albo obraz ponad 5 MB), `415 unsupported_image`,
`429 rate_limited` z `Retry-After` (5 zgłoszeń na godzinę i 20 na dobę na
konto).

Serwer czyści dziennik z tokenów i haseł także po swojej stronie. Brakujące
pola uzupełnia z nagłówków `X-Lisek-*` i `User-Agent`. Zgłoszenia czytają
tylko administratorzy: `GET /api/admin/reports` (`status`, `limit`, `before`),
`GET /api/admin/reports/count`, `GET /api/admin/reports/{id}`,
`GET /api/admin/reports/{id}/screenshot`, `PATCH /api/admin/reports/{id}`
(`status`, `admin_note`), `DELETE /api/admin/reports/{id}`. W panelu web jest
to karta Admin → Zgłoszenia. Administratorzy z włączonymi powiadomieniami
dostają `{"type": "bug_report"}` przez gniazdo powiadomień.

Rozwiązane zgłoszenia znikają po 90 dniach, pozostałe po 365 dniach. Obrazy
leżą w `<config>/reports/`.

## 9. Zdalne sterowanie z panelu administratora (Faza 43)

Gdy `features` zawiera `remote_commands`, administrator może z „Panelu
głównego” sterować aplikacją. Powitanie podaje polecenia, które serwer zna
(`remote_commands`), i wersję protokołu (`remote_protocol`, teraz 1).

### Kanał

To samo gniazdo, co powiadomienia: `GET /api/notifications/socket`
(WebSocket). Od Fazy 49 pierwsza ramka musi przyjść w 3 s od otwarcia,
a nagłówek `Origin` (wysyłają go tylko przeglądarki) musi wskazywać ten sam
serwer; inaczej `403`.

- Pierwsza ramka niesie token i dodatkowo listę poleceń, które aplikacja
  naprawdę wykona:

  ```json
  {"token": "…", "remote": ["pause", "resume", "stop", "seek", "goto_home", "message", "reload"], "app": "androidtv"}
  ```

- Aplikacja, która nie poda `remote`, nie dostanie żadnego polecenia. Panel
  pokazuje wtedy przyciski wyszarzone z objaśnieniem: „ta wersja aplikacji
  tego nie obsługuje”.
- Aplikacja trzyma gniazdo otwarte, dopóki jest zalogowana.
- Po zerwaniu łączy się ponownie z rosnącą przerwą (2 s, 4 s, … do 60 s).

### Polecenie i potwierdzenie

Serwer wysyła:

```json
{"type": "remote_command", "v": 1, "id": "1a2b3c4d-…", "command": "pause"}
```

Aplikacja odpowiada (ramka tekstowa w tym samym gnieździe) w ciągu 5 s:

```json
{"type": "remote_ack", "id": "1a2b3c4d-…", "ok": true, "state": "paused"}
```

- Przy niepowodzeniu: `"ok": false` i `"error"`, na przykład
  `nothing_playing`, `unsupported`, `bad_parameters` albo `failed`.
- Panel pokazuje to, co aplikacja odpowiedziała. Brak odpowiedzi w 5 s
  pokazuje jako „brak odpowiedzi aplikacji”.
- `state` po poleceniu: `paused`, `playing`, `stopped`, `home`, `shown`,
  `reloading` albo `idle`.
- Nieznana wersja `v` albo nieznane polecenie: odpowiedz `ok: false`,
  `error: "unsupported"`.

| Polecenie | Parametry | Co robi aplikacja |
|---|---|---|
| `pause` | brak | Wstrzymuje wideo lub audio, które gra |
| `resume` | brak | Wznawia odtwarzanie |
| `stop` | `note`? (do 120 znaków) | Kończy odtwarzanie, wychodzi z odtwarzacza; `note` pokazuje jak wiadomość |
| `seek` | `seconds` (od -3600 do 3600, bez zera) | Przewija o tyle sekund |
| `goto_home` | `note`? | Wstrzymuje odtwarzanie i przechodzi na ekran startowy; nie wylogowuje |
| `message` | `title` (do 80), `text` (do 500), `level` (`info` lub `warning`), `duration_seconds` (0–300; 0 to „do zamknięcia”), `pause_video` | Nakładka na cały ekran, także nad odtwarzaczem |
| `reload` | brak | Odświeża aplikację lub stronę |

Teksty to zwykły tekst. Serwer usuwa z nich `<`, `>` i znaki sterujące, a
aplikacja nie interpretuje ich jako HTML ani Markdown.

### Nakładka wiadomości

- Jest nad wszystkim, także nad wideo na pełnym ekranie.
- Ma jeden przycisk „OK”, który od razu dostaje fokus: na TV zamyka go OK lub
  Enter na pilocie, na telefonie dotknięcie, a w każdej aplikacji także Wstecz
  lub Esc.
- Po `duration_seconds` zamyka się sama.
- Przy `pause_video` wideo czeka do jej zamknięcia, a potem gra dalej.

### Wiadomości do aplikacji niepołączonych

- „Wiadomość” do sesji bez otwartego gniazda czeka na serwerze do 10 minut i
  przychodzi zaraz po połączeniu.
- Pozostałe polecenia działają tylko na żywo; panel pokazuje wtedy
  „aplikacja nie jest połączona”.

Wylogowanie i blokada urządzenia z panelu to istniejące
`DELETE /api/admin/sessions/{id}` i `PUT /api/admin/devices/{id}/blocked`
(rozdział 4). Aplikacja dostaje wtedy `signed_out`.

### Dla administratora (API panelu)

`POST /api/admin/dashboard/command`:

- Treść: `{"command": …, "session_id"}` albo `{"command": "message", "user_id"}`
  albo `{"command": "message", "all": true}`, plus parametry z tabeli.
- Odpowiedź: `{"id", "deliveries": [{"session_id", "outcome", "state", "error"}]}`.
  `outcome` to jedno z: `ok`, `failed`, `unsupported`, `timeout`, `queued`,
  `offline`.
- Limity: 30 poleceń na minutę na administratora (429).
- Każde polecenie trafia do dziennika audytu (`GET /api/admin/dashboard/audit`).

## 10. Usuwanie, re-upload i brakujące pliki (Faza 46)

Gdy `features` zawiera `file_status`, serwer zna stan plików. Gdy zawiera
`item_removal`, administrator może usuwać pozycje i czekać na ich nową
wersję (re-upload).

### Stan pliku pozycji

`GET /api/media/{id}/file-status` (każdy zalogowany, który widzi pozycję):

```json
{"state": "missing", "missing_since": "2026-12-21T09:00:00Z", "reuploaded_at": null, "reupload_change": null}
```

- `state`: `missing` albo `null`. Stan pośredni (pierwsze sprawdzenie bez
  pliku) nie wychodzi poza serwer.
- Przy `missing` pokaż pozycję z oznaczeniem „Niedostępne”, bez przycisku
  odtwarzania. Strona szczegółów działa dalej.
- `reuploaded_at` jest ustawione przez `badge_days` dni (domyślnie 7) po
  podmianie pliku. Pokaż wtedy „Zreuploadowano”.
- `reupload_change`: `{"before": {...}, "after": {...}}` z polami `height`,
  `size`, `video_codec`, `duration`. Pokaż tylko te, które się różnią.

`GET /api/media/file-flags` (każdy zalogowany) zwraca znaczniki kart całej
biblioteki naraz:

```json
{"reuploaded": [{"id": "…", "series_item_id": "…", "reuploaded_at": "…", "missing": false}], "missing": ["…"]}
```

- Pobieraj najwyżej co 5 minut.
- `series_item_id` to karta serialu, którego odcinek podmieniono.
- „Niedostępne” wygrywa z „Zreuploadowano”.

### Odtwarzanie pliku, którego nie ma

`POST /api/media/{id}/playback` odpowiada `404` z
`error_code: "media_file_unavailable"`. Pokaż komunikat „Plik niedostępny”
i nie próbuj ponownie w pętli. Serwer przy tej okazji sprawdza plik:
pozycja może po chwili dostać stan `missing`.

Pozycji z brakującym plikiem nie ma w telewizji, grach (Lisie Oko,
zestawy dnia), „Losuj” ani w „Oglądaj dalej”.

### Pozycja usunięta w trakcie oglądania

Gdy administrator usunie oglądaną pozycję i zaznaczy „Zakończ trwające
odtwarzanie”, aplikacja dostaje polecenie `goto_home` z `note`
(rozdział 9). Bez obsługi poleceń zdalnych kolejne zapytania o sesję
zwrócą `404`: wyjdź wtedy z odtwarzacza.

Pozycja usunięta z Liska ma nowy identyfikator, jeśli wróci (skan).
Zapamiętane w aplikacji identyfikatory mogą zwracać `404 media_not_found`:
usuń je po cichu z lokalnych list.

### Dla administratora

Wszystkie pod `/api/admin/files/…`, tylko dla kont administratora (zwykłe
konto i klucz API: `403`). Limit: 30 zapytań na minutę na administratora
dla operacji zmieniających (`429 rate_limited`).

| Zapytanie | Co robi |
|---|---|
| `POST /plan` | Podgląd (tylko odczyt): `{item_id, scope: item\|season\|series, season?, mode: library\|disk\|reupload_keep\|reupload_delete, exclude_from_scan, keep_companions, skip_items}` |
| `POST /remove` | `{plan, plan_id, confirm?, end_sessions}`; wynik dla każdego pliku osobno |
| `GET /reuploads` | Grupy oczekujących re-uploadów i historia |
| `POST /reuploads/{group}/extend` | `{days}` (1–30), najwyżej 30 dni od teraz |
| `DELETE /reuploads/{group}` | Anuluje; zachowane dane widzów przepadają |
| `GET /missing` | Brakujące pliki, sugestie „przeniesiony plik”, alarmy magazynu, pliki w trakcie wgrywania, postęp sprawdzania |
| `POST /missing/actions` | `{action: recheck\|snooze\|remove\|remove_reupload, ids}` |
| `POST /relink` | `{missing_id, candidate_id}`: pozycja dostaje ścieżkę przeniesionego pliku, zachowuje dane |
| `POST`, `GET`, `DELETE /check` | Sprawdzanie plików: start (`{scope: all\|library\|items, id?, ids?}`), postęp, przerwanie |
| `GET`, `PUT /settings` | Ustawienia „Zarządzanie plikami” |
| `GET`, `DELETE /exclusions` | Pliki wykluczone ze skanu; `DELETE` z `{library_id, file_path}` przywraca |
| `GET /badge` | `{missing, alerts, waiting}` dla liczników |

- Usuwanie z dysku i usuwanie sezonu lub serialu wymaga `confirm`:
  `USUŃ`, `USUN`, `DELETE` albo dokładny tytuł.
- Kody błędów (pole `error_code`): `plan_stale` (409, pobierz plan
  ponownie), `operation_running` (409), `scan_running` (409),
  `confirmation_required` (400), `read_only_storage` (409),
  `nothing_to_remove` (400), `already_waiting` (409), `items_gone` (404),
  `check_running` (409), `rate_limited` (429), `invalid_request` (400).

## 11. Wersje pliku i problemy z biblioteką (Faza 51)

Wersja API zostaje `1`. Aplikacja, która nic nie zmieni, działa dalej: domyślny
plik filmu lub odcinka jest odtwarzany jak dotąd.

### Wersje

`GET /api/media/{id}/versions` zwraca pliki jednego filmu lub odcinka, domyślny
pierwszy, albo pustą listę, gdy plik jest jeden:

```json
[
  {"id": "…", "main": true, "height": 1080, "codec": "h264", "size": 8123456789, "duration_seconds": 7265.0, "file_name": "Film (2010).mkv", "label": null},
  {"id": "…", "main": false, "height": 2160, "codec": "hevc", "size": 51234567890, "duration_seconds": 7265.0, "file_name": "Film (2010) - 4K.mkv", "label": null}
]
```

- `id` wersji działa w tych samych endpointach co `id` pozycji:
  `/api/media/{id}/details`, odtwarzanie, napisy, miniatury.
- Postęp i „obejrzane” są wspólne: serwer zapisuje je przy pozycji głównej.
- `label` to nazwa wersji odczytana z nazwy pliku („Director's Cut”, „Extended”)
  albo `null`. Bez niej pokaż rozdzielczość.
- `GET /api/media/{id}` z `id` wersji zwraca pozycję główną, tak jak `id`
  odcinka zwraca serial.
- Wersje nie pojawiają się na listach, w wyszukiwarce ani w następnym odcinku.

### Po scaleniu przez administratora

- Odcinki zachowują swoje `id`. Drugi plik tego samego odcinka lub filmu staje
  się wersją (jego `id` dalej działa) albo znika (`404`, jak po usunięciu).
- `id` serialu to `id` jednej z jego pozycji, więc karta usuniętego duplikatu
  prowadzi do serialu, z którym go scalono.

### Data i plakietka „Nowy”

`badge` „nowy film”, „nowy serial” i „nowy sezon” dotyczy pozycji znalezionych
po pierwszym skanie biblioteki. Kształt pola się nie zmienił.

### Dla administratora

Wszystkie pod `/api/admin/library-health…`, tylko dla kont administratora
(zwykłe konto: `403`, klucz API: `401`). Limit zmian: 60 na minutę na administratora
(`429 rate_limited`).

| Zapytanie | Co robi |
|---|---|
| `GET /` | Lista: `group` (`duplicates`, `unmatched`, `artwork`, `read_errors`, `naming`) albo `kind`, `status` (`open`, `ignored`), `library_id`, `search`, `limit` (1–200), `offset` |
| `GET /summary` | Liczniki, postęp sprawdzania, `can_back_up` |
| `POST /recheck` | `{library_id?, item_ids?}`: sprawdza w tle, podane pliki odczytuje od nowa |
| `POST /ignore`, `POST /unignore` | `{ids}` (1–500) |
| `POST /merge-preview` | `{kind: series\|movie\|episode, ids, target?, second_file: version\|exclude, keep_files?}`: tylko odczyt, zwraca `plan_id` |
| `POST /merge` | `{request, plan_id}` |
| `POST /merge-all` | `{ids, second_file, without_backup}`: tylko pewne duplikaty, po kopii bazy |
| `POST /split/{item_id}` | Wersja staje się osobną pozycją |
| `GET /merges` | Sto ostatnich scaleń |
| `GET`, `PUT /settings` | `{provider_titles, all_artwork, numbering_gaps, decode_warnings}` |

Dopasowania sprzeczne z nazwą: `doubtful_match` (grupa `unmatched`: inny tytuł
i inny rok, niż mówi nazwa) ma w `details` pola `asked_title`, `year`,
`matched_title`, `matched_year`; `wrong_name_id` (grupa `naming`: identyfikator
w nazwie należy do innej produkcji i serwer go pomija) ma `wrong_ids`,
`matched_title`, `matched_year` i właściwe `ids`.

Pozostałe nowe: `POST /api/admin/scan-jobs/{id}/cancel` (skan kończy ze stanem
`cancelled`, zapisane pozycje zostają), `POST /api/admin/libraries/{id}/dates`
(`{source: file|scan}`) i pole `added_date` (`auto`, `file`, `scan`) w bibliotece.

Kody błędów: `plan_stale` (409, pobierz podgląd ponownie), `operation_running`,
`scan_running`, `check_running`, `no_backup`, `backup_failed` (409),
`items_gone` (404), `items_mixed`, `wrong_count`, `invalid_request` (400).

## 12. Dźwięk

### Dolby w HLS

Od 2026-12-24 strumień HLS działa także z dźwiękiem AC-3 i E-AC-3: skopiowanym
z pliku i zrobionym przez serwer (dźwięk wielokanałowy dla klienta, który podał
`eac3` i co najmniej 6 kanałów). Wcześniej `master.m3u8` odpowiadał
`503`. Obejście „przy błędzie graj oryginał” może zostać dla starszych serwerów.

Pierwszy segment po przewinięciu może mieć trochę dźwięku, a przy przerwie
w ścieżce dźwiękowej także obrazu, sprzed swojego początku. Znaczniki czasu są
prawdziwe, odtwarzacz pomija to sam.

### Muzyka i audiobooki w formacie, którego klient nie gra

`native: true` znaczy, że plik grają przeglądarki, także Ogg Vorbis i Opus.
Klient, który tego formatu nie gra (iPhone i Ogg), prosi o MP3:

- `GET /api/music/tracks/{id}/stream?convert=true`
- `GET /api/audiobooks/files/{id}/stream?convert=true`

Odpowiedź jest taka jak dla `native: false`: `audio/mpeg` 256 kb/s bez `Range`,
przewijanie to nowe zapytanie ze `start` w sekundach. Format pliku mówi pole
`codec`. Serwer umie to, gdy `features` zawiera `audio_convert`; starszy pomija
parametr i wysyła oryginał.

## 13. Boty i integracje (Faza 52)

- Boty, skrypty i automatyzacje używają kluczy API i adresów `/api/bot/*`, opisanych
  w `API_BOTY.md`. Aplikacje natywne ich nie potrzebują: logują się kontem.
- Nowe kody błędów (tylko przy kluczach API): `missing_api_key`, `invalid_api_key`,
  `api_key_expired`, `missing_scope`, `ip_not_allowed`, `api_key_limited`,
  `rate_limited`, `too_many_streams`, `cursor_expired`.
- Klucz IPTV z limitem żądań dostaje przy liście kanałów i przewodniku
  `429 rate_limited` z `Retry-After`. Strumienie nie są liczone.
- Usunięte: `GET`, `POST /api/admin/webhooks`, `DELETE /api/admin/webhooks/{id}` i
  `GET /api/admin/webhooks/deliveries`. Zastępuje je `/api/admin/notify/*`. Używał
  ich tylko panel web, żadna aplikacja natywna, więc wersja API zostaje `1`.
- `GET /api/admin/dashboard/errors` ma nowe pole `paused_targets` (cele powiadomień
  wstrzymane po błędach).

## 14. Panel administratora w aplikacji (Faza 53)

Flaga `panel_ticket` w `features`. Panel to aplikacja webowa serwera, a jej sesja
jest w osobnym ciasteczku. Aplikacja nie wkłada do strony swojego tokenu, tylko
bierze bilet:

1. `POST /api/admin/panel-ticket` z tokenem aplikacji i ciałem `{"in_app": true}`
   (panel w WebView aplikacji) albo `{"in_app": false}` (przeglądarka).
2. Odpowiedź: `{"path": "/open-panel?app=1#<bilet>", "expires_in": 60}`. Otwórz
   `{serwer}{path}` w całości, razem z częścią po `#`.
3. Strona zamienia bilet na ciasteczko i przechodzi do `/admin`. Bilet działa raz.

Zasady dla WebView:

- Pokazuj pozycję tylko, gdy `GET /api/auth/me` ma `is_admin: true`. Zwykłe konto
  dostaje `403`.
- `404` oznacza starszy serwer: otwórz `{serwer}/admin`, strona poprosi o
  zalogowanie.
- W WebView otwieraj tylko adresy tego serwera, resztę w przeglądarce.
- Przy zamknięciu odczytaj ciasteczko `lisek_session`, wywołaj z nim `POST
  /api/auth/logout` i wyczyść dane WebView. Sesja aplikacji zostaje.
- Z `in_app: true` sesja panelu należy do urządzenia aplikacji, więc na liście
  urządzeń nie przybywa wpisów. Strona nie nasłuchuje wtedy zdalnych poleceń, bo
  robi to aplikacja.
- Pliki (dzienniki, eksporty) panel tworzy na stronie. Jeśli WebView nie umie ich
  zapisać, zaproponuj otwarcie w przeglądarce.
