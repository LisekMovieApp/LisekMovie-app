# Kopia zapasowa i odtwarzanie

## Co kopiować

| Co | Gdzie | Dlaczego |
|---|---|---|
| Baza PostgreSQL | `pg_dump` | konta, historia, listy, metadane, ustawienia |
| Plik `.env` serwera | folder danych serwera (Docker: wolumin `lisekmovie-data`) i `.env` obok `docker-compose.yml` | `LISEK_SECRET_KEY`: bez niego klucze API dostawców trzeba wpisać od nowa |
| `config` bez `cache`, `transcodes`, `trickplay` i `logs` | folder danych | plakaty, avatary i logo kanałów (także wgrane ręcznie), zgłoszenia |

Nie trzeba kopiować: `config/cache`, `config/transcodes`, `config/trickplay`
(serwer zrobi je ponownie) ani `config/logs`. Filmy i muzyka to osobna sprawa:
LisekMovie ich nie kopiuje.

Przed „Scal wszystkie pewne duplikaty” (Panel administratora → Ostrzeżenia)
serwer z `pg_dump` sam zapisuje kopię bazy w `config/backups`, plik
`lisekmovie-db-DATA-before-merge.sql.gz`, i trzyma pięć ostatnich. Odtwarza się
ją tak samo jak kopię opisaną niżej. W Dockerze tej kopii nie ma: panel prosi
wtedy o zrobienie jej poleceniem `docker compose exec`.

Kopia zawiera skróty haseł, historię oglądania i klucz szyfrujący. Trzymaj ją
tak samo ostrożnie jak serwer.

## Docker

Kopia:

```bash
docker compose exec -T postgres pg_dump --no-owner --no-privileges -U lisekmovie lisekmovie | gzip > lisek-baza.sql.gz
docker run --rm -v lisekmovie-data:/d:ro -v "$PWD":/kopia alpine tar -czf /kopia/lisek-dane.tar.gz -C /d --exclude=config/cache --exclude=config/transcodes --exclude=config/trickplay .
cp .env lisek-env.txt
```

Nazwę woluminu sprawdź przez `docker volume ls`: Compose dodaje przed nią nazwę
folderu projektu.

Odtworzenie na nowej maszynie. **Krok 3 usuwa zawartość istniejącej bazy.**

1. Pobierz tę samą wersję LisekMovie albo nowszą. Starsza nie przyjmie nowszej
   bazy.
2. Przywróć `.env` i dane:
   `docker run --rm -v lisekmovie-data:/d -v "$PWD":/kopia alpine tar -xzf /kopia/lisek-dane.tar.gz -C /d`.
3. Uruchom samą bazę i wczytaj kopię do pustej bazy:

   ```bash
   docker compose up -d postgres
   docker compose exec -T postgres psql -U lisekmovie -d postgres -c 'DROP DATABASE IF EXISTS lisekmovie WITH (FORCE)' -c 'CREATE DATABASE lisekmovie'
   gunzip -c lisek-baza.sql.gz | docker compose exec -T postgres psql -v ON_ERROR_STOP=1 -q -U lisekmovie -d lisekmovie
   ```

4. `docker compose up -d`. Serwer sam zastosuje brakujące migracje.

## Bez Dockera (install-linux.sh)

`update-linux.sh` robi kopię bazy przed każdą aktualizacją do
`/var/backups/lisekmovie` i trzyma pięć ostatnich. Własna kopia:

```bash
sudo -u postgres pg_dump --no-owner --no-privileges lisekmovie | gzip > lisek-baza.sql.gz
sudo tar -czf lisek-dane.tar.gz -C /var/lib/lisekmovie --exclude=config/cache --exclude=config/transcodes --exclude=config/trickplay .
```

Odtworzenie: zatrzymaj usługi (`systemctl stop lisekmovie-web lisekmovie-server`),
rozpakuj dane, utwórz pustą bazę należącą do roli `lisekmovie`, wczytaj do niej
kopię przez `psql -v ON_ERROR_STOP=1` jako ta rola i uruchom usługi.

## Sprawdzenie kopii

Kopia, której nikt nie odtworzył, nie jest pewna. Raz na jakiś czas:

1. `gunzip -t lisek-baza.sql.gz`: plik jest cały.
2. Wczytaj ją do bazy o innej nazwie i porównaj liczby:
   `SELECT count(*) FROM users`, `SELECT count(*) FROM media_items`.
3. Usuń bazę próbną.

## Przenoszenie plików na inną ścieżkę

Pozycje pamiętają ścieżkę pliku. Gdy filmy zmieniają miejsce, zmień folder
biblioteki w panelu i uruchom skan. Panel „Brakujące pliki” pokaże, czego nie
znalazł, i pozwoli podpiąć pliki ponownie.
