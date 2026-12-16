# Faza 41: wyniki pomiarów (przed i po)

Środowisko i metoda: `BASELINE.md`.

- **Przed:** kod `main` 808c2ff, binarka release w profilu domyślnym.
- **Po:** kod Fazy 41, binarka release w nowym profilu (thin LTO, jedna
  jednostka kodu, strip).

Ta sama maszyna (2 rdzenie), ta sama wygenerowana biblioteka 120 filmów,
Chromium 1600×900. Surowe dane leżą obok: `baseline.json` / `after.json`,
`scan-*.json`, `sockets-*.json`. Porównanie dwóch plików robi
`python tools/perf_server.py --compare baseline.json after.json`.

## Transfer stron w przeglądarce

| Strona | Przed | Po | Zmiana |
|---|---|---|---|
| Strona główna: razem | 34 079 KB | **5 580 KB** | **−84%** |
| Strona główna: obrazy | 33 836 KB | 5 351 KB | −84% |
| Biblioteka z przewinięciem: razem | 54 535 KB | **1 224 KB** | **−97,8%** |
| Biblioteka: obrazy | 54 260 KB | 991 KB | −98,2% |
| Liczba żądań: strona główna / biblioteka | 102 / 198 | 104 / 197 | bez zmian |

Na stronie głównej zostaje głównie tło hero w oryginale (pełny ekran;
celowo bez `?w=`). Siatki, karuzele, miniatury i loga pobierają kopie.

## Obrazy (pojedynczo, 20 pozycji, mediana)

| Obraz | Przed | Po | Zmiana |
|---|---|---|---|
| Plakat 1000×1500: oryginał | 214,5 KB | 214,5 KB (bez `w`) | bez zmian |
| Plakat `?w=342` JPEG | – | 28,3 KB | −87% wobec oryginału |
| Plakat `?w=342` WebP | – | **8,2 KB** | **−96%** |
| Tło 3840×2160: oryginał | 1 021,9 KB | 1 021,9 KB (bez `w`) | bez zmian |
| Tło `?w=1280` JPEG | – | 83,2 KB | −92% |
| Tło `?w=1280` WebP | – | **14,5 KB** | **−99%** |
| Pierwsze żądanie kopii (zrobienie) | – | plakat 40 ms, tło 185 ms | jednorazowo |
| Kolejne żądanie kopii (z dysku) | – | 1,5–1,6 ms | |
| Rewalidacja 304 | 0,9 ms, **czyta i hashuje cały plik** | 1,0 ms, **nie otwiera pliku** | test `copies_are_made_once…` |

Wygenerowane obrazy testowe kompresują się lepiej niż prawdziwe zdjęcia,
więc na prawdziwych plakatach kopie będą większe niż tutaj (oryginały też).
Liczby z własnej biblioteki da `tools/perf_server.py --base …`.

## 50 równoległych żądań plakatów (CPU i RAM serwera)

| Wariant | Przed | Po |
|---|---|---|
| Oryginały (bez `w`) | 68 ms, 10 814 KB; RSS 62,7 → 63,1 MB; CPU 0,03 s | 58 ms, 10 814 KB; RSS bez zmian w trakcie; CPU 0,02 s |
| `?w=342`, kopie jeszcze niezrobione | – | 689 ms, **426 KB**; RSS 115,9 → 201,4 MB; CPU 1,24 s |
| `?w=342`, kopie już w cache | – | jak oryginały, przy 1/25 bajtów |

- **RSS.** Przy pierwszym zrobieniu wielu kopii naraz RSS rośnie: dekodowanie
  idzie najwyżej równolegle do liczby rdzeni (semafor). Po zmianie skalowania
  na uśrednianie (`thumbnail()` przy co najmniej dwukrotnym pomniejszeniu)
  szczyt spadł z 370 do 201 MB. Między falami RSS zostaje wyższy, bo glibc
  trzyma zwolnioną pamięć (115 MB zamiast 63 MB przed).
- **Kopie są robione raz.** Potem serwer tylko podaje plik z dysku,
  strumieniowo, bez wczytywania do RAM.

## JSON (kompresja)

| Odpowiedź | Bez kompresji | gzip | brotli |
|---|---|---|---|
| Lista biblioteki, 120 pozycji | 45 423 B | **5 760 B (−87%)** | **5 113 B (−89%)** |
| `/api/home` | 20 062 B | 2 552 B (−87%) | 2 081 B (−90%) |
| Czas listy (mediana, lokalnie) | 3,0 ms | 3,6 ms | – |

Bez `Accept-Encoding` odpowiedź jest identyczna jak przed (test). Przed
Fazą 41 serwer ignorował `Accept-Encoding: gzip` (45 423 B).

## Skan biblioteki (wzbogacanie metadanych)

Atrapa TMDB odpowiada po 200 ms, czyli mniej więcej jak internet. 120 filmów,
pierwszy skan.

| | Przed | Po | Zmiana |
|---|---|---|---|
| Czas skanu | 127,1 s | **34,9 s** | **−73%** |
| Zapytania do dostawcy | 612 | 612 | bez zdublowanych |

Wzbogacanie idzie po 4 pozycje naraz (`LISEK_ENRICH_PARALLELISM`), w budżecie
dostawcy (TMDB: 8 naraz, 25 ms odstępu). Skan bez dostawcy (sam ffprobe):
3,07 s przed i 3,14 s po.

## Bezczynny klient

| | Przed | Po |
|---|---|---|
| Żądania HTTP bezczynnej karty | 5 / min | 5 / min (bez zmian: rotacja teł hero i heartbeat) |
| Zapytania gniazda powiadomień do bazy (na gniazdo) | **20 / min** `browser_events` + 20 / min `find_session` | **1 / min** + 1 / min (**−95%**) |

Pomiar: 10 gniazd przez 60 s, zapytania policzone w logu PostgreSQL.

- Nowe pozycje i usunięte sesje (wylogowanie, blokada, zmiana hasła,
  odwołanie urządzenia) przychodzą zdarzeniem z bazy (`pg_notify`, migracja
  0045), a nie z odpytywania co 3 s.
- Rezerwowe sprawdzenie co 60 s zostaje.
- Pomiar był na buildzie przed dodaniem `pg_notify`. Zdarzenia nie dodają
  zapytań na bezczynnym gnieździe, więc liczby się nie zmieniają.

## Build release

| Profil | Czas od zera (2 rdzenie) | Binarka |
|---|---|---|
| Przed: domyślny (bez LTO, bez strip) | 636 s | 52,4 MB |
| thin LTO, 16 jednostek, strip | 633 s | 44,3 MB |
| **thin LTO, 1 jednostka, strip (wybrany)** | **705 s (+11%)** | **36,2 MB (−31%)** |

Wcześniej Dockerfile i skrypty instalacyjne nadpisywały profil zmiennymi
środowiskowymi (thin, 4 jednostki). Teraz jedynym źródłem jest
`[profile.release]` w `Cargo.toml`.

## Start serwera

Do pierwszej odpowiedzi `/api/health`: 0,04 s przed i 0,06 s po. Na nowej
instalacji próba akceleracji sprzętowej rusza 20 s po starcie w tle i nie
opóźnia startu. Pomiary robione są z nią wyłączoną (`LISEK_HW_AUTODETECT=0`).

## Uruchomienie u siebie

```sh
# Na własnym serwerze i bibliotece (tylko odczyt):
python tools/perf_server.py --base http://SERWER:8096 --username ADMIN --password '…' \
    --pid <PID lisek-server, jeśli na tej samej maszynie> --web-url http://SERWER:8096 \
    --out moje.json

# Samodzielnie (jednorazowa baza i wygenerowana biblioteka):
python tools/perf_server.py --server target/release/lisek-server \
    --database-url postgres://user:pass@localhost/postgres --web LisekMovie-Frontend \
    --ffmpeg "$(which ffmpeg)" --movies 120 --idle 60 --out po.json
python tools/perf_server.py ... --provider-delay-ms 200 --idle 0   # skan z atrapą TMDB
python tools/perf_server.py ... --movies 1 --pg-log /ścieżka/do/postgresql.log   # gniazda

python tools/perf_server.py --compare przed.json po.json
```
