# Dźwięk Dolby w HLS, muzyka na iPhonie i nowa biblioteka na stronie głównej

Data: 2026-12-24. Wersja 1.1.0-beta, bez migracji bazy.

## Co było zgłoszone

1. Filmy z E-AC-3 nie ruszały przez HLS: `503` na `master.m3u8` (lista zmian od autora aplikacji, P1-8).
   W logu serwera z 2026-12-24 jest to samo: `Cannot write moov atom before EAC3 packets parsed.`
2. iPhone nie gra muzyki i audiobooków w Ogg (P2-10).
3. Po dodaniu biblioteki `Shows` (2606 odcinków) kategoria się pojawiła, ale w „Ostatnio dodane” na stronie głównej
   nie było z niej nic.

## 1. Dolby w HLS

FFmpeg zapisuje nagłówek MP4 od razu, a AC-3 i E-AC-3 opisuje dopiero pierwszy pakiet dźwięku. Błąd dotyczył trzech
przypadków, nie jednego: skopiowany E-AC-3, skopiowany AC-3 i E-AC-3 robiony przez serwer (np. z DTS).

- Dla tych strumieni nagłówek czeka na dźwięk (`+delay_moov`). Dla pozostałych nic się nie zmienia.
- Przy skopiowanym obrazie i przerabianym dźwięku start od środka gubił 2 sekundy obrazu. Dźwięk zaczyna się teraz
  od tej samej klatki co obraz (`-noaccurate_seek`).
- Gdy w ścieżce dźwiękowej jest przerwa, pierwszy fragment sięga sprzed miejsca przewinięcia w głąb segmentu. Silnik
  wyrzucał go w całości i film stał. Teraz go zatrzymuje.

Pliki: `lisek-playback/src/command.rs`, `lisek-playback/src/session.rs`. `decision.rs` bez zmian.

## 2. Muzyka i audiobooki: `?convert=true`

Strumień utworu i pliku audiobooka przyjmuje `convert=true` i wysyła wtedy MP3 bez względu na format. Flaga
w powitaniu: `audio_convert`. Aplikacja na iPhone'a musi zacząć tego używać. Opis: [API_KLIENTOW.md](API_KLIENTOW.md),
rozdział 12.

## 3. Nowa biblioteka w „Ostatnio dodane”

Pierwszy skan datuje pozycje według plików, żeby stara kolekcja nie udawała nowości. Biblioteki sprzed fazy 51 mają
datę skanu, więc nowa biblioteka ze starymi plikami lądowała za nimi wszystkimi.

Teraz przez 7 dni od pierwszego skanu najnowsze pozycje nowej biblioteki przeplatają się z resztą. Kilka nowych
bibliotek dzieli się miejscami. Plakietki „Nowy” nadal nie ma, daty w bazie się nie zmieniają.

## Czego nie sprawdzono

- Odtwarzania Dolby w prawdziwych aplikacjach (Desktop, Android, iOS) i w Safari. Sprawdzone jest to, co wysyła serwer.
- Kodowania na karcie graficznej razem z Dolby. Zmiana dotyczy nagłówka, nie obrazu.

## Z listy autora aplikacji

- **P2-7** jest już w serwerze od fazy 49: `GET /api/me/continue`, flaga `continue_watching`.
- Zostają otwarte: P1-3, P1-7, P2-2, P2-4, P2-6, oba P2-8, P2-9 i P3-3.
