# Postęp: Faza 52 (API dla botów, zdarzenia, powiadomienia)

Wiersz po każdym zamkniętym punkcie. Wznowienie: od pierwszego niedokończonego.

| Punkt | Stan | Co zrobiono |
|---|---|---|
| 1. Zakresy kluczy i endpointy odczytu | gotowe | migracja 0059 (ograniczenia i licznik użycia), `api_keys.rs` (przyjęcie klucza w jednym miejscu: data, adresy, limit na minutę), `lisek_db::bot` + `bot.rs` (`/api/bot/*`, 9 adresów, 6 zakresów), CORS bez `/api/bot`, panel `/admin/api` (presety, ograniczenia, zmiana uprawnień, użycie), `faza52_tests.rs`, macierz autoryzacji z kluczem na każdy zakres |
| 2. Zdarzenia, `/api/bot/events`, strumień na żywo | gotowe | migracja 0060 (kolejka zmian z wyzwalaczy, gotowe zdarzenia, pamięć „już powiedziane”), `lisek_db::events`, `events/` (składanie w grupy, jedyny zapisujący, `view.rs`: co komu wolno zobaczyć), kursory, SSE z `Last-Event-ID`, retencja, testy przerwy w pracy i luk w numeracji |
| 3. Cele powiadomień | gotowe | migracja 0061, crate `lisek-notifications` od nowa (Discord, Telegram, webhook z HMAC, ntfy, Gotify, Slack; szablony, pl/en), `notify/` (kolejka, ponowienia, wstrzymanie, dziennik), `outbound::post` i sprawdzający resolver, przeniesienie starych webhooków, panel `/admin/notifications` |
| 4. Rekordy gier | gotowe | `events/games.rs` (rekord, lider i komplet zestawu dnia, rzadkie osiągnięcia), łączenie serii, przerwa między ogłoszeniami, gracze ukryci jako „Ktoś” |
| 5. Dokumentacja i przykłady | gotowe | `API_BOTY.md` (pl, en), `POWIADOMIENIA_ZEWNETRZNE.md`, `examples/`, `tools/bot_example_check.py` w `gates.sh audit`, przykłady w OpenAPI z testem, aktualizacja `API_KLIENTOW.md`, `ZMIANY_DLA_KLIENTOW_FAZA49.md`, `PRYWATNOSC.md`, `MODEL_ZAGROZEN.md`, `README.md` |
| 6. Panel główny, użycie kluczy, podsumowanie tygodnia | gotowe | kafelek „Integracje”, wstrzymane cele w „Ostatnie błędy”, żądania na dzień w zakładce API, `digest.weekly`, `tools/phase52_ui_check.py` w `gates.sh browser` |
| 7. Bramki, przegląd bezpieczeństwa, raport | gotowe | wszystkie bramki, dwie poprawki z przeglądu (sekrety nie idą na inny serwer po zmianie adresu, treść odpowiedzi webhooka nie jest pokazywana), `STATUS_API_BOTY_2026-12-25.md` |
