# Dodawanie nowego języka interfejsu

Ten opis dotyczy aplikacji webowej (LisekMovie-Frontend) razem z grami. Nowy
język dodaje się samymi plikami z tekstami. Nie trzeba zmieniać kodu stron, gier
ani serwera.

## 1. Pliki do dodania

Każdy język to dwa pliki JSON z tym samym kodem języka w nazwie (BCP 47, małe
litery, np. `de`, `cs`, `pt-br`):

| Plik | Co zawiera |
|---|---|
| `LisekMovie-Frontend/src/lib/i18n/<kod>.json` | cała aplikacja (nawigacja, ustawienia, panel, odtwarzacz…) |
| `LisekMovie-Frontend/src/lib/i18n/games/<kod>.json` | gry: Flappy Fox, Długi Lis, Lisie Oko, osiągnięcia, błędy gier |

Najprościej skopiować `en.json` i `games/en.json` pod nową nazwą, a potem
przetłumaczyć wartości. **Klucze zostają bez zmian.**

Pliki są wykrywane automatycznie (`import.meta.glob` w
`src/lib/i18n/translations.ts`). Po zbudowaniu aplikacji nowy język pojawia się
w wyborze języka w trzech miejscach: kreator pierwszego uruchomienia, profil
użytkownika i panel użytkowników administratora. Kolejność: angielski pierwszy,
potem pozostałe alfabetycznie.

## 2. Nazwa języka

Klucz `language_name` w głównym pliku to nazwa języka w nim samym, np.
`"Deutsch"`, `"Čeština"`. Tę nazwę widać w listach wyboru.

## 3. Zasady tłumaczenia

- **Zmienne w nawiasach klamrowych** (`{count}`, `{game}`, `{when}` …) muszą
  zostać dokładnie takie same jak w angielskim. Można zmienić ich kolejność
  w zdaniu.
- **Liczba mnoga.** Wartość może być obiektem z formami CLDR zamiast tekstu:

  ```json
  "points": { "one": "{count} Punkt", "other": "{count} Punkte" }
  ```

  Formę wybiera `Intl.PluralRules` dla danego języka na podstawie liczby
  `count`. Polski ma `one`, `few`, `many`, `other`. Angielski i niemiecki mają
  `one` i `other`. Czeski ma dodatkowo `few` i `many`. Podaj każdą formę, której
  używa twój język (test to sprawdza). `other` jest obowiązkowe.
- **Liczby i daty** formatuje `Intl` według kodu języka. Nie wpisuj ich do
  tekstów.
- **Nazwy gier** (`games.names`) można przetłumaczyć. Angielskie to "Flappy Fox",
  "Long Fox" i "Fox Eye".
- **Osiągnięcia.** Serwer wysyła tylko identyfikatory i liczby. Teksty są
  w `games.ach.<id>.name` i `games.ach.<id>.description`. Nazwy ukrytych
  osiągnięć do czasu zdobycia pokazuje `games.achievements.secret_name` ("???").
- **Błędy gier** są w `games.errors.<kod>`. Kody wysyła serwer (`error_code`).
- **Słowo potwierdzenia** do zerowania wyników (`games.settings.confirm_word`)
  może być w twoim języku. Serwer przyjmuje dziś tylko `RESET` i `RESETUJ`, bez
  względu na wielkość liter. Nowe słowo trzeba więc dopisać też na serwerze:
  `lisek-server/src/games.rs`, funkcja `confirmed`. Można też zostawić `RESET`.
- Pusta wartość jest błędem. Brakujący klucz pokaże tekst angielski, a w trybie
  deweloperskim ostrzeżenie w konsoli (`[i18n] "…" is missing in de`).

## 4. Sprawdzenie

```sh
cd LisekMovie-Frontend
npx vitest run src/lib/i18n            # te same klucze co en, bez pustych, te same {zmienne}, formy liczby mnogiej
cd ../LisekMovie-Backend
cargo test -p lisek-server every_id    # każde osiągnięcie, wygląd i kod błędu ma tekst w każdym games/<kod>.json
```

Testy przechodzą przez wszystkie znalezione języki, więc nowy język jest
sprawdzany automatycznie.

**Długie teksty.** Pseudo-język wydłuża każdy tekst o 40%. Włącza się go
w konsoli przeglądarki: `localStorage.setItem('lisek.i18n.pseudo', '1')`, potem
przeładuj stronę. Wyłączenie: `localStorage.removeItem('lisek.i18n.pseudo')`.
Pozwala zobaczyć, czy układ wytrzyma np. niemiecki. Nie jest to język do
wyboru.

## 5. Serwer

Serwer przyjmuje jako `ui_language` każdy kod o poprawnym kształcie (`xx` lub
`xx-YY`). Nie trzeba go przebudowywać dla nowego języka, z wyjątkiem słowa
potwierdzenia opisanego wyżej. Komunikaty `message`/`message_pl` w odpowiedziach
błędów zostają dla starszych klientów. Aplikacja webowa tłumaczy błędy po
`error_code`.

## 6. Czego to nie obejmuje

- Aplikacje Android, iOS i Desktop mają własne pliki tłumaczeń.
- Języki metadanych filmów (tytuły, opisy od dostawców) to osobne ustawienie
  administratora (kolejność języków metadanych), niezależne od języka
  interfejsu.
