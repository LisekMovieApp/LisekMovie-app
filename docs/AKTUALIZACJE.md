# Aktualizacje LisekMovie

„Panel główny” w panelu administratora (karta „Serwer”) pokazuje:
- wersję serwera, commit i datę builda;
- jak LisekMovie jest zainstalowany;
- czy jest nowsza wersja.

**Serwer nigdy nie aktualizuje się sam.** Panel pokazuje polecenia do
skopiowania, dopasowane do sposobu instalacji, a każde sprawdzenie trafia do
dziennika audytu.

## Sprawdzanie aktualizacji

- **Źródło:** GitHub Releases repozytorium `LisekMovieApp/LisekMovie-app`.
  Serwer pyta wspólnym klientem HTTP z timeoutem 15 s; wynik trzyma 10 minut.
- **Kiedy:**
  - przycisk „Sprawdź aktualizacje”;
  - raz na dobę, jeśli włączone „Sprawdzaj raz na dobę” (domyślnie tak).
  Po wyłączeniu serwer nie łączy się z GitHubem wcale.
- **Kanał:**
  - „Stabilne”: tylko wydania bez sufiksu;
  - „Beta”: także wydania wstępne, np. `v1.2.0-beta.1`.
  Wersje są porównywane semantycznie (semver).
- **Błędy:** brak sieci albo limit zapytań GitHuba panel pokazuje jako
  komunikat. Serwer nie ponawia ich w pętli.

## Jak serwer rozpoznaje sposób instalacji

| Kolejność | Źródło | Pewność |
|---|---|---|
| 1 | Znacznik w buildzie (`LISEK_DISTRIBUTION` w `build.rs`): `docker` z `Dockerfile`, `release` z workflow `release.yml`, `source` z `install-linux.sh` i `update-linux.sh`, `deb` z pakietu | wysoka |
| 2 | Pakiet Debiana (`/var/lib/dpkg/info/lisekmovie.list`) | wysoka |
| 3 | `install.conf` instalatora (`/opt/lisekmovie/install.conf`, `METHOD=`) | wysoka |
| 4 | Kontener (`/.dockerenv`, cgroup) | średnia |
| 5 | Binarka w `target/release` (cargo) albo w `/opt/lisekmovie/app` | średnia |
| 6 | Nic z powyższych: „nieznany” | niska |

Panel pokazuje też dowody, na których oparł wynik. W kontenerze sprawdza
jeszcze, czy widzi `/dev/dri` i urządzenia NVIDIA.

## Co zrobić przy każdym typie

Przed każdą aktualizacją zrób kopię bazy (`pg_dump`). Migracje działają tylko
w przód: po aktualizacji nie da się wrócić do starszej wersji na tej samej
bazie. Minimalne wersje aplikacji (Faza 37) ustawiasz w Admin → Klienci.

### Docker Compose (zalecane)

Obraz budowany jest lokalnie z `Dockerfile` (`lisekmovie/server:local`), nie
pobierany z rejestru. W folderze z `docker-compose.yml`:

```bash
git pull
docker compose up -d --build
```

Albo `sudo bash update-linux.sh`, który robi to samo i czeka na zdrowie
kontenerów.

Serwer w kontenerze nie dostaje gniazda Dockera i nie aktualizuje sam siebie.
Integracji z Watchtowerem nie ma, bo obraz nie pochodzi z rejestru.

### Binarka z GitHuba (install-linux.sh, metoda „Release”)

```bash
sudo bash /opt/lisekmovie/update-linux.sh
```

Skrypt:
- pobiera nowszą paczkę i sprawdza jej sumę SHA-256;
- podmienia program;
- uruchamia ponownie usługi systemd;
- czeka na `/api/health`.

### Kompilacja ze źródeł (install-linux.sh, metoda „Source”)

Ten sam `update-linux.sh`. Przy samodzielnej kompilacji:

```bash
git fetch --tags && git checkout vX.Y.Z
(cd LisekMovie-Backend && cargo build --release --locked -p lisek-server)
(cd LisekMovie-Frontend && npm ci && npm run build)
# i ponowne uruchomienie serwera
```

### Pakiet DEB

Projekt nie publikuje dziś pakietu. Gdyby powstał (z `LISEK_DISTRIBUTION=deb`):

```bash
sudo apt update && sudo apt install --only-upgrade lisekmovie
```

## Ponowne uruchomienie z panelu

„Restartuj serwer” (pasek szybkich akcji, z potwierdzeniem):
- działa tylko wtedy, gdy serwer ma opiekuna, który go podniesie: systemd
  (`Restart=on-failure`) albo Docker Compose (`restart: unless-stopped`);
- serwer kończy proces kodem 75, a opiekun uruchamia go ponownie;
- bez opiekuna przycisk jest wyłączony z objaśnieniem.

## Ręczna weryfikacja

- **Docker:**
  1. Karta „Serwer” powinna pokazać „Docker”, pewność „pewne”, dowód
     `build_mark`.
  2. Przy starszym tagu „Sprawdź aktualizacje” pokaże nowszą wersję i
     polecenia `docker compose`.
- **Release:**
  1. Ma być „Binarka z GitHuba” i dowód `build_mark`, albo `install_conf`
     dla starszych buildów.
  2. Polecenie to `update-linux.sh`.
  3. „Restartuj serwer” powinien wrócić w kilka sekund.
- **Źródła:**
  - `cargo run` daje „Kompilacja ze źródeł”, pewność „prawdopodobne”,
    dowód `cargo_target`;
  - „Restartuj serwer” jest wyłączony (brak opiekuna).
- **Bez sieci:** „Sprawdź aktualizacje” pokazuje „Brak połączenia z
  GitHubem” bez błędu 500.
