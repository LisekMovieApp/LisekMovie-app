# Statystyki administratora — Etap 0 (Faza 35)

Krótki przegląd stanu przed rozbudową panelu `/admin/stats`.

## Co jest

**Frontend** (`src/routes/admin/stats/+page.svelte`, `src/lib/admin/stats.ts`, `BarChart.svelte`):
- jeden pasek filtrów: zakres dat (presety 7/30/90/365 dni + daty), użytkownik (zwykła lista
  rozwijana, bez avatarów i wyszukiwania), platforma, typ urządzenia, typ treści (tylko
  film / serial — nie biblioteki), tytuł (klik w ranking);
- kafle sum, wykres dzienny i godzinowy, porzucenia (dziesiątki tytułu), podziały
  (platforma / urządzenie / treść), rankingi (użytkownicy, filmy, seriale), lista sesji
  z miejscem zatrzymania, tabela jakości odtwarzania (Faza 4);
- wykresy: własny komponent HTML (`BarChart`), brak biblioteki wykresów w zależnościach.

**Backend**:
- `GET /api/admin/stats/dashboard`, `GET /api/admin/stats/sessions` (admin),
  `GET /api/admin/stats/playback` (jakość, admin),
  `GET /api/stats/summary` (admin lub klucz API z zakresem `stats`; JSON lub payload Discord);
- zapytania w `lisek-db/src/stats.rs` liczone **na żywo** z `playback_sessions`
  (CTE `s` z filtrami, indeks `playback_sessions_started`), bez agregatów i cache.

**Zbierane dane** — tylko `playback_sessions` (odtwarzacz wideo):
start, ostatni heartbeat, koniec, czas faktycznego odtwarzania (`watched_seconds`),
pozycja, długość, ukończenie, platforma / urządzenie / przeglądarka (z User-Agent),
`play_method` (direct play / remux / transcode), klient i urządzenie z nagłówków,
przycięcia (stall), zgubione klatki, przepustowość. Postęp wznowienia: `user_media_state`.

## Czego brakuje

| Typ | Stan przed Fazą 35 |
|---|---|
| Filmy, seriale | sesje w `playback_sessions` — OK |
| Koncerty | sesje w `playback_sessions` (to `media_items`), ale filtr „treść” zna tylko film/serial — koncert liczony jako film |
| Muzyka | **brak** — strumień pliku bez sesji i bez historii odsłuchów |
| Audiobooki | tylko ostatnia pozycja (`audiobook_progress`), bez czasu słuchania i historii |
| E-booki | tylko ostatnie miejsce (`ebook_progress`), bez czasu czytania |
| Kanały TV własne i IPTV | widzowie tylko w pamięci (`state.tv`), nic w bazie |
| Gry | tylko wyniki (`game_scores`) — liczba rozgrywek, bez czasu |

Inne braki: powody transkodowania i kodeki nie są zapisywane przy sesji (są tylko
w odpowiedzi `start`), brak próbek zasobów serwera, brak filtrów po bibliotece,
wielu użytkownikach, kliencie i sposobie odtwarzania, brak agregatów
(każde wejście liczy wszystko z surowych sesji), brak stref czasowych po stronie
ustawień (strefa przeglądarki), brak anonimizacji, retencji, eksportu.

## Co trzeba zbierać (zrobione w Fazie 35)

- `activity_sessions` — wspólna tabela sesji dla muzyki, audiobooków, e-booków,
  kanałów TV (własnych i IPTV): użytkownik, biblioteka, rodzaj, pozycja, element
  nadrzędny (album, książka, kanał), start / heartbeat / koniec, aktywne sekundy,
  pozycja i długość, ukończenie, platforma / urządzenie / przeglądarka;
- muzyka: heartbeat z odtwarzacza (`POST /api/activity/heartbeat`);
  audiobooki i e-booki: z istniejących zapisów postępu (po stronie serwera);
  TV: z rejestru widzów (`state.tv`) co 15 s, plus minuty oglądania
  (`tv_watch_minutes`: kanał, program, blok reklam/identów) do oglądalności
  w czasie i zatrzymywania widzów po blokach;
- `playback_sessions`: powody transkodowania, kodeki, wysokość obrazu, bitrate źródła
  (nowe kolumny opcjonalne — stare sesje pokazują „nieznane”);
- agregaty godzinowe i dzienne odświeżane w tle; próbki zasobów serwera co minutę;
- ustawienia statystyk: strefa czasowa, anonimizacja, retencja; zapisane widoki.
