# Co robić, gdy coś się dzieje

Skróty na sytuacje, w których liczy się czas. Szczegóły są w `WDROZENIE.md`,
`BACKUP_ODTWARZANIE.md` i `AKTUALIZACJE.md`.

## Gdzie patrzeć najpierw

1. Panel główny → Błędy. Są tam też alarmy bezpieczeństwa i awarie zadań w tle.
2. `docker compose logs --tail 200 lisek-server lisek-web` albo
   `journalctl -u lisekmovie-server -u lisekmovie-web -n 200`.
3. `GET /api/health` (serwer) i `/healthz` (aplikacja webowa).

Błąd pokazany użytkownikowi ma identyfikator żądania. Znajdź go w Logach.

## Strona nie działa

| Objaw | Przyczyna | Co zrobić |
|---|---|---|
| `backend_unavailable` | aplikacja webowa nie sięga serwera | sprawdź, czy serwer działa i `LISEK_API_URL` |
| `503 server_not_ready` | brak bazy | sprawdź PostgreSQL i `DATABASE_URL`, potem uruchom serwer ponownie |
| pusta strona po własnej zmianie | CSP | `LISEK_CSP=report-only`, przeczytaj naruszenia w Logach |
| „database pool exhausted” | za mało połączeń albo wolne zapytanie | `GET /api/admin/metrics`, potem `LISEK_DB_MAX_CONNECTIONS` |

## Ktoś zgaduje hasła

1. Panel główny → Błędy: „an account is locked”. Dziennik logowań pokazuje adresy
   i liczbę prób.
2. Domownicy mogą się dalej logować ze swoich adresów. Nic nie musisz robić od razu.
3. Zablokuj adres w proxy albo zaporze. Jeśli w dzienniku wszyscy mają ten sam
   adres, popraw `TRUST_PROXY` (`WDROZENIE.md`).

## Konto przejęte albo zgubione urządzenie

1. Panel → Użytkownicy → konto → urządzenia: wyloguj urządzenie albo zablokuj je.
2. Ustaw nowe hasło. Kończy to wszystkie sesje konta.
3. Klucze API i IPTV mogły wyciec razem z kontem administratora: Panel → API, usuń i
   utwórz nowe.

## Wyciekł `.env` albo kopia bazy

W tej kolejności:

1. Zmień hasło PostgreSQL (`WDROZENIE.md`, „Hasło PostgreSQL”).
2. Zmień klucze API u dostawców metadanych. Z bazą i `LISEK_SECRET_KEY` da się je
   odczytać.
3. Wyczyść `LISEK_SECRET_KEY` w `.env` i uruchom serwer ponownie. Utworzy nowy
   klucz. Wpisz klucze dostawców i token GitHub od nowa.
4. Zmień `LISEK_PROXY_SECRET` w obu miejscach (serwer i aplikacja webowa).
5. Zmień hasła kont. Skrótów Argon2id nie da się szybko odwrócić, ale słabe hasło
   można odgadnąć.
6. Usuń klucze API w panelu i utwórz nowe.

## Aktualizacja się nie udała

`update-linux.sh` sam wraca do poprzedniej wersji, gdy nowa nie wstanie. Baza po
migracji może nie pasować do starszej wersji. Wtedy odtwórz kopię sprzed
aktualizacji (`BACKUP_ODTWARZANIE.md`).

## Zadanie w tle nie działa

Serwer podnosi zadania po awarii sam, z rosnącą przerwą. Po trzech awariach pod
rząd wpis trafia do Błędów, a po dwudziestu zadanie zostaje zatrzymane do
następnego uruchomienia serwera. Uruchom serwer ponownie i zgłoś błąd z treścią
wpisu.
