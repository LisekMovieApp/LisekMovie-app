# Faza 52: API dla botów, zdarzenia, powiadomienia na zewnątrz

Stan na 2026-12-25. Zmiany są w katalogu roboczym `LisekMovie-app`, bez commita i bez pushowania. Aplikacje klienckie i wtyczki nie były zmieniane.

## Co jest nowe

1. **Klucze API z zakresami i ograniczeniami.** Osiem zakresów, dziewięć adresów odczytu `/api/bot/*` i dwa adresy zdarzeń. Klucz można ograniczyć do bibliotek, wieku, adresów, daty i liczby żądań na minutę.
2. **Kanał zdarzeń.** Bot pyta „co nowego od miejsca, w którym skończyłem” albo trzyma otwarty strumień (SSE).
3. **Powiadomienia bez bota.** Discord, Telegram, ntfy, Gotify, Slack i dowolny webhook z podpisem. Grupowanie, ponowienia, dziennik, własna treść, podgląd.
4. **Rekordy gier** jako zdarzenia i wiadomości.
5. **Dokumentacja i przykłady:** `API_BOTY.md`, `POWIADOMIENIA_ZEWNETRZNE.md`, `examples/`.
6. **Panel główny:** kafelek „Integracje”, wstrzymane cele przy błędach, użycie kluczy dzień po dniu, podsumowanie tygodnia.

## Sprawdzenie na Twoim serwerze

1. **Zrób kopię bazy.** Migracje 0059, 0060 i 0061 niczego nie usuwają, ale stare webhooki zostaną przeniesione i powrót do starszej wersji bez kopii ich nie odtworzy.
2. Zaktualizuj serwer.
3. Na Discordzie: ustawienia kanału testowego → Integracje → Webhooki → Nowy webhook → Kopiuj adres.
4. Administracja → Powiadomienia → „Dodaj cel” → Discord → wklej adres → zostaw „Nowe tytuły i odcinki” i „Zreuploadowano” → Zapisz.
5. „Wyślij próbną wiadomość”. Na kanale pojawia się „Wiadomość próbna”, a w panelu „Wysłano”.
6. Dodaj nowy film do folderu biblioteki i uruchom skan. Wiadomość z plakatem przychodzi po około dwóch minutach: 90 sekund ciszy w bibliotece i czas na pobranie opisu, najwyżej 5 minut.
7. Dodaj kilka odcinków jednego serialu naraz. Przychodzi jedna wiadomość z zakresem odcinków, a nie kilka.
8. „Dziennik dostaw” pokazuje obie wiadomości ze stanem „Wysłano”.
9. Usuń webhook na Discordzie i dodaj kolejny film. Cel zostaje wstrzymany, a panel główny to pokazuje.
10. Administracja → API → „Nowy klucz” → „Bot Discord lub Telegram”. Skopiuj polecenie `curl` z okna z kluczem i uruchom je. Potem unieważnij klucz i sprawdź, że to samo polecenie daje `401`.

## Zakresy, adresy, dane

| Zakres | Adresy (wszystkie `GET`) | Dane | Celowo pominięte i dlaczego |
|---|---|---|---|
| `media:recent` | `/api/bot/media/recent`, `/api/bot/images/{kind}/{id}` | tytuł, rok, opis do 500 znaków, gatunki, ocena, wiek, odcinki, plakat, zmiana jakości po re-uploadzie | linki do odtwarzania i pobierania: bot nie ma rozdawać treści; ścieżki: tylko po włączeniu |
| `events:read` | `/api/bot/events`, `/api/bot/events/stream`, plakaty | zdarzenia po kolei | `game.*`, `report.created`, `warning.opened`, `server.*` bez drugiego zakresu: zdarzenia nie mogą obchodzić zakresów |
| `libraries:read` | `/api/bot/libraries` | nazwy, liczby, rozmiar, ostatni skan, dostępność | ścieżki folderów: tylko po włączeniu |
| `warnings:read` | `/api/bot/warnings` | siedem rodzajów ostrzeżeń z przykładami | treść logów: mogą zawierać dane domowników |
| `reports:read` | `/api/bot/reports` | kategoria, skrót 280 znaków, pozycja, stan, wersja aplikacji | zrzuty, logi, nazwa urządzenia, notatka administratora; autor tylko po włączeniu |
| `games:read` | `/api/bot/games/leaderboard`, `/records`, `/summary`, `/achievements` | wyniki, rekordy, liczby | gracze ukryci w tablicach; nazwy tajnych osiągnięć |
| `stats` | `/api/stats/summary` | bez zmian | jak wcześniej |
| `iptv` | `/iptv/*` | bez zmian | jak wcześniej |

Zakresu, który cokolwiek zmienia, nie ma. Klucz działa tylko w nagłówku `X-Lisek-Api-Key` (wyjątek: IPTV, jak dotąd). Stare klucze i nagłówek `X-Lisek-Stats-Key` działają bez zmian; pilnuje tego test aktualizacji na bazie ze starej wersji.

## Zdarzenia

Schemat: `{id, type, schema_version, at, library_id, item_id, payload}`. Pola `payload` każdego typu są w `API_BOTY.md`, przykład w OpenAPI.

`media.added`, `media.reuploaded`, `media.missing`, `media.restored`, `library.scan_completed`, `warning.opened`, `report.created`, `game.record_broken`, `game.achievement_rare`, `game.daily_leader`, `game.daily_perfect`, `server.update_available`, `server.health`, `digest.weekly`.

Działanie: wyzwalacze w bazie zapisują zmianę do kolejki w tej samej transakcji co zmianę. Jeden proces składa z nich zdarzenia i w tej samej transakcji dopisuje dostawy do celów. Przerwanie serwera w dowolnej chwili niczego nie gubi i nie dubluje (`a_restart_in_the_middle_of_a_window`, `a_restart_while_sending`).

### Grupowanie i progi

| Próg | Domyślnie | Zmiana w panelu |
|---|---|---|
| cisza przed zamknięciem grupy | 90 s, najdłużej 7,5 min | tak |
| czekanie na opis i plakat | 300 s | tak |
| jedno podsumowanie zamiast listy | powyżej 25 tytułów | tak |
| pierwszy skan biblioteki | bez zdarzeń | tak |
| przechowywanie zdarzeń | 30 dni | tak |
| łączenie rekordów jednego gracza | 300 s | tak |
| przerwa między rekordami poziomu | 600 s | tak |
| najmniejsza poprawa, najniższy wynik | 1, 0 | tak |
| rzadkie osiągnięcie | do 1% graczy, legendarne zawsze | tak |
| folder nie odpowiada | 150 s | nie |
| mało miejsca na dysku | poniżej 5% i 20 GiB | nie |
| seria błędów | 20 na godzinę | nie |

## Cele i ich limity

| Cel | Tajne (szyfrowane) | Odstęp | Uwagi |
|---|---|---|---|
| Discord | adres webhooka | 2,1 s | do 10 kart w wiadomości, 6000 znaków, plakat jako plik |
| Telegram | token bota | 3,1 s | temat grupy, własny serwer Bot API, podpis zdjęcia do 1024 znaków |
| Webhook | adres, klucz podpisu, nagłówki | 0,3 s | HMAC-SHA256, własna treść JSON |
| ntfy | adres, temat, token | 0,3 s | priorytet 1–5, sam tekst |
| Gotify | adres, token | 0,3 s | priorytet 0–10, sam tekst |
| Slack | adres webhooka | 1,1 s | sam tekst |

Wspólne: 8 prób w ciągu doby z rosnącą przerwą (30 s do godziny, z losowym odchyleniem), `Retry-After` respektowane, wstrzymanie po 10 błędach z rzędu lub od razu przy `401`, `403`, `404`, `410`, próba co godzinę, najwyżej 1000 czekających na cel, 50 celów, 10 wiadomości próbnych na minutę, dziennik 14 dni, limit czasu 20 s.

## Model zagrożeń tej funkcji

| Zagrożenie | Obrona | Dowód |
|---|---|---|
| SSRF | adres sprawdzony przed zapisem, przed wysłaniem i przy samym połączeniu (podmiana DNS), po każdym przekierowaniu; adresy lokalne tylko po włączeniu; `169.254.0.0/16` nigdy; bez proxy z otoczenia | trzy testy w `outbound.rs` |
| Odczyt sieci wewnętrznej przez komunikat błędu | dla webhooka tylko kod; dla innych usług krótki powód ze znanego pola JSON, nigdy treść strony | `the_reason_of_a_refusal` |
| Wzmianki i formatowanie w tytule | `allowed_mentions: {parse: []}` zawsze, escapowanie Markdown i HTML, limity długości, linki tylko z ustawionego adresu serwera | testy w `format.rs` z wrogim tytułem |
| Wyciek sekretów | szyfrowanie z kontekstem celu, maska w panelu, usuwanie z błędów, nic w logach | `targets_are_the_administrators_and_well_formed`, `phase52_ui_check.py` czyta log serwera |
| Wysłanie zapisanego tokenu na obcy serwer | zmiana adresu na inny serwer wymaga podania tokenu, tematu i nagłówków od nowa | ten sam test |
| Treść 18+ na złym kanale | biblioteki i wiek na klucz i na cel, liczone też w podsumowaniach i liczbach; nowy cel ukrywa tytuły bez kategorii, gdy ma limit | testy w `view.rs`, `a_limited_key_never_sees_past_its_limits` |
| Spam | grupowanie, podsumowania, odstępy, limit kolejki, wstrzymanie | `a_flood_and_a_first_scan_are_one_summary_or_nothing` |
| Klucz użyty szerzej | jeden strażnik na grupę tras, tylko `GET`, zakres w każdym adresie | `authz_matrix.py` |
| Klucz w stronie WWW | brak CORS na `/api/bot`, także przy `LISEK_CORS_ORIGINS` | `phase52_ui_check.py` |

## Wyniki testów

| Bramka | Wynik |
|---|---|
| `cargo test --workspace`, PostgreSQL 16 | kod 0, 904 testy |
| `cargo test --workspace`, PostgreSQL 18 | kod 0, 904 testy |
| w tym Faza 52 | 27 testów całego serwera, 36 w `lisek-notifications` |
| test „upgrade” (baza ze starej wersji) | przechodzi, w obu powyższych |
| clippy `-D warnings` (Rust 1.98.1) | kod 0 |
| vitest | kod 0, 623 testy |
| svelte-check, eslint, `npm run build` | kod 0, 0 błędów |
| `gates.sh audit` | kod 0 w pięciu skryptach |
| `gates.sh migration` (100 000 filmów) | kod 0 |
| `gates.sh smoke` | kod 0 (cały API i skan 5000 plików) |
| `gates.sh browser` | `phase50`, `phase51`, `phase52`, czytnik i nawigacja: kod 0. `phase49_ui`: 56 z 57, jak przed tą fazą: jedno sprawdzenie gniazda nie działa pod adresem sieci mojej piaskownicy, w CI przechodziło |
| `bot_example_check.py` | 22 z 22 |
| `phase52_ui_check.py` | 24 z 24 |

Wydajność wyzwalaczy: 20 000 dodanych filmów trwało 3,9 s zamiast 3,2 s, czyli 0,04 ms na film. Zmiana metadanych bez różnicy. Z 20 000 zmian powstało jedno podsumowanie w 5,5 s.

## Macierz autoryzacji

446 operacji, 8612 wywołań, 0 odstępstw. Nowe tożsamości: klucz na każdy zakres `/api/bot` i klucz ze wszystkimi zakresami ograniczony do biblioteki muzyki. Nowe reguły: klucz bota otwiera tylko adresy swojego zakresu i nic poza `/api/bot`, a odpowiedzi nie zawierają ścieżek, nazw kont ani (dla klucza ograniczonego) filmów. Adresy `/api/admin/notify/*` dostają `403` dla zwykłego konta i `401` dla każdego klucza.

## Decyzje podjęte samodzielnie

| Decyzja | Dlaczego | Alternatywa |
|---|---|---|
| Kolejka zmian z wyzwalaczy w bazie, a nie wywołania w kodzie | żadna ścieżka zapisu (skan, edycja, re-upload) nie może o niej zapomnieć | wywołania w kilkunastu miejscach |
| Stare adresy `/api/admin/webhooks*` usunięte, webhooki przeniesione na cele przy starcie | używał ich tylko panel; dwa systemy naraz wysyłałyby podwójnie | utrzymywanie obu przez wydanie |
| Ogólny webhook ma nowy kształt JSON | stary nie miał podpisu, identyfikatora ani wersji | przełącznik „stary format” |
| Plakaty zawsze jako pliki | działa bez wystawiania serwera do internetu i nie zdradza jego adresu | adres publiczny w wiadomości |
| ntfy, Gotify i Slack bez plakatów | wymagają publicznego adresu obrazka lub osobnego wysyłania | wysyłanie załącznika do ntfy |
| Zmiana nazwy lub pliku znanego tytułu nie jest nowością | inaczej porządki w folderach zalałyby kanał | osobny typ zdarzenia |
| Zdarzenia gier, zgłoszeń i ostrzeżeń wymagają drugiego zakresu | `events:read` nie może obchodzić innych zakresów | jeden zakres na wszystko |
| `iptv` bez ograniczeń bibliotek i wieku, `stats` bez wieku | te odpowiedzi nie potrafią tego dotrzymać; odmowa jest uczciwsza | przebudowa list kanałów |
| Ukryty gracz to „Ktoś” w rekordach, a przy osiągnięciach i zestawie dnia nie ma wiadomości | rekord jest faktem o serwerze, osiągnięcie faktem o osobie | pomijanie wszędzie |
| Podsumowanie tygodnia pokazuje tylko tytuły oglądane przez co najmniej dwa konta | jeden widz to historia konkretnej osoby | bez listy oglądanych |
| Po wyczyszczeniu tablic cisza do pobicia dawnego rekordu | inaczej pierwszy wynik po resecie byłby „rekordem” | powiadomienie o resecie |
| Seria dni w grze bez osobnego zdarzenia | długie serie są osiągnięciami legendarnymi i przychodzą jako one | typ `game.streak` |
| Skan bez zmian nie wysyła wiadomości, ale jest w kanale zdarzeń | bot może chcieć wiedzieć, człowiek nie | wiadomość po każdym skanie |
| Zmiana adresu celu na inny serwer wymaga ponownego podania sekretów | przejęte konto administratora nie wyciągnie tokenu, którego panel nie pokazuje | tylko wpis w dzienniku działań |

## Zmiany niezamówione

- Gotify i Slack jako osobne typy celów (Slack był wcześniej).
- Własny serwer Bot API dla Telegrama.
- Kafelek „Integracje”: loga dostawców metadanych nachodziły na podpisy, teraz podpis jest pod logiem.
- Listy wyboru w kilku miejscach panelu: strzałka nachodziła na tekst.
- Okno edycji: po błędzie zapisu klawisz Esc znowu działa (dotyczy nowych formularzy).

## Czego nie sprawdzono

- Prawdziwego Discorda, Telegrama, ntfy, Gotify i Slacka. Formaty i limity są z ich dokumentacji, testy używają podstawionych serwerów.
- Zachowania ich limitów przy dużym ruchu.
- WhatsAppa przez jakąkolwiek bramkę, mostka Matrix, Home Assistanta i n8n. Przykłady są napisane z ich dokumentacji.
- Bota Discorda połączonego z Discordem. Test uruchamia go w trybie bez połączenia, więc polecenie `/recent_titles` nie było wywołane.
- Dużej, prawdziwej kolekcji: największa próba to 20 000 filmów dodanych naraz do pustej bazy.
- Clippy w wersji nowszej niż 1.98.1, której używa CI.

## Co dalej

1. **Polecenia zwrotne dla botów** (celowo nie w tej fazie). Zarys: osobna rodzina zakresów `*:write` (`scan:run`, `reports:resolve`, `messages:send`), nigdy w zestawie i nigdy razem z `iptv`. Klucz z zapisem musi mieć datę ważności i listę adresów. Każde polecenie to `POST` z `Idempotency-Key`, wpisem w dzienniku działań z nazwą klucza i własnym, niskim limitem. Bez usuwania plików, zmian kont i ustawień. Przyciski w Telegramie i Discordzie wymagają też powiązania osoby z kontem Liska, inaczej uprawnienia miałby każdy na czacie.
2. Plakaty w ntfy jako załączniki.
3. Powiadomienia prywatne dla zwykłych kont („nowy odcinek serialu, który oglądam”).
4. Zdarzenie dla kolekcji i playlist.
