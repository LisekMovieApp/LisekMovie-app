# Postęp: Faza 51

Wiersz po każdym zamkniętym punkcie. Wznowienie: od pierwszego niedokończonego.

| Punkt | Stan | Co zrobiono |
|---|---|---|
| 1. Duplikaty u źródła | gotowe | test odtwarzający (4 seriale zamiast 2) zawodził na `5dcce3d`; klucz kanoniczny, tożsamość z folderu, tagi ID, migracja 0057 (`series_keys`), `lisek_db::series_identity` |
| 2. Panel „Problemy z biblioteką” | gotowe | `lisek_db::health` (wykrywanie, samoleczenie), `lisek_db::merge` (podgląd, scalanie, wersje, rozdzielanie), `library_health.rs` (API, kopia bazy), `src/lib/libraryHealth` (sekcja, podgląd, zbiorcze scalanie, wybór wersji), licznik na zakładce i na Panelu głównym; `tools/phase51_ui_check.py` |
| 3a. Tagi ID | gotowe | parser `naming/ids.rs`, wyszukiwanie po ID przed tytułem, ID zostaje zewnętrznym ID; test `faza51_tests` |
| 3b. Miniatury rozdziałów | gotowe | przyczyna odtworzona na FFmpeg 7.1.1 (brak klatki w tym miejscu, wyścig dwóch żądań); inne momenty, yuvj420p, SAR; testy na 6 plikach |
| 3c. Hałas ffmpeg | gotowe | `tool_log`: jeden wpis na uruchomienie, licznik ostrzeżeń dekodera w bazie |
| 3d. „no match”, „no image” | gotowe | INFO raz na pozycję, DEBUG per dostawca, brak grafiki w panelu |
| 3e. Poziomy logowania | gotowe | domyślnie `info`; awarie dostawców najwyżej raz na 5 minut |
| 4. Odporność, dokumentacja, wydajność | gotowe | matryca nazw (63 zapisy odcinków, 32 filmów), `docs/NAZEWNICTWO.md` pl/en, przerywanie skanu we wszystkich typach bibliotek, data dodania i „Przelicz daty”, plakietka „Nowy”, `tools/phase51_scan_check.py` (5000 plików, przejście ze starej wersji, linie logu) |
| Bramki i raport | gotowe | `docs/STATUS_FAZA_51_2026-12-24.md` |
