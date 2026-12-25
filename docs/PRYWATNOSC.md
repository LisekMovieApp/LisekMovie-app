# Prywatność: jakie dane zapisuje serwer

Wszystko leży w Twojej bazie i na Twoim dysku. LisekMovie nie ma telemetrii i nie
wysyła niczego autorom.

## Co i jak długo

| Dane | Po co | Jak długo |
|---|---|---|
| Konto: nazwa, skrót hasła (Argon2id), język, avatar | logowanie | do usunięcia konta |
| Sesje i urządzenia: aplikacja, system, nazwa urządzenia, skrócony adres | lista „Moje urządzenia” | sesja do wygaśnięcia; urządzenie do usunięcia konta |
| Logowania, także nieudane: nazwa, skrócony adres, powód | wykrywanie ataków | 180 dni (Panel → Aplikacje), najwyżej 200 000 wierszy |
| Historia oglądania, słuchania i czytania, postęp | „Oglądaj dalej”, statystyki | bez limitu; statystyki mają ustawienie retencji |
| Oglądanie TV: kto, który kanał, która minuta | statystyki | jak statystyki |
| Gry: wyniki, osiągnięcia | rankingi | do usunięcia konta lub resetu |
| Zgłoszenia problemów: opis, dziennik aplikacji, zrzut ekranu | naprawianie błędów | 90 dni po rozwiązaniu, najwyżej rok |
| Działania administratorów w panelu | rozliczalność | bez limitu |
| Klucze API: skrót klucza, skrócony ostatni adres, liczba żądań na dzień | kontrola dostępu | klucz do unieważnienia, liczniki 90 dni |
| Zdarzenia dla botów i powiadomień: tytuły, rekordy gier | kanał zdarzeń | 30 dni (do zmiany w Powiadomieniach) |
| Dziennik powiadomień: co, dokąd, z jakim skutkiem | szukanie błędów | 14 dni (do zmiany) |
| Logi serwera | szukanie błędów | 30 dni |

Adres jest skracany do sieci (`/24` dla IPv4, `/48` dla IPv6), dopóki
administrator nie włączy pełnych adresów. Logi serwera mogą zawierać pełny adres
klienta przy błędach i nieudanych logowaniach.

## Kto co widzi

- Zwykłe konto widzi swoje dane, a w rankingach gier nazwy i wyniki innych.
- Administrator widzi historię, urządzenia i logowania wszystkich. Tryb
  anonimowy statystyk zastępuje nazwy pseudonimami na ekranie. Nie usuwa danych z
  bazy.

## Co wychodzi na zewnątrz

- Tytuły i identyfikatory do dostawców metadanych, których włączysz (TMDB, TVDB,
  OMDb i inne). Dostają adres serwera, nie domowników.
- Pytanie o nową wersję do GitHuba, gdy włączysz sprawdzanie aktualizacji.
- Powiadomienia do celów, które sam dodasz (Discord, Telegram, ntfy, webhook):
  tytuły, opisy i plakaty, w wybranych typach także rekordy gier z nazwą gracza,
  skróty zgłoszeń i stan serwera. Bez adresów IP i ścieżek plików. Gracz ukryty w
  tablicach nie jest wymieniany. Szczegóły: `POWIADOMIENIA_ZEWNETRZNE.md`.
- Boty z kluczem API czytają to, na co pozwala ich zakres (`API_BOTY.md`).
- Przeglądarka pobiera część obrazów (zdjęcia z wyszukiwarki dopasowań) prosto od
  dostawcy, więc zna on jej adres.
- W sieci lokalnej serwer ogłasza swoją nazwę i wersję (mDNS), gdy wykrywanie jest
  włączone.

## Usunięcie danych

Usunięcie konta kasuje jego sesje, urządzenia, postęp, listy, historię i wyniki.
W dziennikach logowań i działań zostaje nazwa, do końca ich retencji. Kopie
zapasowe trzeba wyczyścić osobno.
