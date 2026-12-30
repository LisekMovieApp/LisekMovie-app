# Panel administratora w aplikacjach (Faza 53, 2026-12-30)

Administrator otwiera panel z aplikacji Desktop, Android (telefon i TV) oraz iOS, bez
wpisywania hasła drugi raz. Zmiany są w czterech repozytoriach: `LisekMovie-app`,
`LisekMovie-Desktop`, `LisekMovie-Android`, `LisekMovie-iOS`.

## Co widzi administrator

| Aplikacja | Gdzie | Jak się otwiera |
|---|---|---|
| Desktop | menu konta, „Panel administratora” | w przeglądarce systemu, od razu zalogowany |
| Android, telefon | menu konta oraz Ustawienia | w aplikacji, z paskiem: zamknij, odśwież, otwórz w przeglądarce |
| Android TV | menu konta | w aplikacji, na całym ekranie, sterowanie pilotem, WSTECZ cofa i zamyka |
| iOS | Ustawienia | w aplikacji, z takim samym paskiem |

Zwykłe konto nie widzi tej pozycji, a serwer i tak by odmówił (`403`).

## Decyzje

1. **Panel to strona serwera, a nie nowe ekrany w każdej aplikacji.** Jest w nim wszystko,
   co w przeglądarce, i sam się aktualizuje razem z serwerem.
2. **Bilet zamiast tokenu.** Aplikacja prosi serwer o bilet (`POST /api/admin/panel-ticket`),
   a strona `/open-panel` wymienia go na zwykłe ciasteczko sesji. Bilet działa raz i przez 60
   sekund, w bazie jest tylko jego skrót, w adresie stoi po znaku `#`, więc nie trafia do
   dzienników serwera. Token aplikacji nigdy nie trafia do strony.
3. **Zamknięcie panelu w aplikacji mobilnej kończy jego sesję** i czyści ciasteczka. Sesja
   aplikacji zostaje. Panel otwarty w przeglądarce zostaje zalogowany jak po zwykłym logowaniu.
4. **Desktop otwiera przeglądarkę.** Aplikacja nie ma wbudowanej przeglądarki (ADR-001), a
   dołożenie jej zmieniłoby pakiety na wszystkich systemach.
5. **Starszy serwer** (bez biletów) też działa: otwiera się `/admin` i pyta o hasło.
6. **Plików z panelu (dzienniki, eksporty) nie da się zapisać wewnątrz aplikacji mobilnej.**
   Pojawia się wtedy komunikat, żeby otworzyć panel w przeglądarce.

## Zmiany na serwerze

- `panel_ticket.rs`: nowy endpoint, limit 60 biletów na 15 minut na konto; flaga
  `panel_ticket` w `features`.
- `web_session.rs`: ciasteczko sesji także po wymianie biletu.
- `lisek-db/devices.rs`: strona otwarta w aplikacji nie zmienia już typu urządzenia z
  „android” na „web”. Znalazł to test tej fazy.
- Strona `/open-panel`; w panelu otwartym w aplikacji nie działa odbieranie zdalnych poleceń,
  bo robi to sama aplikacja.
- Bez migracji bazy.

Dodatkowo `tools/phase26_smoke.py` ma poprawiony test telewizji, który co kilka uruchomień
padał bez błędu w serwerze: nie przewidywał, że planista w tle zaplanuje kanał przed testem.

## Sprawdzone

| Co | Wynik |
|---|---|
| Testy backendu, PostgreSQL 16 i 18 | 908 z 908 na każdym |
| Clippy z ostrzeżeniami jako błędami | czysto |
| Uprawnienia wszystkich endpointów (`authz_matrix`) | przeszło, z nowym endpointem |
| Frontend: `check`, ESLint, 628 testów, build | przeszło |
| `phase53_ui_check.py` w przeglądarce | 19 z 19 |
| Pozostałe testy w przeglądarce, migracja, smoke | przeszło, poza jednym punktem niżej |
| Desktop: fmt, Clippy, testy | przeszło na Rust 1.97 |
| Desktop na żywo (Linux): logowanie, menu, kliknięcie, panel w Chromium | działa |
| Sekrety (gitleaks) w czterech repozytoriach | brak |

`phase49_ui` ma 56 z 57: punkt „sockets: signed in by the cookie” nie działa tylko w
środowisku, w którym powstawała ta faza. Tak samo było przed zmianami.

## Niesprawdzone

- **Android i iOS nie były kompilowane.** Środowisko nie ma dostępu do Android SDK ani Xcode.
  Kod Androida przeszedł częściową kontrolę typów na zastępczych bibliotekach, Swift tylko
  kontrolę składni. Pierwsza prawdziwa kompilacja to CI na GitHubie.
- Panel na prawdziwym telefonie, telewizorze i iPhonie.
- Otwieranie przeglądarki z aplikacji Desktop na Windows i macOS (używa tej samej funkcji co
  inne linki aplikacji).
- Desktop na Rust 1.100.1, którego używa CI.

## Kolejność wdrożenia

1. `LisekMovie-app`: push, zielone CI, aktualizacja serwera.
2. Desktop, Android, iOS: push, zielone CI.
3. Nowe wydania aplikacji. Numery wersji nie są podbite. Bez wydania użytkownicy nie
   zobaczą zmiany.

## Do sprawdzenia ręcznie po wydaniu

1. Konto administratora: menu konta, „Panel administratora”. Panel otwiera się bez hasła.
2. Zwykłe konto: pozycji nie ma.
3. Telefon: wgranie okładki z galerii, „Otwórz w przeglądarce”, zamknięcie i ponowne otwarcie.
4. TV: strzałki, OK i WSTECZ na kilku zakładkach panelu.
5. Panel główny, „Teraz online”: telefon dalej jest telefonem, a nie przeglądarką.
