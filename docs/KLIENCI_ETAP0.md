# Faza 37, Etap 0: klienci, logowanie i komunikacja z serwerem

Badanie kodu przed zmianami (2026-12-13): serwer `LisekMovie-app` oraz trzy aplikacje
`LisekMovie-Android`, `LisekMovie-Desktop`, `LisekMovie-iOS` w stanie z dysku.

## 1. Stos i logowanie każdego klienta

| | Android / Android TV | Desktop | iOS |
|---|---|---|---|
| Język, UI | Kotlin, Jetpack Compose (natywne), jedno APK; TV rozpoznawane przez `FEATURE_LEANBACK` (`Capabilities.isTv`) | Rust (edycja 2024), Iced 0.14 (natywne), odtwarzacz libmpv; Windows/Linux/macOS | Swift, SwiftUI (natywne), AVPlayer |
| HTTP | OkHttp + kotlinx.serialization (`data/ApiClient.kt`) | reqwest + rustls z przypinaniem certyfikatu (`lisek-core/src/client.rs`) | URLSession (`Data/ApiClient.swift`) |
| Ekran logowania | `ui/servers/LoginScreen.kt`: nazwa + hasło (na TV też, z klawiaturą ekranową) | ekran serwera: nazwa + hasło | `UI/Servers/LoginView.swift`: nazwa + hasło |
| Adres serwera | SharedPreferences (`ServerStore`, lista serwerów) | plik konfiguracyjny w katalogu aplikacji (`lisek-storage/servers.rs`) | UserDefaults (`ServerStore`) |
| Token | SharedPreferences zaszyfrowane kluczem AES-GCM z Android Keystore | systemowy magazyn: Windows Credential Manager / macOS Keychain / Secret Service (`keyring`); bez demona sesja tylko w pamięci | Keychain, `AfterFirstUnlockThisDeviceOnly` |
| device_id | losowy UUID w zwykłych SharedPreferences (nie szyfrowany, ale to nie sekret) | losowy UUID w pliku instalacji (`installation.rs`) | losowy UUID w UserDefaults |
| Nazwa urządzenia | `Build.MANUFACTURER + MODEL` | nazwa hosta | `UIDevice.model` (np. „iPhone”) |
| Odnawianie sesji | brak: token 30 dni, potem 401 | brak | brak |
| 401 | `onUnauthorized` → usuwa token, ekran logowania | `Message::SessionLost` → ekran logowania | `sessionExpired()` → usuwa token z Keychain, komunikat |
| Wylogowanie | `POST /api/auth/logout`, usunięcie tokenu | `POST /api/auth/logout`, usunięcie z keyringu | `POST /api/auth/logout`, usunięcie z Keychain |

**Wszyscy trzej klienci już się przedstawiają**, choć serwer z tego prawie nie korzysta:

- ciało logowania: `client`, `device`, `device_id`, `client_version` (serwer zapisuje trzy
  pierwsze w `sessions`, `client_version` odrzuca);
- każde żądanie: `Authorization: LisekMovie Client="LisekMovie Android", Device="…",
  DeviceId="…", Version="0.4.0", Token="…"` (serwer czyta tylko `Token`);
- User-Agent: Desktop `LisekMovie-Desktop/0.4.2`, Android domyślny `okhttp/x`
  (ExoPlayer: `…ExoPlayerLib…`), iOS `LisekMovie/… CFNetwork/… Darwin/…`.

Android TV wysyła ten sam `Client="LisekMovie Android"`: serwer nie odróżni telewizora od
telefonu bez zmiany w aplikacji (albo heurystyki po nazwie urządzenia).

## 2. Komunikacja

- JSON pod `/api/*`, nagłówek `Authorization` jak wyżej. Natywni klienci **nigdy** nie
  wkładają tokenu sesji do adresu: obrazy pobierają z nagłówkiem, strumienie wideo
  mają w `stream_url` bilet `?ticket=` związany z jedną pozycją, pobrania mają
  `download-ticket`.
- Odtwarzanie: `POST /api/media/{id}/playback/start` z listą możliwości klienta →
  direct play albo HLS (`master.m3u8?ticket=`); napisy WebVTT; postęp
  `POST …/progress` co kilka sekund (to jest heartbeat Fazy 35); muzyka i książki
  `/api/activity/heartbeat` (web) lub własne endpointy postępu.
- Rodzina klienta w `ClientCapabilities.family` (chrome/edge/firefox/safari/tv/unknown):
  natywne aplikacje wysyłają `unknown`, więc statystyki pokazują je jako „nieznane”.
- Błędy: większość `{error_code, message}`, część pusta (np. 404 nieznanej ścieżki).
- Zmiana adresu serwera: każdy klient rozpoznaje serwer po adresie (brak `server_id`),
  więc ten sam serwer pod IP z LAN i pod domeną to dwa wpisy i dwie sesje.
- HTTPS z własnym certyfikatem: Desktop i Android przypinają odcisk SHA-256 (TOFU), iOS
  korzysta z ATS (tylko zaufane certyfikaty lub wyjątki w ADR-002).
- Desktop zgłosił w `proposals/SERVER_TODO.md`: publiczny `/api/system/info`
  (`server_id`, `api_version`, `features`), jednolity format błędów, przyjmowanie
  `client_version`, lista i unieważnianie sesji. Android zgłosił w
  `proposals/QUICK_CONNECT.md` logowanie kodem dla TV.

## 3. Serwer dziś

- Hasła: **Argon2id** (`lisek-auth`, domyślne parametry), weryfikacja na wątku blokującym.
  Nieistniejące konto weryfikowane względem stałego skrótu (ten sam koszt czasu) i ten
  sam błąd `invalid_credentials` — konta nie da się wyliczyć.
- Tokeny: 256 bitów losowych, w bazie tylko SHA-256 (`sessions.token_hash`). Stały
  czas życia 30 dni (15 min dla konta z hasłem tymczasowym), bez odnawiania.
- `sessions`: `client`, `device`, `device_id` (wolny tekst z logowania), `created_at`,
  `last_seen_at` (odświeżane najwyżej raz na minutę), `expires_at`.
- Limity: w pamięci, okno 15 min, 10 nieudanych prób na adres IP i 30 na nazwę konta;
  429 z `Retry-After` przed liczeniem Argon2. `X-Forwarded-For` tylko od zaufanych proxy.
- Zmiana hasła kasuje wszystkie sesje konta i wydaje nową dla bieżącego urządzenia.
- `?token=` (token sesji w adresie) akceptowany **tylko** dla obrazów i plików
  muzyki/książek (`is_image_path`) — używa go panel web (`<img>`, `<audio>`).

**Luki:**

1. Brak listy urządzeń, brak unieważniania pojedynczej sesji poza bieżącą, brak „wyloguj
   pozostałe” dla użytkownika i admina.
2. Brak dziennika logowań (tylko `tracing::warn!` bez konta), więc admin nie widzi ataków.
3. Panel web wkłada pełny token sesji (30 dni) w adresy obrazów i audio: trafia do historii
   przeglądarki, logów reverse proxy i nagłówka Referer.
4. Brak odnawiania: po 30 dniach użytkownik musi wpisać hasło (na TV pilotem).
5. Limiter tylko w pamięci i bez opóźnień narastających; restart czyści liczniki.
6. Nagłówki klienta ignorowane; wersja aplikacji odrzucana; brak rozróżnienia TV.
7. Brak endpointu powitalnego (`server_id`, wersja API, funkcje, minimalna wersja klienta).
8. Wolny tekst `client/device` z logowania zapisywany bez limitu długości i znaków.

## 4. Różnice między klientami

- **Android TV**: pilot, brak wygodnej klawiatury → logowanie kodem/QR jako główna droga.
- **iOS**: brak pracy w tle poza odtwarzaniem audio; odświeżenie tokenu musi się dziać
  przy wznowieniu aplikacji lub przy pierwszym 401.
- **Desktop**: wiele architektur (x64, arm64, Apple Silicon); własny aktualizator (MSI,
  AppImage, DMG); nazwa komputera jako nazwa urządzenia.
- **Web**: token w ciasteczku (nie HttpOnly — czytany też przez SSR), identyfikacja tylko
  z User-Agent.

## 5. Architektura (decyzja)

1. **Tożsamość klienta** = deklaracja, nie dowód. Źródła w kolejności: nagłówki
   `X-Lisek-*` → pola `Authorization` (`Client`, `Device`, `DeviceId`, `Version` — działa
   ze **starymi** aplikacjami bez aktualizacji) → ciało logowania → User-Agent. Wynik
   znormalizowany: `app` ∈ {web, android, androidtv, desktop, ios, api, unknown},
   etykieta, platforma, wersja, system, architektura, `device_id`, nazwa. Wszystko
   przycięte i oczyszczone. Nigdy nie decyduje o dostępie.
2. **Urządzenia** (`devices`) per konto i `device_id`; sesje wskazują urządzenie;
   istniejące sesje dostają urządzenie „Nieznane urządzenie” w migracji.
3. **Tokeny**: stare logowanie bez zmian (token 30 dni). Nowe: `"refresh": true` w
   logowaniu → token dostępu 1 h + token odświeżający 60 dni (przesuwany), jednorazowy,
   rotowany w rodzinie; ponowne użycie zużytego → unieważnia całą rodzinę (sesję).
   W bazie wyłącznie skróty.
4. **Dziennik logowań** `login_events` (180 dni, ustawialne) + trwały licznik prób w bazie
   z blokadą czasową i rosnącym opóźnieniem.
5. **Kod urządzenia** (RFC 8628): `start` → kod `ABCD-EFGH` + QR do `/link`; zatwierdzenie
   w przeglądarce/telefonie; `poll` z `interval` i `slow_down`.
6. **Tokeny mediów**: krótkie (15 min) podpisane HMAC bilety tylko do obrazów i plików
   mediów, zamiast tokenu sesji w adresie (opcjonalne; panel web przechodzi stopniowo).
7. **Powitanie** `GET /api/client/hello` (publiczne): nazwa, `server_id`, wersje, funkcje,
   minimalne/zalecane wersje klientów, ocena wersji pytającego klienta. Nagłówek
   `X-Lisek-Api-Version` w każdej odpowiedzi API, puste błędy uzupełniane JSON-em.
8. **mDNS** `_lisek._tcp` (crate `mdns-sd`, wyłączalne).
9. **Statystyki**: wymiar `app` w sesjach i agregatach Fazy 35 + filtr „Aplikacja”.
