# Wdrożenie za reverse proxy (HTTP/2, kompresja, strumienie)

Dotyczy serwera wystawionego do internetu albo w sieci domowej pod nazwą z
certyfikatem. Zasady:

- przeglądarka i aplikacje łączą się z proxy (HTTPS, HTTP/2);
- proxy przekazuje ruch do aplikacji webowej (`lisek-web`, port 3000), a ta
  przekazuje `/api` do serwera (`lisek-server`, port 8080);
- strony IPTV (`/iptv/...`) idą prosto do serwera.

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
- `Host` albo `X-Forwarded-Host`.

Do tego:

- W `lisek-web` ustaw `TRUST_PROXY=1` (w `docker-compose.yml`:
  `LISEK_TRUST_PROXY=1`). Wtedy przekazuje dalej adres z proxy, a nie swój.
- W panelu: Odtwarzanie → zaufane proxy dodaj adres proxy albo podsieć
  `LISEK_SUBNET`.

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
      # Bez middleware "compress": serwer kompresuje JSON sam.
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

## Inne zmienne Fazy 41

| Zmienna | Domyślnie | Znaczenie |
|---|---|---|
| `LISEK_IMAGE_CACHE_MB` | 2048 | Limit katalogu kopii obrazów (`<config>/cache/images`) |
| `LISEK_IMAGE_QUALITY` | 82 | Jakość kopii JPEG/WebP (30–100) |
| `LISEK_IMAGE_WEBP` | 1 | `0` wyłącza kopie WebP |
| `LISEK_HTTP_COMPRESSION` | 1 | `0` wyłącza kompresję JSON w serwerze |
| `LISEK_ENRICH_PARALLELISM` | 4 | Ile pozycji skan wzbogaca naraz (1–8) |
| `LISEK_HW_AUTODETECT` | 1 | `0` wyłącza wykrywanie akceleracji przy pierwszym starcie |
