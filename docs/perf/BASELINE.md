# Faza 41: pomiary bazowe (przed zmianami)

Stan kodu: `main` 808c2ff (15.12.2026), bez zmian Fazy 41.

## Środowisko pomiaru

| | |
|---|---|
| Maszyna | VM w chmurze, 2 rdzenie (Intel Xeon 2,1 GHz), 7 GB RAM, Linux |
| Baza | PostgreSQL 16, lokalnie |
| Biblioteka testowa | 120 filmów z generatora w `tools/perf_server.py` |
| Obrazy w bibliotece | plakaty 1000×1500 (JPEG, ok. 215 KB), tła 3840×2160 (JPEG, ok. 1 MB) |
| Pliki wideo | klip 2 s (dowiązania twarde) |
| Klient | Chromium 1600×900, DPR 1, cache wyłączony |

Serwer i przeglądarka działają na tej samej maszynie. Czasy to więc czas
serwera, bez sieci. Rozmiary (bajty, KB) nie zależą od maszyny.

Uruchomienie (powtarzalne):

```sh
python tools/perf_server.py --server <lisek-server> \
  --database-url postgres://user:pass@localhost/postgres \
  --web LisekMovie-Frontend --ffmpeg "$(which ffmpeg)" \
  --movies 120 --idle 60 --out docs/perf/baseline.json
```

Surowe liczby: `docs/perf/baseline.json`, `scan-baseline.json` (skan z atrapą dostawcy:
`--provider-delay-ms 200`), `sockets-baseline.json` (gniazda: `--movies 1 --pg-log <log PostgreSQL>`).

## Wyniki

| Pomiar | Wartość |
|---|---|
| `GET /api/libraries/{id}/items?page_size=200` (120 pozycji) | 45 423 B, mediana 3,4 ms; z `Accept-Encoding: gzip`/`br` bez zmian (brak kompresji) |
| `GET /api/home` | 20 048 B; bez kompresji |
| Plakat (oryginał) | średnio 214,5 KB, mediana 1,2 ms |
| Tło (oryginał) | średnio 1 021,9 KB, mediana 2,0 ms |
| Rewalidacja plakatu (`If-None-Match`) | 304, mediana 0,9 ms; serwer **czyta i hashuje cały plik** przy każdym żądaniu |
| 50 równoległych plakatów | 68 ms, 10 814 KB; RSS serwera 62,7 → 63,1 MB; CPU 0,03 s |
| Strona główna w przeglądarce | **34 079 KB**, 102 żądania (obrazy 33 836 KB) |
| Strona biblioteki (z przewinięciem) | **54 535 KB**, 198 żądań (obrazy 54 260 KB) |
| Bezczynna karta (60 s) | 5 żądań HTTP na minutę (rotacja teł na stronie głównej, heartbeat) |
| Gniazdo powiadomień, bezczynne | 20 zapytań `browser_events` + 20 `find_session` na minutę (co 3 s; 10 gniazd, log PostgreSQL) |
| Pierwszy skan 120 filmów z atrapą TMDB (200 ms na odpowiedź) | **127,1 s**, 612 zapytań do dostawcy |
| Start serwera (do `/api/health`) | 0,04 s |
| Pierwszy skan 120 filmów (bez dostawcy metadanych, ffprobe) | 3,07 s |
| `cargo build --release -p lisek-server` od zera | **636 s**; binarka **52,4 MB** (profil domyślny, bez LTO i strip) |

## Wnioski bazowe

- Prawie cały transfer stron to obrazy w pełnej rozdzielczości: ok. 99%
  strony głównej i biblioteki. Siatka plakatów 152 px pobiera plakaty
  1000×1500.
- JSON nie jest kompresowany, nawet gdy klient prosi o gzip/br.
- Każde żądanie obrazu (także 304) czyta cały plik z dysku i liczy SipHash
  całej treści.
- Na lokalnej maszynie RAM i CPU przy 50 równoległych plakatach są małe
  (pliki są w pamięci podręcznej systemu). Koszt widać na kliencie:
  dekodowanie i skalowanie 1000×1500 do 152 px, oraz w sieci (mobilnej, Wi-Fi
  TV).
