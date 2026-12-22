# Wdrożenie za reverse proxy (HTTP/2, kompresja, strumienie)

Dotyczy serwera wystawionego do internetu albo w sieci domowej pod nazwą z
certyfikatem. Zasady:

- przeglądarka i aplikacje łączą się z proxy (HTTPS, HTTP/2);
- proxy przekazuje ruch do aplikacji webowej (`lisek-web`, port 3000), a ta
  przekazuje `/api` do serwera (`lisek-server`, port 8080);
- strony IPTV (`/iptv/...`) też idą przez aplikację webową (od Fazy 49).
  Proxy może wysyłać je prosto do serwera, ale nie musi.

## Dlaczego HTTP/2

Przeglądarka otwiera do jednego adresu najwyżej 6 połączeń HTTP/1.1. Faza 31
pokazała, że odtwarzacz, segmenty HLS i obrazy siatki potrafią je wszystkie
zająć. Listy i przyciski czekają wtedy w kolejce.

HTTP/2 przesyła wszystko jednym połączeniem, wieloma strumieniami naraz, więc
ten limit znika. Serwer Liska mówi HTTP/1.1. HTTP/2 zapewnia proxy od strony
klienta, a do serwera wystarcza HTTP/1.1 z keep-alive.

## Kompresja: kto ją robi

Od Fazy 41 serwer sam kompresuje JSON, XMLTV, M3U i CSV gzipem albo brotli,
gdy klient o to prosi (`Accept-Encoding`). Obrazów, wideo, audio, HLS ani
odpowiedzi `206` nie kompresuje. Do wyboru są dwie konfiguracje:

1. **Kompresuje serwer** (zalecane, prostsze). W proxy wyłącz kompresję dla
   `/api` i `/iptv`, żeby nie kompresować drugi raz. Proxy przepuszcza
   `Content-Encoding` bez zmian.
2. **Kompresuje proxy.** W `.env` serwera ustaw `LISEK_HTTP_COMPRESSION=0`.
   Proxy musi wtedy pominąć `video/*`, `audio/*`,
   `application/vnd.apple.mpegurl`, `image/*` oraz odpowiedzi z `Range`.

## Nagłówki

Proxy musi przekazać:

- `X-Forwarded-For`: adres klienta. Dzięki niemu działają limity zdalnych
  widzów i dziennik logowań.
- `X-Forwarded-Proto`: `https`. Dzięki niemu `/api/client/hello` pokazuje
  `https: true`.
- `Host` bez zmian. nginx domyślnie wstawia tu własny adres, dlatego przykład
  niżej ma `proxy_set_header Host $host`. Zły `Host` psuje gniazda i logowanie
  („Serwer widzi tę stronę pod innym adresem”).

Do tego:

- W `lisek-web` ustaw `TRUST_PROXY` (w `docker-compose.yml`:
  `LISEK_TRUST_PROXY`) na adres albo sieć proxy, np. `172.18.0.0/16` lub
  `127.0.0.1`. Wtedy aplikacja webowa przekazuje dalej adres klienta z proxy.
  Wartość `1` oznacza „każde połączenie pochodzi od proxy”. Używaj jej tylko
  wtedy, gdy nikt inny nie dosięga portu aplikacji webowej. Inaczej
  przeglądarka może podać dowolny adres.
- Dodatkowe proxy przed tym proxy (np. Cloudflare) dopisz w panelu:
  Odtwarzanie → zaufane proxy.

### Skąd serwer zna adres klienta (od Fazy 49)

Limity logowania, limity zdalnych widzów i dziennik logowań używają
prawdziwego adresu klienta. Serwer wierzy nagłówkowi `X-Forwarded-For` tylko:

1. od aplikacji webowej: z tej samej maszyny (loopback) albo z sieci compose
   (`LISEK_SUBNET`), bez żadnej konfiguracji;
2. gdy ustawisz `LISEK_PROXY_SECRET` (ta sama wartość w `.env` serwera i w
   ustawieniach aplikacji webowej), tylko od tego, kto zna sekret. Instalator
   dla Linuksa ustawia go sam przy nowej instalacji;
3. od proxy wpisanych w panelu (Odtwarzanie → zaufane proxy).

Reverse proxy, które wysyła `/iptv` prosto do serwera, dopisz w punkcie 3.
Jeśli wcześniej wszyscy widzowie mieli w dzienniku adres kontenera albo
`127.0.0.1`, po aktualizacji zobaczysz ich własne adresy. Limit przepływności
dla zdalnych widzów (Odtwarzanie) zacznie wtedy naprawdę ich dotyczyć.

### Limity logowania

| Limit | Próg | Skutek |
|---|---|---|
| konto z jednego adresu | 10 błędnych haseł | 1 min przerwy, potem 2, 4, 8… do 60 min |
| wszystkie konta z jednego adresu | 50 błędów w 15 min | 5 min przerwy, potem dłużej, do 60 min |
| jedno konto ze wszystkich adresów | 300 błędów w godzinę | 15 min blokady konta i wpis w kanale błędów Panelu głównego |

Odpowiedź to `429` z `too_many_attempts` i `retry_after` (w sekundach).
Poprawne hasło z innego adresu działa mimo ataku. Sprawdzanie haseł idzie
najwyżej po kilka naraz (`LISEK_PASSWORD_WORKERS`), bo każde zajmuje 19 MB
pamięci.

## Pierwsze uruchomienie: kod konfiguracji

Dopóki nie ma żadnego konta, kreator pyta o jednorazowy kod. Serwer wypisuje go
przy starcie, więc zna go tylko osoba z dostępem do serwera:

- Docker: `docker logs lisekmovie-server`;
- usługa systemd: `journalctl -u lisekmovie-server`;
- `install-linux.sh`: na końcu instalacji.

Nowy start daje nowy kod. `LISEK_SETUP_CODE` ustala własny (co najmniej 8 liter
lub cyfr). Wartość `off` wyłącza pytanie. Używaj jej tylko w zamkniętej sieci:
bez kodu administratorem zostaje ten, kto pierwszy otworzy adres.

## Nagłówki bezpieczeństwa i CSP

Aplikacja webowa sama wysyła `Content-Security-Policy`, `X-Content-Type-Options`,
`X-Frame-Options`, `Referrer-Policy` i `Permissions-Policy`. Nie powtarzaj ich w
proxy: dwie polityki CSP działają naraz i strona może przestać działać.

- `LISEK_CSP=report-only` tylko zgłasza naruszenia (Logi, źródło „frontend”),
  a `off` wyłącza politykę. Użyj, gdy po własnej zmianie coś się nie wczytuje.
- **HSTS ustawia proxy**, bo tylko ono wie, że HTTPS jest na stałe. Dodaj:
  - Caddy: `header Strict-Transport-Security "max-age=31536000"`;
  - nginx: `add_header Strict-Transport-Security "max-age=31536000" always;`;
  - Traefik: middleware `headers.stsSeconds=31536000`.

  Zacznij od `max-age=300` i zwiększ, gdy wszystko działa. Przeglądarka pamięta
  tę regułę i przez podany czas nie otworzy strony po HTTP.

## Sesja w przeglądarce

Token panelu web leży w ciasteczku `HttpOnly`, którego skrypty nie widzą.
Atrybut `Secure` pojawia się, gdy strona jest po HTTPS (mówi o tym `Origin` albo
`X-Forwarded-Proto`). Po aktualizacji z wcześniejszej wersji nikt nie musi się
logować ponownie: stare ciasteczko zmienia się przy pierwszym otwarciu strony.
Karty otwarte przed aktualizacją trzeba odświeżyć.

## Strumienie, WebSocket i rozmiary

- **Buforowanie:** wyłącz buforowanie odpowiedzi dla `/api`. Segmenty HLS,
  transkodowanie i pobieranie muszą płynąć na bieżąco.
- **WebSocket:** gniazdo powiadomień (`/api/notifications/socket`) i
  „Oglądaj razem” wymagają przepuszczenia `Upgrade` i `Connection`.
- **Czas:** limit odczytu co najmniej 1 godzina, bo strumień trwa tyle co film.
- **Wysyłanie plików:** pozwól na treść żądania do ok. 50 MB (avatary,
  okładki, logo kanałów).

## Caddy

```caddy
filmy.example.pl {
	encode {
		# Serwer kompresuje sam (konfiguracja 1); tu tylko strona aplikacji.
		match {
			not path /api/* /iptv/*
		}
		zstd gzip
	}
	@iptv path /iptv/*
	reverse_proxy @iptv lisek-server:8080 {
		flush_interval -1
	}
	reverse_proxy lisek-web:3000 {
		flush_interval -1
		transport http {
			read_timeout 1h
		}
	}
}
```

Caddy domyślnie włącza HTTP/2 (i HTTP/3) oraz ustawia `X-Forwarded-*`.

## nginx

```nginx
server {
    listen 443 ssl;
    http2 on;
    server_name filmy.example.pl;
    ssl_certificate     /etc/letsencrypt/live/filmy.example.pl/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/filmy.example.pl/privkey.pem;
    client_max_body_size 50m;

    # Serwer kompresuje sam: nginx nie rusza /api ani /iptv.
    gzip off;

    location /iptv/ {
        proxy_pass http://lisek-server:8080;
        proxy_buffering off;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
    }

    location / {
        proxy_pass http://lisek-web:3000;
        proxy_http_version 1.1;
        proxy_buffering off;
        proxy_request_buffering off;
        proxy_read_timeout 1h;
        proxy_set_header Host $host;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_set_header X-Forwarded-Host $host;
    }
}

map $http_upgrade $connection_upgrade {
    default upgrade;
    ''      close;
}
```

## Traefik (etykiety w docker-compose)

```yaml
  lisek-web:
    labels:
      - traefik.enable=true
      - traefik.http.routers.lisek.rule=Host(`filmy.example.pl`)
      - traefik.http.routers.lisek.entrypoints=websecure
      - traefik.http.routers.lisek.tls.certresolver=le
      - traefik.http.services.lisek.loadbalancer.server.port=3000
      - traefik.http.routers.lisek.middlewares=lisek-hsts
      - traefik.http.middlewares.lisek-hsts.headers.stsSeconds=31536000
      # Bez middleware "compress": serwer kompresuje JSON sam.
      # /iptv nie potrzebuje osobnej reguły: obsługuje je aplikacja webowa.
```

Traefik daje HTTP/2 na `websecure` bez dodatkowej konfiguracji, a WebSocket
przepuszcza sam. Długie strumienie wymagają podniesienia
`respondingTimeouts.readTimeout` w statycznej konfiguracji (np. `1h`).

## Pula połączeń z bazą

Domyślnie serwer używa 4 połączeń na rdzeń, od 10 do 32. Na wolne połączenie
czeka najwyżej 10 s. Potem zgłasza błąd z jasnym komunikatem w logu
(„database pool exhausted”). Zmienne:

- `LISEK_DB_MAX_CONNECTIONS` (2–200);
- `LISEK_DB_ACQUIRE_TIMEOUT_SECS` (1–120).

Suma `max_connections` wszystkich usług nie może przekroczyć `max_connections`
PostgreSQL (domyślnie 100). Bieżące użycie pokazuje
`GET /api/admin/metrics`.

## Hasło PostgreSQL

`docker-compose.yml` ma hasło domyślne `lisekmovie`. Baza jest dostępna tylko z
tej maszyny i z sieci compose, ale własne hasło jest lepsze.
`install-linux.sh` losuje je przy nowej instalacji. W istniejącej, w tej
kolejności:

1. Zmień hasło w bazie:
   `docker exec -it lisekmovie-postgres psql -U lisekmovie -c "ALTER ROLE lisekmovie PASSWORD 'NOWE'"`.
   Użyj liter i cyfr, bo hasło trafia do adresu URL.
2. Wpisz to samo w `.env`: `POSTGRES_PASSWORD=NOWE`.
3. `docker compose up -d`.

Sama zmiana w `.env` nie wystarczy: obraz używa tej zmiennej tylko przy
tworzeniu nowej bazy.

## Zmienne Fazy 49

| Zmienna | Domyślnie | Znaczenie |
|---|---|---|
| `LISEK_SETUP_CODE` | losowy | kod pierwszej konfiguracji (wyżej) |
| `LISEK_PROXY_SECRET` | brak | wspólny sekret serwera i aplikacji webowej |
| `LISEK_PASSWORD_WORKERS`, `LISEK_PASSWORD_QUEUE` | 2–4, 32 | ile haseł sprawdzać naraz i ile może czekać |
| `LISEK_CSP` | `enforce` | polityka CSP aplikacji webowej |
| `LISEK_LIVETV_DIRS` | brak | foldery, z których wolno czytać listy kanałów podane jako plik (poza folderem konfiguracji) |
| `LISEK_ALLOW_LOCAL_DOWNLOADS` | 0 | `1`: obrazy z linku mogą pochodzić z sieci lokalnej. Dla IPTV jest przełącznik w panelu |
| `LISEK_FFMPEG_LOCKED` | 0 | `1`: ścieżki FFmpeg nie da się zmienić w panelu |
| `LISEK_PUBLIC_OPENAPI` | 0 | `1`: `/api/openapi.json` bez logowania |
| `LISEK_SERVER_MEMORY`, `LISEK_SERVER_CPUS` (także `WEB`, `DB`) | 0 | limity kontenerów, np. `4g` i `2`; `0` to brak limitu |

Kontenery działają bez uprawnień administratora (`cap_drop: ALL`,
`no-new-privileges`), a aplikacja webowa na systemie plików tylko do odczytu.

## Inne zmienne Fazy 41

| Zmienna | Domyślnie | Znaczenie |
|---|---|---|
| `LISEK_IMAGE_CACHE_MB` | 2048 | Limit katalogu kopii obrazów (`<config>/cache/images`) |
| `LISEK_IMAGE_QUALITY` | 82 | Jakość kopii JPEG/WebP (30–100) |
| `LISEK_IMAGE_WEBP` | 1 | `0` wyłącza kopie WebP |
| `LISEK_HTTP_COMPRESSION` | 1 | `0` wyłącza kompresję JSON w serwerze |
| `LISEK_ENRICH_PARALLELISM` | 4 | Ile pozycji skan wzbogaca naraz (1–8) |
| `LISEK_HW_AUTODETECT` | 1 | `0` wyłącza wykrywanie akceleracji przy pierwszym starcie |
