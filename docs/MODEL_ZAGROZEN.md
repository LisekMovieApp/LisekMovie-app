# Model zagrożeń

Krótki opis tego, przed czym LisekMovie chroni, na czym polega i czego nie
obejmuje. Punkt odniesienia dla zmian w kodzie: zmiana, która narusza zdanie z
tabel, wymaga testu i wpisu tutaj.

## Co jest chronione

1. Konta i sesje (hasła, tokeny, urządzenia).
2. Pliki użytkownika: serwer ma je odtwarzać, a usuwać tylko na wyraźne
   polecenie administratora.
3. Prywatność domowników: historia oglądania, adresy, logowania.
4. Ograniczenia kont (biblioteki, wiek, pobieranie).
5. Maszyna, na której działa serwer, i jej sieć.
6. Dostępność: jeden klient nie może zatrzymać serwera innym.

## Kto może próbować

| Kto | Co ma | Założenie |
|---|---|---|
| Obcy z internetu | adres serwera | nie ufamy mu w niczym |
| Obca strona WWW | przeglądarkę zalogowanego użytkownika | może wysyłać żądania, nie może czytać odpowiedzi |
| Domownik ze zwykłym kontem | własne konto | nie obejdzie ograniczeń i nie zobaczy cudzej historii |
| Autor pliku lub listy kanałów | plik w bibliotece albo listę pod linkiem | treść może być złośliwa |
| Bot lub skrypt z kluczem API | klucz z zakresami | tylko czyta, tylko to, co obejmują zakresy i ograniczenia klucza |
| Administrator | wszystko w panelu | ufamy mu, ale panel nie daje mu powłoki na serwerze |

Poza modelem: ktoś z dostępem do serwera (powłoka, dysk, baza), złośliwa wtyczka
dostawcy (jest częścią programu), złośliwy dostawca metadanych po HTTPS.

## Jak to działa

| Zagrożenie | Obrona | Test |
|---|---|---|
| Zgadywanie haseł | limit na adres i konto, blokada, kolejka Argon2 | `tools/audit/lockout_check.py`, `extra_checks.py` |
| Zablokowanie komuś logowania | poprawne hasło z innego adresu działa mimo ataku | `lockout_check.py` |
| Przejęcie świeżego serwera | kod z konsoli | `tools/phase49_ui_check.py` |
| Kradzież tokenu przez skrypt | ciasteczko `HttpOnly`, CSP bez skryptów w treści | `phase49_ui_check.py` |
| Żądania z obcej strony | nagłówek `Authorization`, `Origin`, `Sec-Fetch-Site`, `SameSite=Lax` | `phase49_ui_check.py` |
| Bilet do panelu z aplikacji w cudzych rękach | tylko dla administratora, jeden raz, 60 s, w bazie skrót, w części adresu po `#`, której przeglądarka nie wysyła | `faza53_tests.rs`, `phase53_ui_check.py` |
| Dostęp bez uprawnień | grupy tras z jednym strażnikiem | `tools/audit/authz_matrix.py`: każda operacja, każdy rodzaj konta |
| Podszycie się pod adres | `X-Forwarded-For` tylko od znanego proxy | testy w `client_addr.rs` |
| Pobieranie z sieci wewnętrznej (SSRF) | tylko adresy publiczne, przypięty DNS, kontrola przekierowań | `extra_checks.py`, testy w `outbound.rs` |
| Klucz API użyty szerzej, niż wolno | jeden strażnik na `/api/bot`, tylko `GET`, zakres na adres, biblioteki i wiek w zapytaniu do bazy | `authz_matrix.py` (klucz na każdy zakres), `faza52_tests.rs` |
| Wyciek klucza bota | w bazie skrót, nigdy w adresie, unieważnienie zamyka strumienie, dozwolone adresy, data ważności | `faza52_tests.rs`, `phase52_ui_check.py` |
| Wyciek adresu webhooka lub tokenu bota | szyfrowanie w bazie, maska w panelu, usuwanie z treści błędów i logów; zmiana adresu na inny serwer wymaga podania tokenu i nagłówków od nowa | `faza52_tests.rs`, testy w `lisek-notifications` |
| Powiadomienie jako droga do sieci wewnętrznej | ta sama kontrola adresu, przypięty DNS, bez przekierowań; adresy lokalne tylko po włączeniu, metadane chmury nigdy | testy w `outbound.rs` |
| Tytuł, który udaje polecenie (`@everyone`, HTML, linki) | wzmianki wyłączone, znaki specjalne zabezpieczone, limity długości | testy w `lisek-notifications/src/format.rs` |
| Treść dla dorosłych na kanale dla dzieci | biblioteki i limit wieku celu, liczone też w podsumowaniach | testy w `events/view.rs`, `faza52_tests.rs` |
| Zalew wiadomości | grupowanie, podsumowania, limity usług, najwyżej 1000 czekających na cel, wstrzymanie po błędach | `faza52_tests.rs` |
| Złośliwy plik dla FFmpeg | lista dozwolonych protokołów, osobny proces | testy w `lisek-playback` |
| Usunięcie pliku spoza biblioteki | trzy sprawdzenia, ostatnie przy samym usuwaniu | testy w `files/paths.rs` |
| Zatrzymanie serwera | obsługa błędów gniazd, limity gniazd i pamięci, pętle, które wstają po panice | `web_crash_check.py`, `extra_checks.py`, `supervise.rs` |

## Świadomie przyjęte ryzyko

- Zwykły HTTP w sieci domowej jest dozwolony. Hasło i token płyną wtedy jawnie.
  Do internetu wystawiaj serwer tylko przez HTTPS (`WDROZENIE.md`).
- `?token=` w adresie obrazu lub pliku działa dla starszych aplikacji. Panel web
  i nowe aplikacje go nie używają.
- Obrazy w panelu mogą pochodzić z dowolnego adresu HTTPS (`img-src https:`), bo
  dostawcy metadanych używają wielu serwerów. Taki serwer widzi adres przeglądarki.
- Treść EPUB jest wyświetlana w ramce bez skryptów. Nie jest przepisywana.
- Administrator, który włączy adresy lokalne dla powiadomień, pozwala panelowi
  wysyłać żądania `POST` do urządzeń w sieci serwera. Panel pokazuje kod
  odpowiedzi, a z treści najwyżej krótki powód od znanej usługi. Domyślnie wyłączone.
- Treść wysłana na Discorda, Telegram lub ntfy zostaje u nich. Serwer nie umie jej
  cofnąć.
- Aplikacja Desktop podaje przeglądarce adres z biletem do panelu w wierszu
  polecenia. Inny użytkownik tego samego komputera mógłby go odczytać i zużyć
  pierwszy. Bilet działa raz i najwyżej minutę.
- Klucze IPTV są w adresach list, bo odtwarzacze TV nie potrafią inaczej. Każdy
  klucz można unieważnić w panelu, a w logach jest zamaskowany.
