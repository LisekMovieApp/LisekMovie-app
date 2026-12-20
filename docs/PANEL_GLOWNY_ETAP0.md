# Faza 43, Etap 0: panel główny administratora (stan i architektura)

Krótki przegląd kodu przed pracą i plan. Stan na `main` 6e99a84.

## Co już jest

**Sesje oglądania i słuchania**

| Tabela / widok | Co trzyma |
|---|---|
| `playback_sessions` | Wideo: pozycja, `paused`, `play_method`, powody transkodowania, bitrate źródła, `last_heartbeat_at`, `auth_token_hash` (sesja logowania), `device_ref` |
| `activity_sessions` | Muzyka, audiobooki, e-booki, TV, IPTV: pozycja, `playing`, heartbeat, `device_ref` |
| `stat_sessions` | Widok łączący obie tabele (Faza 35); `live` = heartbeat < 2 min i nie pauza |
| `analytics::overview::live` | Lista „na żywo” w statystykach, z tytułem, podtytułem i obrazkiem (`title_sql`) |

**Sesje logowania** (`sessions`): `last_seen_at` aktualizowane najwyżej raz na minutę (`presence`), `client`, `device`, `app_version`, `device_ref` do `devices` (aplikacja, platforma, nazwa, IP, blokada; Faza 37).

**Gniazdo powiadomień** (`/api/notifications/socket`, `browser_notifications.rs`):
- Pierwsza ramka to `{token}`.
- Serwer wysyła `ready`, `library_changed`, `scan_progress` (admin), `new_device`, `signed_out`, `bug_report`.
- Od Fazy 41 zdarzenia przychodzą z bazy (`pg_notify`), z rezerwowym sprawdzeniem co 60 s.
- Ramki od klienta inne niż ping kończyły połączenie.
- Web otwiera gniazdo tylko wtedy, gdy użytkownik włączył powiadomienia przeglądarki.
- Desktop, Android i iOS nie używają gniazda (ani w kodzie, ani w API_KLIENTOW.md).

**Sposób instalacji** (`install-linux.sh`, `update-linux.sh`, `Dockerfile`, `release.yml`):

| Sposób | Skąd | Co to znaczy dla wykrywania |
|---|---|---|
| Docker Compose | Obraz budowany lokalnie z `Dockerfile` (`lisekmovie/server:local`), nie z rejestru | Brak tagu z rejestru, `restart: unless-stopped` |
| Release | Paczka z GitHub Releases, budowana przez CI | `/opt/lisekmovie/app`, usługa systemd |
| Ze źródeł | `install-linux.sh` metoda 1 | `/opt/lisekmovie/src`, systemd |
| Lokalny build | Nic | Brak znaczników |

- Instalator zapisuje `/opt/lisekmovie/install.conf` z `METHOD=source|docker|release` i wersją.
- **Pakietu DEB w projekcie nie ma.** Wykrywanie go obsłuży na przyszłość (`dpkg`).
- Wersja w kodzie to tylko `CARGO_PKG_VERSION`. Nie ma `build.rs`, commitu ani daty builda.

**Metryki** (Faza 41):
- `/api/admin/metrics`: żądania, cache obrazów, transkodowania sprzętowe i CPU, pula DB.
- Brak metryk systemowych (CPU, RAM, sieć, GPU, dyski).
- Crate `sysinfo` nie był w projekcie.

**Logi:**
- Plik JSON dzienny (`logging.rs`), czytany przez `/api/admin/logs` przy każdym żądaniu.
- Błędy przeglądarki przez `/api/logs/client` (cel `frontend`).
- Id żądania z Fazy 42 w spanie.

**Ustawienia:** `server_settings` (jeden wiersz), `playback_settings`.

## Architektura

**1. Kanał poleceń zdalnych: istniejące gniazdo powiadomień.**
- Pierwsza ramka może nieść `remote: ["pause", ...]` (co klient umie) oraz `app`. Stare klienty jej nie wysyłają, więc mają zero poleceń.
- Serwer trzyma w pamięci rejestr otwartych gniazd: sesja logowania, konto, polecenia klienta, kanał do gniazda.
- Polecenie: `{"type":"remote_command","v":1,"id":"<uuid>","command":"pause", ...}`.
- Potwierdzenie (nowa ramka od klienta): `{"type":"remote_ack","id":"<uuid>","ok":true,"state":"paused"}`.
- Serwer czeka na potwierdzenie do 5 s; panel pokazuje wynik z potwierdzenia albo „brak odpowiedzi”.
- „Wiadomość” do sesji bez gniazda czeka w pamięci do 10 min. Pauza i reszta poleceń działają tylko na żywo.
- **Web** otwiera osobne, zawsze aktywne gniazdo do sterowania (`RemoteControl.svelte`), niezależne od zgody na powiadomienia.

**2. Zasoby: jedna pętla próbkowania** (`sysmon.rs`, crate `sysinfo`).
- Co 2 s, gdy ktoś ogląda panel (ostatnie żądanie < 30 s); inaczej co 60 s.
- Bufor kołowy 15 min.
- GPU:
  - NVIDIA przez `nvidia-smi` (csv, timeout 2 s, co 5 s);
  - AMD przez sysfs (`gpu_busy_percent`, VRAM);
  - Intel tylko nazwa (obciążenie wymaga roota).
- Kontener: limity cgroup v1 i v2.
- Bez bazy danych.

**3. Błędy: warstwa `tracing` zbierająca WARN i ERROR do pamięci.**
- Grupowanie po znormalizowanej treści.
- Maskowanie sekretów.
- Limit wpisów; pola spanu żądania (`request_id`, `path`).
- Uzupełnienia z bazy z cache: nieudane logowania i blokady (`login_events`), niedostępne foldery bibliotek, kanały TV bez programu.

**4. Wersja i instalacja:**
- `build.rs` zaszywa `LISEK_BUILD_COMMIT`, `LISEK_BUILD_DATE` i `LISEK_DISTRIBUTION`. Ustawiają je `Dockerfile` (docker), `release.yml` (release) i `install-linux.sh` (source).
- Wykrywanie wspierające: `/.dockerenv` i cgroup, `install.conf`, `dpkg`, ścieżka binarki, systemd. Wynik ma poziom pewności.
- Aktualizacje: GitHub Releases przez wspólnego klienta HTTP, cache, porównanie semver, kanał stabilny lub beta. Domyślnie sprawdzane raz na dobę, z możliwością wyłączenia.

**5. Odczyty dla panelu:**
- Pamięć: rejestr gniazd, zasoby, błędy.
- Pojedyncze zapytania z krótkim cache (3–60 s): sesje, aktywność, dyski, biblioteki.
- Każdy kafelek ma własny endpoint i własny stan błędu.

**6. Audyt:** tabela `admin_audit` (migracja 0048). Ustawienia panelu per admin w `admin_dashboard_settings`.
